<template>
  <div class="room-page">
    <!-- Error / loading states -->
    <div v-if="fatalError" class="fatal">
      <p>{{ fatalError }}</p>
      <button @click="router.push('/')">Go home</button>
    </div>

    <template v-else>
      <!-- Header bar -->
      <div class="room-header">
        <div class="room-meta">
          <span class="room-title">{{ roomState.item?.title || 'Connecting…' }}</span>
          <span class="room-author">{{ roomState.item?.author }}</span>
        </div>
        <div class="room-code">
          Room: <strong>{{ roomId }}</strong>
          <button class="btn-copy" @click="copyLink" title="Copy invite link">{{ copied ? '✅ Link copied' : '📋' }}</button>
        </div>
        <button class="btn-header" :disabled="!mayControl" @click="showPicker = true">📖 Change book</button>
        <button v-if="chapters.length > 0" class="btn-header" :aria-pressed="prefs.showChapters" @click="toggleChapters">☰ Chapters</button>
        <button class="btn-header" @click="showSettings = true">⚙ Settings</button>
        <button class="btn-leave" @click="leaveRoom">Leave</button>
      </div>

      <!-- Main content: chapters | player | listeners + bookmarks -->
      <div class="room-body">
        <div v-if="prefs.showChapters && chapters.length > 0" ref="chapterPanel" class="chapter-panel">
          <h3>Chapters ({{ chapters.length }})</h3>
          <ol ref="chapterList" class="chapter-list">
            <li v-for="(c, i) in chapters" :key="c.id">
              <button
                class="chapter-item"
                :class="{ current: i === currentChapter }"
                :aria-current="i === currentChapter || undefined"
                :title="c.title"
                :disabled="!canControl"
                @click="playChapter(c)"
              >
                <span class="chapter-title">{{ c.title }}</span>
                <span class="chapter-time">{{ fmt(prefs.chapterLengths ? chapterLength(i) : c.start) }}</span>
              </button>
            </li>
          </ol>
        </div>

        <!-- Player -->
        <div class="player-area">
          <div v-if="bookmarkSaved" class="notice">
            ✅ Bookmark saved at your previous position — you can restore it from the ABS bookmarks panel.
          </div>
          <div v-if="notice" class="notice notice-info">{{ notice }}</div>
          <div v-if="bookError" class="audio-error">{{ bookError }}</div>
          <div v-if="preparing" class="status">Opening playback session…</div>

          <div v-else class="player">
            <!-- Cover -->
            <div class="cover-wrap">
              <img
                v-if="roomState.item?.id"
                :src="`/api/abs-proxy/api/items/${roomState.item.id}/cover`"
                class="cover"
                alt="cover"
              />
            </div>

            <div v-if="chapters[currentChapter]" class="now-chapter">{{ chapters[currentChapter].title }}</div>

            <!-- Progress bar: the book, or just the current chapter -->
            <ProgressBar
              :span="bar"
              :time="player.currentTime.value"
              :in-chapter="bar.inChapter"
              :chapters="chapters"
              :disabled="!canControl"
              @seek="seekRoom"
            />

            <!-- Controls -->
            <div class="controls">
              <button v-if="chapters.length > 0" class="ctrl-btn" title="Previous chapter" aria-label="Previous chapter" :disabled="!canControl" @click="stepChapter(-1)">⏮</button>
              <button class="ctrl-btn" :disabled="!canControl" @click="skip(-roomSettings.skip_back)">-{{ roomSettings.skip_back }}s</button>
              <button class="ctrl-btn play-btn" :class="{ buffering: buffering }" :disabled="!canControl" @click="togglePlay">
                {{ buffering ? '⏳' : player.isPlaying.value ? '⏸' : '▶' }}
              </button>
              <button class="ctrl-btn" :disabled="!canControl" @click="skip(roomSettings.skip_forward)">+{{ roomSettings.skip_forward }}s</button>
              <button v-if="chapters.length > 0" class="ctrl-btn" title="Next chapter" aria-label="Next chapter" :disabled="!canControl || currentChapter >= chapters.length - 1" @click="stepChapter(1)">⏭</button>
            </div>
            <div v-if="!mayControl" class="locked-notice">🔒 Only the host can control playback</div>
            <div v-if="buffering" class="buffering-notice">Buffering…</div>
            <div v-if="player.failed.value" class="audio-error">
              Can't load the audio. Your browser needs to reach Audiobookshelf at {{ absBase }}
            </div>
            <button v-if="player.blocked.value" class="btn-unblock" @click="resumeBlockedAudio">
              🔈 Your browser blocked audio. Tap to listen along
            </button>

            <div class="volume-row">
              <label class="volume-label">Vol
                <input
                  type="range"
                  class="volume-slider"
                  :value="player.volume.value"
                  min="0" max="1" step="0.05"
                  @input="e => player.setVolume(Number(e.target.value))"
                />
              </label>
            </div>
          </div>
        </div>

        <!-- Participants + Bookmarks sidebar -->
        <div class="sidebar">
          <h3>Listeners ({{ participants.length }})</h3>
          <ul class="participant-list">
            <li v-for="p in participants" :key="p.name" :class="{ host: p.is_host }">
              {{ p.name }}<span v-if="p.is_host" class="host-badge">host</span>
            </li>
          </ul>

          <div class="sidebar-divider"></div>

          <h3>Bookmarks</h3>
          <div class="bookmark-add">
            <input
              v-model="newBookmarkTitle"
              class="bookmark-input"
              placeholder="Title (optional)"
              @keyup.enter="addBookmark"
            />
            <button class="btn-bookmark-add" @click="addBookmark">Add</button>
          </div>
          <ul class="bookmark-list">
            <li v-for="b in bookmarks" :key="b.time"
                class="bookmark-item"
                :class="{ 'bookmark-seekable': canControl }"
                @click="canControl && seekToBookmark(b)">
              <span class="bookmark-title">{{ b.title }}</span>
              <span class="bookmark-time">{{ fmt(b.time) }}</span>
            </li>
            <li v-if="bookmarks.length === 0" class="bookmark-empty">No bookmarks yet</li>
          </ul>
        </div>
      </div>

      <!-- Phones suspend pages that aren't on screen -->
      <div v-if="showMobileHint" class="hint-overlay">
        <div class="hint-card">
          <h3>Keep this page open</h3>
          <p>
            To save battery, your phone pauses pages that are in the background or behind a locked screen.
            Keep ABS Party open and the screen on, or you'll drop out of the room and stop hearing what the others do.
          </p>
          <p v-if="wakeLock.supported && keepAwake">
            "Keep screen on" is enabled while you're in a room. You can turn it off under ⚙ Settings.
          </p>
          <label class="setting">
            <input type="checkbox" v-model="hintDontShowAgain" />
            <span>Don't show this again</span>
          </label>
          <button class="hint-ok" @click="closeMobileHint">Got it</button>
        </div>
      </div>

      <SettingsDialog
        v-if="showSettings"
        :is-host="isHost"
        :room="roomSettings"
        :device="prefs"
        :keep-awake="keepAwake"
        :wake-lock-supported="wakeLock.supported"
        :behind="player.isPlaying.value ? behind : null"
        :source="player.source.value"
        @room="updateSetting"
        @device="setPref"
        @keep-awake="setKeepAwake"
        @close="showSettings = false"
      />

      <dialog v-if="showPicker" ref="pickerDialog" class="book-dialog" aria-label="Change book" @close="showPicker = false">
        <header>
          <h2>Change book for everyone</h2>
          <button class="btn-header" @click="pickerDialog.close()">Cancel</button>
        </header>
        <div class="book-dialog-body"><BookBrowser @pick="b => { pickedBook = b }" /></div>
        <footer v-if="pickedBook">
          <span>Switch everyone to "{{ pickedBook.title }}"?</span>
          <button class="btn-confirm" @click="changeBook">Change book</button>
        </footer>
      </dialog>

      <!-- Event log -->
      <div v-if="prefs.showLog" ref="logBox" class="event-log">
        <div v-for="(e, i) in eventLog" :key="i" class="event-entry" :class="`event-${e.level}`">
          <span class="event-time">{{ e.time }}</span>
          <span class="event-msg">{{ e.message }}</span>
        </div>
      </div>
    </template>
  </div>
</template>

<script setup>
import { ref, reactive, computed, inject, nextTick, onMounted, onUnmounted, watch, watchEffect } from 'vue'
import { onBeforeRouteLeave, useRoute, useRouter } from 'vue-router'
import BookBrowser from '../components/BookBrowser.vue'
import ProgressBar from '../components/ProgressBar.vue'
import SettingsDialog from '../components/SettingsDialog.vue'
import { useWebSocket } from '../composables/useWebSocket.js'
import { useAbsPlayer } from '../composables/useAbsPlayer.js'
import { useSyncEngine } from '../composables/useSyncEngine.js'
import { getBookmarks, createBookmark } from '../api/abs.js'
import { auth, freshToken } from '../api/session.js'
import { useEventLog } from '../composables/useEventLog.js'
import { useAudioCues } from '../composables/useAudioCues.js'
import { useWakeLock } from '../composables/useWakeLock.js'
import { useMediaSession } from '../composables/useMediaSession.js'
import { defaultBookmarkTitle, shortenTitle } from '../utils/title.js'
import { createRoomClock } from '../utils/roomClock.js'
import { createAlignPlan } from '../utils/alignPlan.js'
import { chapterSpan, currentChapterIndex } from '../utils/chapters.js'
import { fmt } from '../utils/time.js'
import { whenPlayable } from '../utils/playable.js'
import { DEFAULT_ROOM_SETTINGS, loadRoomSettings, saveRoomSettings, normalizeRoomSettings } from '../utils/roomSettings.js'
import { isMobileDevice, loadKeepAwake, saveKeepAwake, mobileHintDismissed, dismissMobileHint, loadDevicePrefs, saveDevicePrefs } from '../utils/device.js'

const route = useRoute()
const router = useRouter()
const absBase = inject('ABS_BASE')

const roomId = ref(route.params.id)
// What to open the room with if it isn't open yet; invite links contain it
const linkedBook = route.query.book
// The user just picked that book themselves, as opposed to following a link
const pickedHere = Boolean(history.state?.picked)
const displayName = computed(() => auth.username)

const fatalError = ref('')
const preparing = ref(true)
const bookmarkSaved = ref(false)
const buffering = ref(false)
const participants = ref([])
const bookmarks = ref([])
const newBookmarkTitle = ref('')
const chapters = ref([])
const chapterList = ref(null)
const chapterPanel = ref(null)
const logBox = ref(null)
const showSettings = ref(false)
const showPicker = ref(false)
const pickerDialog = ref(null)
const pickedBook = ref(null)
const notice = ref('')
const copied = ref(false)
// Why this listener can't hear the room's book
const bookError = ref('')
const roomState = reactive({ item: null })
const isHost = ref(false)
const roomSettings = reactive({ ...DEFAULT_ROOM_SETTINGS })
const mayControl = computed(() => isHost.value || !roomSettings.host_only_controls)
const canControl = computed(() => mayControl.value && playerReady.value)
// Where the room should be right now, per the server's last word (see utils/roomClock.js)
const clock = createRoomClock()
// True once our ABS session is open and we've seeked to the room — before that, sync
// messages only update `clock` and the open flow applies them afterwards
const playerReady = ref(false)
const DRIFT_CHECK_MS = 500
const READY_FALLBACK_MS = 20_000


const previousTitle = document.title
watchEffect(() => {
  const bookTitle = roomState.item?.title
  if (bookTitle) {
    const role = isHost.value ? 'Host' : 'Guest'
    document.title = `${shortenTitle(bookTitle)} [${role}] — ABS Party`
  } else {
    document.title = 'ABS Party'
  }
})
onUnmounted(() => { document.title = previousTitle })

let bufferingTimeout = null
let cancelPlayable = null

let hasConnectedOnce = false

const player = useAbsPlayer(absBase)

const isMobile = isMobileDevice()
const keepAwake = ref(loadKeepAwake(isMobile))
const wakeLock = useWakeLock(keepAwake)
const showMobileHint = ref(isMobile && !mobileHintDismissed())
const hintDontShowAgain = ref(false)
const prefs = reactive(loadDevicePrefs(isMobile))
player.setAhead(prefs.audioTiming / 1000)

useMediaSession(() => roomState.item, player, {
  play: () => {
    if (player.blocked.value) resumeBlockedAudio()
    else if (!player.isPlaying.value) togglePlay()
  },
  pause: () => { if (player.isPlaying.value) togglePlay() },
  skipBack: () => skip(-roomSettings.skip_back),
  skipForward: () => skip(roomSettings.skip_forward),
  seekTo: seekRoom,
})

const { events: eventLog, addEvent } = useEventLog()
const { playJoinLeave, playAlert } = useAudioCues(player.volume)

const { connect, send, connected, rtt } = useWebSocket(handleMessage, clock.observe)
const { handleMessage: applySyncMsg, follow, behind } = useSyncEngine(player, rtt, () => {
  addEvent('Desync detected — correcting…', 'alert')
  playAlert()
})

// Drift correction: compare against the room clock
let lastDriftCheck = 0
let alignPlan = null // one per book
let alignTimer = null
function checkDrift() {
  if (performance.now() - lastDriftCheck < DRIFT_CHECK_MS * 0.9) return
  lastDriftCheck = performance.now()
  if (!playerReady.value || buffering.value || !clock.isPlaying() || !player.isPlaying.value) return
  const target = clock.current()
  const { spot, next } = alignPlan(target, chapters.value, player.duration.value)
  follow(target, spot)
  // The next moment to re-align may be a short pause: be there on time
  clearTimeout(alignTimer)
  const wait = next === null ? Infinity : (next - target) / player.audio.playbackRate * 1000
  if (wait < DRIFT_CHECK_MS * 3) {
    alignTimer = setTimeout(() => {
      lastDriftCheck = -Infinity
      checkDrift()
    }, wait + 5)
  }
}
const driftTimer = setInterval(checkDrift, DRIFT_CHECK_MS)
// Browsers slow down timers of pages in the background, but not this event
player.audio.addEventListener('timeupdate', checkDrift)
onUnmounted(() => {
  clearInterval(driftTimer)
  clearTimeout(alignTimer)
  player.audio.removeEventListener('timeupdate', checkDrift)
})

const currentChapter = computed(() => currentChapterIndex(chapters.value, player.currentTime.value))
function chapterLength(index) {
  const span = chapterSpan(chapters.value, index, player.duration.value)
  return span ? span.end - span.start : 0
}
// The part of the book the progress bar covers
const bar = computed(() => {
  const chapter = roomSettings.chapter_progress
    && chapterSpan(chapters.value, currentChapter.value, player.duration.value)
  return chapter ? { ...chapter, inChapter: true } : { start: 0, end: player.duration.value, inChapter: false }
})
// Keep the current chapter visible in a long list, without scrolling the page itself
watch([currentChapter, chapters, () => prefs.showChapters], () => {
  const list = chapterList.value
  const item = list?.children[currentChapter.value]
  if (item) list.scrollTop = item.offsetTop - (list.clientHeight - item.offsetHeight) / 2
}, { flush: 'post' })

watch(pickerDialog, (dialog) => {
  pickedBook.value = null
  dialog?.showModal()
})

watch([eventLog, logBox], () => {
  if (logBox.value) logBox.value.scrollTop = logBox.value.scrollHeight
}, { flush: 'post' })

watch(connected, (val, old) => {
  if (old && !val) {
    participants.value = []
    addEvent('Connection lost — reconnecting…', 'alert')
    playAlert()
  } else if (!old && val) {
    if (hasConnectedOnce) {
      addEvent('Reconnected', 'normal')
      playAlert()
      enterRoom()
    }
    hasConnectedOnce = true
  }
})

onMounted(async () => {
  if (!auth.token) {
    signIn()
    return
  }

  connect()

  // Wait for WS to connect, then send join/create
  const waitForConnection = () => new Promise((resolve) => {
    const check = setInterval(() => {
      if (connected.value) { clearInterval(check); resolve() }
    }, 100)
    setTimeout(() => { clearInterval(check); resolve() }, 8000)
  })

  await waitForConnection()

  if (!connected.value) {
    fatalError.value = 'Could not connect to the party server.'
    return
  }

  await enterRoom()
})

async function handleMessage(msg) {
  if (msg.type === 'room_state') {
    inRoom = true
    roomState.item = msg.item
    // Any ready-check we were part of is gone; an active one is re-sent right after room_state
    cancelBuffering()
    clock.set({ position: msg.position, playing: msg.playing, speed: msg.speed })
    participants.value = msg.participants
    Object.assign(roomSettings, normalizeRoomSettings(msg.settings))

    const me = participants.value.find(p => p.name === displayName.value)
    isHost.value = me?.is_host ?? false
    const firstTime = preparing.value
    preparing.value = false
    roomId.value = msg.room_id
    keepInUrl(msg.item)

    if (firstTime) {
      if (pickedHere && msg.item.id !== linkedBook) {
        showNotice(`This room was open already, so you joined it. Use "Change book" to switch to your book.`)
      }
      openBook(msg.item)
    } else if (openedBook !== msg.item.id) {
      openBook(msg.item)
    } else if (playerReady.value) {
      // Back in the room with the player still open. If the room was gone (server restart) and
      // we just recreated it, our position is fresher than the ABS progress it started from.
      if (isHost.value && msg.participants.length === 1) {
        const pos = player.position()
        clock.set({ position: pos })
        // A new room is paused; if we're still playing, carry on together with the others
        send({ type: player.isPlaying.value ? 'play_intent' : 'seek', position: pos })
      } else {
        followRoom()
      }
    }
    return
  }

  if (msg.type === 'item_changed') {
    addEvent(`${msg.sender_name} changed the book to "${msg.item.title}"`, 'normal')
    cancelBuffering()
    clock.set({ position: msg.position, playing: false })
    roomState.item = msg.item
    keepInUrl(msg.item)
    if (openedBook !== msg.item.id) openBook(msg.item)
    else if (playerReady.value) followRoom()
    return
  }
  if (msg.type === 'book_needed') {
    if (preparing.value) {
      // Nobody has the room open: whoever comes first picks the book
      router.replace({ path: '/pick', query: { room: roomId.value }, state: { reason: msg.message } })
    } else if (inRoom) {
      showNotice(msg.message)
    } else {
      fatalError.value = msg.message || 'The room has been closed.'
    }
    return
  }

  if (msg.type === 'participant_joined') {
    participants.value.push({ name: msg.name, is_host: false })
    addEvent(`${msg.name} joined`, 'normal')
    playJoinLeave()
    return
  }
  if (msg.type === 'participant_left') {
    participants.value = participants.value.filter(p => p.name !== msg.name)
    addEvent(`${msg.name} left`, 'normal')
    playJoinLeave()
    return
  }
  if (msg.type === 'host_changed') {
    participants.value = participants.value.map(p => ({ ...p, is_host: p.name === msg.name }))
    isHost.value = msg.name === displayName.value
    return
  }
  if (msg.type === 'settings_changed') {
    const before = { ...roomSettings }
    Object.assign(roomSettings, normalizeRoomSettings(msg.settings))
    if (before.host_only_controls !== roomSettings.host_only_controls) {
      addEvent(roomSettings.host_only_controls
        ? 'Host locked playback controls'
        : 'Everyone can control playback again', 'normal')
    }
    if (before.pause_on_join_leave !== roomSettings.pause_on_join_leave) {
      addEvent(roomSettings.pause_on_join_leave
        ? 'Playback will pause when someone joins or leaves'
        : 'Playback keeps going when someone joins or leaves', 'normal')
    }
    return
  }
  if (msg.type === 'control_denied') {
    // Our local seek/pause was rejected — snap back to the room
    addEvent('Only the host can control playback', 'alert')
    cancelBuffering()
    clock.set({ position: msg.position, playing: msg.playing })
    if (playerReady.value) followRoom()
    return
  }
  if (msg.type === 'error') {
    fatalError.value = msg.message
    return
  }

  if (msg.type === 'play_intent') {
    if (msg.joined) addEvent(`${msg.sender_name} joined — pausing until everyone has loaded…`, 'normal')
    else addEvent(`${msg.sender_name || 'Someone'} starting playback — buffering…`, 'normal')
    cancelBuffering()
    buffering.value = true
    clock.set({ position: msg.position, playing: false })
    // Still opening our session? The open flow calls startReadyWait() once it's done,
    // so we don't claim ready before we've loaded anything.
    if (playerReady.value) startReadyWait()
    else if (bookError.value) sendReady() // nothing to load: don't keep the others waiting
    return
  }

  if (msg.type === 'play') {
    const label = msg.sender_name ? `${msg.sender_name} resumed playback` : 'All ready — playing'
    addEvent(label, 'normal')
    cancelBuffering()
  }
  if (msg.type === 'pause') {
    addEvent(`${msg.sender_name} paused playback`, 'normal')
    cancelBuffering()
  }
  if (msg.type === 'seek')  addEvent(`${msg.sender_name} seeked to ${fmt(msg.position)}`, 'normal')

  if (msg.type === 'play') {
    // The message took ~half an RTT to get here
    clock.set({ position: msg.position + (rtt.value || 0) / 2000, playing: true })
  } else if (msg.type === 'pause') {
    clock.set({ position: msg.position, playing: false })
  } else if (msg.type === 'seek') {
    clock.set({ position: msg.position })
  } else if (msg.type === 'speed') {
    clock.set({ speed: msg.rate })
  }

  if (playerReady.value) applySyncMsg(msg)
}

// Bring the local player in line with the room clock (after open, reconnect, denial)
function followRoom() {
  if (buffering.value) {
    startReadyWait()
    return
  }
  player.seekTo(clock.current())
  if (clock.isPlaying()) player.play()
  else player.pause()
}

// Part of a ready-check: pause, seek to the agreed spot, report ready once buffered
function startReadyWait() {
  cancelPlayable?.()
  clearTimeout(bufferingTimeout)
  player.pause()
  player.seekTo(clock.current())
  cancelPlayable = whenPlayable(player.audio, sendReady)
  bufferingTimeout = setTimeout(sendReady, READY_FALLBACK_MS)
}

function sendReady() {
  cancelBuffering()
  send({ type: 'ready' })
}

function cancelBuffering() {
  buffering.value = false
  clearTimeout(bufferingTimeout)
  bufferingTimeout = null
  cancelPlayable?.()
  cancelPlayable = null
}

// Autoplay was refused: this click is the user gesture the browser wants
function resumeBlockedAudio() {
  player.seekTo(clock.current())
  player.play()
}

// The server checks the token when we join, so it has to be a current one
async function roomToken() {
  try {
    return await freshToken()
  } catch (e) {
    if (!auth.token) signIn()
    else fatalError.value = e.message
    return null
  }
}

// Joins the room; opens it if it isn't there (any more) and we know a book for it
let inRoom = false
async function enterRoom() {
  inRoom = false
  const token = await roomToken()
  if (!token) return
  const book = roomState.item?.id ?? linkedBook
  if (book) {
    send({
      type: 'create_room',
      room_id: roomId.value,
      abs_token: token,
      item_id: book, // the server looks up title, author and our progress
      settings: roomState.item ? { ...roomSettings } : loadRoomSettings(),
    })
  } else {
    send({ type: 'join', room_id: roomId.value, abs_token: token })
  }
}

function signIn() {
  router.replace({ path: '/', query: { next: route.fullPath } })
}

// Reloading the page, or sharing its address, brings back the book that's playing now
function keepInUrl(item) {
  if (!left) router.replace({ path: `/room/${roomId.value}`, query: { book: item.id } })
}

// Books are opened one after the other, so that the one before is saved and closed properly
let openedBook = null
let bookQueue = Promise.resolve()
function openBook(item) {
  openedBook = item.id
  playerReady.value = false
  bookError.value = ''
  bookQueue = bookQueue.then(() => switchPlayerTo(item))
}

async function switchPlayerTo(item) {
  const outdated = () => left || openedBook !== item.id
  if (outdated()) return
  alignPlan = createAlignPlan(player.findQuiet)
  chapters.value = []
  bookmarks.value = []
  try {
    // Saves our place in the previous book
    await player.close()
    if (outdated()) return
    const session = await player.open(item.id)
    if (left) await player.close()
    if (outdated()) return
    chapters.value = session.chapters ?? []
    bookmarkSaved.value = true
    setTimeout(() => { bookmarkSaved.value = false }, 5000)
    await loadBookmarks()
    if (outdated()) return
    playerReady.value = true
    followRoom()
  } catch (e) {
    if (outdated()) return
    console.warn('Could not open the book:', e)
    bookError.value = `You can't listen along: Audiobookshelf didn't open "${item.title}" for you. Your account may not have access to it.`
    if (buffering.value) sendReady()
  }
}

async function changeBook() {
  const book = pickedBook.value
  pickerDialog.value.close()
  const token = await roomToken()
  if (token) send({ type: 'change_item', abs_token: token, item_id: book.id })
}

let noticeTimer = null
function showNotice(text) {
  notice.value = text
  clearTimeout(noticeTimer)
  noticeTimer = setTimeout(() => { notice.value = '' }, 12_000)
}

function setKeepAwake(on) {
  keepAwake.value = on
  saveKeepAwake(on)
}

function setPref(key, value) {
  prefs[key] = value
  saveDevicePrefs(prefs)
  if (key === 'audioTiming') {
    player.setAhead(value / 1000)
    // Jump, so the effect can be heard right away
    if (playerReady.value && !buffering.value) player.seekTo(clock.current())
  }
}

async function toggleChapters() {
  setPref('showChapters', !prefs.showChapters)
  await nextTick()
  // On phones the list opens below the player
  chapterPanel.value?.scrollIntoView({ block: 'nearest' })
}

function closeMobileHint() {
  showMobileHint.value = false
  if (hintDontShowAgain.value) dismissMobileHint()
  // This click is a user gesture: a good moment for what browsers refuse without one
  wakeLock.acquire()
  if (player.blocked.value) resumeBlockedAudio()
}

function updateSetting(key, value) {
  if (!isHost.value) return
  const settings = { ...roomSettings, [key]: value }
  // Remember for the next room this user creates
  saveRoomSettings(settings)
  send({ type: 'update_settings', settings })
}

function togglePlay() {
  if (player.blocked.value) {
    // Room is playing, only our browser refused: just join in locally
    resumeBlockedAudio()
    return
  }
  if (!canControl.value) return
  const pos = player.currentTime.value
  if (player.isPlaying.value) {
    player.pause()
    clock.set({ position: pos, playing: false })
    send({ type: 'pause', position: pos })
    addEvent('You paused playback', 'normal')
  } else {
    send({ type: 'play_intent', position: pos })
    addEvent('You started playback — waiting for all to buffer…', 'normal')
  }
}

function skip(seconds) {
  seekRoom(Math.max(0, player.currentTime.value + seconds))
}

function seekToBookmark(b) {
  seekRoom(b.time)
}

// Everyone loads the new spot first and then starts together, also if the room was paused
function playChapter(chapter) {
  if (!canControl.value) return
  send({ type: 'play_intent', position: chapter.start })
  addEvent(`You jumped to "${chapter.title}"`, 'normal')
}

// "Previous" first goes to the start of the current chapter, like in any player
const CHAPTER_START_S = 3
function stepChapter(step) {
  const inside = player.currentTime.value - (chapters.value[currentChapter.value]?.start ?? 0)
  const index = step < 0 && inside > CHAPTER_START_S ? currentChapter.value : currentChapter.value + step
  const chapter = chapters.value[Math.max(0, index)]
  if (!chapter) return
  if (player.isPlaying.value || buffering.value) playChapter(chapter)
  else seekRoom(chapter.start)
}

function seekRoom(pos) {
  if (!canControl.value) return
  player.seekTo(pos)
  clock.set({ position: pos })
  send({ type: 'seek', position: pos })
  addEvent(`You seeked to ${fmt(pos)}`, 'normal')
}

async function loadBookmarks() {
  if (!roomState.item?.id) return
  try {
    const data = await getBookmarks(roomState.item.id)
    bookmarks.value = Array.isArray(data) ? data.sort((a, b) => b.time - a.time) : []
  } catch (e) {
    console.warn('Failed to load bookmarks:', e)
  }
}

async function addBookmark() {
  if (!roomState.item?.id) return
  const time = player.currentTime.value
  const title = newBookmarkTitle.value.trim()
    || defaultBookmarkTitle(chapters.value[currentChapterIndex(chapters.value, time)], time)
  try {
    await createBookmark(roomState.item.id, time, title)
    newBookmarkTitle.value = ''
    await loadBookmarks()
  } catch (e) {
    console.warn('Failed to create bookmark:', e)
  }
}

// However the room is left (Leave, Logout, back button): save the position while signed in
let left = false
onBeforeRouteLeave(() => {
  left = true
  return player.close()
})

function leaveRoom() {
  router.push('/')
}

function copyLink() {
  // With the book, so the link can open the room again after everyone has left
  const book = roomState.item ? `?book=${roomState.item.id}` : ''
  const link = `${location.origin}/room/${roomId.value}${book}`
  // The clipboard API only exists on HTTPS and localhost
  if (navigator.clipboard) {
    navigator.clipboard.writeText(link)
    copied.value = true
    setTimeout(() => { copied.value = false }, 2000)
  }
  else window.prompt('Copy the invite link:', link)
}
</script>

<style scoped>
.room-page { display: flex; flex-direction: column; height: 100%; overflow: hidden; }
.room-header { display: flex; align-items: center; gap: 1rem; padding: 0.75rem 1.5rem; background: #16213e; border-bottom: 1px solid #0f3460; flex-wrap: wrap; }
.room-meta { flex: 1; }
.room-title { font-weight: 700; font-size: 1rem; color: #e0e0e0; }
.room-author { display: block; font-size: 0.8rem; color: #888; }
.room-code { font-size: 0.85rem; color: #aaa; display: flex; align-items: center; gap: 0.4rem; }
.btn-copy { background: none; border: none; cursor: pointer; font-size: 1rem; line-height: 1; }
.btn-header { background: #0f3460; border: 1px solid #1a4a80; border-radius: 6px; color: #ccc; padding: 0.4rem 0.8rem; cursor: pointer; font-size: 0.85rem; }
.btn-header:disabled { opacity: 0.4; cursor: default; }
.btn-header[aria-pressed=true] { border-color: #6c5ce7; color: #a29bfe; }
.btn-leave { background: #d63031; border: none; border-radius: 6px; color: #fff; padding: 0.4rem 1rem; cursor: pointer; font-size: 0.85rem; }

.room-body { display: flex; flex: 1; overflow: hidden; min-height: 0; }
.player-area { flex: 1; display: flex; flex-direction: column; align-items: center; padding: 2rem; overflow-y: auto; }
.chapter-panel { width: 280px; border-right: 1px solid #0f3460; padding: 1rem 0.6rem 1rem 1rem; background: #16213e; display: flex; flex-direction: column; }
.sidebar { width: 260px; border-left: 1px solid #0f3460; padding: 1rem; overflow-y: auto; background: #16213e; }

.notice { background: #00b894; color: #fff; border-radius: 8px; padding: 0.75rem 1rem; margin-bottom: 1rem; font-size: 0.85rem; max-width: 500px; }
.notice-info { background: #0f3460; }
.status { color: #888; margin: 3rem 0; }

.player { display: flex; flex-direction: column; align-items: center; gap: 1.5rem; width: 100%; max-width: 500px; }
.cover-wrap { width: 220px; height: 220px; border-radius: 12px; overflow: hidden; background: #0f3460; }
.cover { width: 100%; height: 100%; object-fit: cover; }

.now-chapter { margin-bottom: -0.75rem; max-width: 100%; font-size: 0.9rem; color: #a29bfe; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.controls { display: flex; gap: 1rem; align-items: center; }
.ctrl-btn { background: #16213e; border: 1px solid #0f3460; color: #ccc; padding: 0.6rem 1.2rem; border-radius: 8px; cursor: pointer; font-size: 0.9rem; }
.ctrl-btn:disabled { opacity: 0.4; cursor: default; }
.play-btn { font-size: 1.5rem; padding: 0.75rem 1.5rem; background: #6c5ce7; border-color: #6c5ce7; color: #fff; border-radius: 50%; width: 64px; height: 64px; display: flex; align-items: center; justify-content: center; }
.play-btn.buffering { background: #fdcb6e; border-color: #fdcb6e; color: #2d3436; }
.locked-notice { font-size: 0.8rem; color: #888; }
.btn-unblock { background: #fdcb6e; color: #2d3436; border: none; border-radius: 8px; padding: 0.6rem 1rem; cursor: pointer; font-weight: 600; }
.audio-error { font-size: 0.85rem; color: #ff7675; text-align: center; overflow-wrap: anywhere; }
.buffering-notice { font-size: 0.8rem; color: #fdcb6e; }

.volume-row { display: flex; align-items: center; justify-content: center; }
.volume-label { display: flex; align-items: center; gap: 0.5rem; font-size: 0.85rem; color: #aaa; white-space: nowrap; }
.volume-slider { width: 90px; accent-color: #6c5ce7; cursor: pointer; }

.sidebar h3, .chapter-panel h3 { margin: 0 0 0.75rem; font-size: 0.9rem; color: #aaa; }
.setting { display: flex; align-items: center; gap: 0.45rem; font-size: 0.8rem; color: #ccc; cursor: pointer; }
.setting input { accent-color: #6c5ce7; margin: 0; }
.sidebar-divider { border: none; border-top: 1px solid #0f3460; margin: 1rem 0; }
/* position: relative makes it the offsetParent the scroll position is computed from */
.chapter-list { list-style: none; padding: 0; margin: 0; flex: 1; min-height: 0; overflow-y: auto; position: relative; }
.chapter-item { display: flex; justify-content: space-between; align-items: baseline; gap: 0.4rem; width: 100%; padding: 0.4rem 0.5rem; background: none; border: none; border-radius: 4px; color: #ccc; font: inherit; font-size: 0.8rem; text-align: left; cursor: pointer; }
.chapter-item:hover:enabled { background: #0f3460; }
.chapter-item:disabled { cursor: default; }
.chapter-item.current { background: #0f3460; color: #a29bfe; font-weight: 600; }
.chapter-title { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; }
.chapter-time { color: #a29bfe; flex-shrink: 0; font-variant-numeric: tabular-nums; }
.bookmark-add { display: flex; gap: 0.4rem; margin-bottom: 0.6rem; }
.bookmark-input { flex: 1; min-width: 0; padding: 0.3rem 0.5rem; background: #0f3460; border: 1px solid #1a4a80; border-radius: 4px; color: #fff; font-size: 0.8rem; }
.bookmark-input::placeholder { color: #555; }
.btn-bookmark-add { background: #6c5ce7; border: none; border-radius: 4px; color: #fff; padding: 0.3rem 0.6rem; cursor: pointer; font-size: 0.8rem; white-space: nowrap; }
.bookmark-list { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 0.35rem; }
.bookmark-item { display: flex; justify-content: space-between; align-items: baseline; gap: 0.4rem; font-size: 0.8rem; }
.bookmark-title { color: #ccc; overflow-wrap: anywhere; min-width: 0; flex: 1; }
.bookmark-time { color: #6c5ce7; white-space: nowrap; flex-shrink: 0; font-variant-numeric: tabular-nums; }
.bookmark-empty { font-size: 0.8rem; color: #555; }
.bookmark-seekable { cursor: pointer; }
.bookmark-seekable:hover .bookmark-time { color: #a29bfe; }
.participant-list { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 0.5rem; }
.participant-list li { font-size: 0.9rem; color: #e0e0e0; display: flex; align-items: center; gap: 0.5rem; }
.participant-list li.host { color: #a29bfe; font-weight: 600; }
.host-badge { font-size: 0.7rem; background: #6c5ce7; color: #fff; padding: 0.15rem 0.4rem; border-radius: 4px; }
.fatal { display: flex; flex-direction: column; align-items: center; justify-content: center; height: 100vh; gap: 1rem; color: #ff7675; }
.fatal button { background: #6c5ce7; border: none; border-radius: 6px; color: #fff; padding: 0.6rem 1.5rem; cursor: pointer; }

.event-log { flex-shrink: 0; height: 9rem; overflow-y: auto; background: #080815; border-top: 1px solid #0f3460; padding: 0.5rem 1rem; font-family: monospace; font-size: 0.8rem; display: flex; flex-direction: column; gap: 0.2rem; }
.event-entry { display: flex; gap: 0.75rem; }
.event-time { color: #667; flex-shrink: 0; }
.event-normal .event-msg { color: #99a; }
.event-alert .event-msg { color: #e17055; }

.book-dialog { margin: auto; padding: 0; width: min(900px, calc(100vw - 2rem)); height: calc(100dvh - 4rem); border: 1px solid #0f3460; border-radius: 12px; background: #1a1a2e; color: #e0e0e0; overflow: hidden; }
.book-dialog[open] { display: flex; flex-direction: column; }
.book-dialog::backdrop { background: rgba(0,0,0,0.6); }
.book-dialog header, .book-dialog footer { display: flex; align-items: center; justify-content: space-between; gap: 1rem; padding: 0.9rem 1.25rem; background: #16213e; }
.book-dialog h2 { margin: 0; font-size: 1.1rem; }
.book-dialog-body { flex: 1; min-height: 0; overflow-y: auto; padding: 1.25rem; }
.btn-confirm { background: #6c5ce7; border: none; border-radius: 6px; color: #fff; padding: 0.6rem 1.2rem; cursor: pointer; font-size: 0.95rem; white-space: nowrap; }

.hint-overlay { position: fixed; inset: 0; background: rgba(0,0,0,0.7); display: flex; align-items: center; justify-content: center; padding: 1rem; z-index: 100; }
.hint-card { background: #16213e; border-radius: 12px; padding: 1.5rem; width: 100%; max-width: 380px; display: flex; flex-direction: column; gap: 0.75rem; }
.hint-card h3 { margin: 0; color: #e0e0e0; }
.hint-card p { margin: 0; font-size: 0.9rem; color: #ccc; line-height: 1.4; }
.hint-card .setting { font-size: 0.9rem; }
.hint-ok { padding: 0.65rem; background: #6c5ce7; border: none; border-radius: 6px; color: #fff; font-size: 1rem; cursor: pointer; }

/* Small windows: leave room for the player */
@media (max-width: 1000px) {
  .chapter-panel, .sidebar { width: 200px; }
}
/* Phones: player, chapters and sidebar stack in one scrolling column; header and event log stay put */
@media (max-width: 700px) {
  .room-header { gap: 0.5rem; padding: 0.6rem 1rem; }
  .room-meta { flex-basis: 60%; min-width: 0; }
  .btn-header { padding: 0.4rem 0.45rem; font-size: 0.8rem; }
  .room-code, .btn-header { order: 1; } /* second row; Leave stays next to the title */
  .room-title { font-size: 0.95rem; }
  .room-code { margin-right: auto; }
  .room-body { flex-direction: column; overflow-y: auto; }
  .player-area { flex: none; padding: 1rem; overflow: visible; }
  .player { gap: 1.1rem; }
  .controls { gap: 0.5rem; }
  .ctrl-btn:not(.play-btn) { padding: 0.6rem 0.65rem; }
  .cover-wrap { width: min(220px, 55vw); height: min(220px, 55vw); }
  .player-area { order: -1; }
  .chapter-panel { width: auto; flex: none; max-height: 60vh; border-right: none; border-top: 1px solid #0f3460; }
  .sidebar { width: auto; flex: none; overflow: visible; border-left: none; border-top: 1px solid #0f3460; }
  .setting, .chapter-item, .bookmark-item, .bookmark-input, .btn-bookmark-add { font-size: 0.9rem; }
  .bookmark-item { padding: 0.25rem 0; }
  .chapter-item { padding: 0.5rem 0.4rem; }
  .event-log { height: 5.5rem; font-size: 0.72rem; padding: 0.35rem 1rem calc(0.35rem + env(safe-area-inset-bottom)); }
}
</style>
