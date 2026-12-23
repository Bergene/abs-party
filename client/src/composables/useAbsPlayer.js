import { ref, onUnmounted } from 'vue'
import Hls from 'hls.js'
import { isVbrMp3 } from '../utils/vbr.js'
import { startPlaybackSession, syncProgress, closeSession, getProgress, createBookmark, hlsUrl, trackUrl, exactTrackUrl, prepareExactTrack } from '../api/abs.js'

const SYNC_INTERVAL_MS = 10_000
// Never exactly 1: Firefox clicks every time it switches between plain and adjusted playback
const NORMAL_RATE = 1.0001

// ABS answers 404 for a segment it hasn't transcoded yet; hls.js would give up on that
const HLS_FRAG_POLICY = {
  default: {
    maxTimeToFirstByteMs: 10_000,
    maxLoadTimeMs: 120_000,
    timeoutRetry: { maxNumRetry: 4, retryDelayMs: 0, maxRetryDelayMs: 0 },
    errorRetry: {
      maxNumRetry: 8,
      retryDelayMs: 1000,
      maxRetryDelayMs: 8000,
      shouldRetry: (config, count, _isTimeout, resp, retry) =>
        resp?.code === 404 ? count < config.maxNumRetry : retry,
    },
  },
}

export function useAbsPlayer(absBase) {
  const audio = new Audio()
  // Buffer actively while paused; the default ("metadata" in most browsers) stops after the
  // header, so a ready-check would never see enough data before playback starts
  audio.preload = 'auto'
  const sessionId = ref(null)
  const currentTime = ref(0)
  const duration = ref(0)
  const isPlaying = ref(false)
  // True when the browser refused to start audio without a user gesture (autoplay policy)
  const blocked = ref(false)
  // True when the audio can't be loaded (ABS unreachable from this browser, unsupported file, ...)
  const failed = ref(false)
  const saved = parseFloat(localStorage.getItem('absPartyVolume'))
  if (isFinite(saved) && saved >= 0 && saved <= 1) {
    audio.volume = saved
  }
  const volume = ref(audio.volume)

  let hls = null
  // For direct-play multi-track books: all tracks + current index
  let tracks = []
  let trackIndex = 0
  // Where to go in the track that's being loaded, once it can seek
  let pendingTime = null
  // Track index -> whether the party server has an exact version of that (VBR MP3) track
  const exactTracks = new Map()
  let loadId = 0
  // Seconds this device plays ahead of the room, to make up for slow speakers
  let ahead = 0
  let speed = 1
  let nudge = 0

  let syncTimer = null
  let listenedSinceSync = 0
  let lastSyncTime = 0
  let currentItemId = null

  audio.addEventListener('error', () => {
    const track = tracks[trackIndex]
    if (track && exactTracks.get(track.index)) {
      // This browser can't play the exact version: use the ordinary one
      exactTracks.set(track.index, false)
      pendingTime ??= audio.currentTime
      loadDirectTrack(track)
      if (isPlaying.value) play()
      return
    }
    failed.value = true
  })
  audio.addEventListener('loadedmetadata', () => {
    failed.value = false
    if (pendingTime !== null) audio.currentTime = pendingTime
    pendingTime = null
  })
  audio.addEventListener('timeupdate', () => {
    currentTime.value = position()
  })
  audio.addEventListener('durationchange', () => {
    // Report total book duration from the last track's end
    if (tracks.length > 0) {
      const last = tracks[tracks.length - 1]
      duration.value = last.startOffset + last.duration
    } else {
      duration.value = audio.duration
    }
  })
  // Advance to next track when current one finishes (direct-play multi-track)
  audio.addEventListener('ended', () => {
    if (!hls && trackIndex < tracks.length - 1) {
      trackIndex++
      loadDirectTrack(tracks[trackIndex])
      audio.play().catch(() => {})
    } else {
      isPlaying.value = false
    }
  })

  async function open(libraryItemId) {
    currentItemId = libraryItemId

    await savePreJoinBookmark(libraryItemId)

    const session = await startPlaybackSession(libraryItemId)
    sessionId.value = session.id

    const audioTracks = session.audioTracks ?? []

    // Set duration immediately from session data so the progress bar is correct
    // before the audio element fires durationchange (which only happens on play).
    if (audioTracks.length > 0) {
      const last = audioTracks[audioTracks.length - 1]
      duration.value = (last.startOffset ?? 0) + (last.duration ?? 0)
    } else if (session.duration) {
      duration.value = session.duration
    }

    if (audioTracks.length > 0) {
      const first = audioTracks[0]
      if (first.contentUrl?.includes('.m3u8')) {
        loadHls(hlsUrl(first), session.currentTime)
      } else {
        tracks = audioTracks
        trackIndex = 0
        loadDirectTrack(first)
      }
    }

    startSyncTimer()
    return session
  }

  function loadHls(src, startPosition) {
    hls?.destroy()
    if (Hls.isSupported()) {
      hls = new Hls({ startPosition: startPosition || -1, fragLoadPolicy: HLS_FRAG_POLICY })
      hls.on(Hls.Events.ERROR, (_evt, data) => { if (data.fatal) failed.value = true })
      hls.loadSource(src)
      hls.attachMedia(audio)
    } else {
      // Safari has native HLS
      audio.src = src
    }
  }

  function loadDirectTrack(track) {
    const id = ++loadId
    if (isVbrMp3(track) && !exactTracks.has(track.index)) {
      // Not audio we could play in the meantime
      pendingTime ??= 0
      audio.removeAttribute('src')
      audio.load()
      prepareTrack(track).then(() => {
        if (id !== loadId) return
        setSource(track)
        if (isPlaying.value) play()
      })
    } else {
      setSource(track)
    }
  }

  function setSource(track) {
    audio.src = exactTracks.get(track.index)
      ? exactTrackUrl(sessionId.value, track)
      : trackUrl(absBase, sessionId.value, track)
    audio.load()
    applyRate() // load() resets it
    const next = tracks[trackIndex + 1]
    if (next && isVbrMp3(next) && !exactTracks.has(next.index)) prepareTrack(next)
  }

  async function prepareTrack(track) {
    const session = sessionId.value
    const exact = await prepareExactTrack(session, track)
    if (session === sessionId.value) exactTracks.set(track.index, exact)
  }

  /** Exact position in the book; the `currentTime` ref is only updated a few times a second */
  function position() {
    const played = (tracks[trackIndex]?.startOffset ?? 0) + (pendingTime ?? audio.currentTime)
    return Math.max(0, played - ahead)
  }

  /** From the next seek on */
  function setAhead(seconds) {
    ahead = seconds
  }

  /** False while the audio at the current position is still loading */
  function hasData() {
    return !audio.seeking && audio.readyState >= HTMLMediaElement.HAVE_FUTURE_DATA
  }

  async function savePreJoinBookmark(libraryItemId) {
    try {
      const progress = await getProgress(libraryItemId)
      const time = Math.max(0, progress?.currentTime ?? 0)
      const ts = new Date().toISOString().slice(0, 19)
      await createBookmark(libraryItemId, time, `pre_party_${ts}`)
    } catch (e) {
      console.warn('Could not save pre-join bookmark:', e)
    }
  }

  function play() {
    isPlaying.value = true
    blocked.value = false
    Promise.resolve(audio.play()).catch((e) => {
      // AbortError = interrupted by pause()/load(); that caller already set the state
      if (e?.name === 'AbortError') return
      isPlaying.value = false
      if (e?.name === 'NotAllowedError') blocked.value = true
    })
  }

  function pause() {
    audio.pause()
    isPlaying.value = false
    blocked.value = false
  }

  function seekTo(position) {
    const seconds = Math.max(0, position + ahead)
    if (hls) {
      audio.currentTime = seconds
    } else if (tracks.length > 1) {
      // Find which track contains this absolute position
      let idx = 0
      for (let i = 0; i < tracks.length; i++) {
        if (seconds < tracks[i].startOffset + tracks[i].duration) {
          idx = i
          break
        }
        idx = i
      }
      const inTrackTime = seconds - (tracks[idx]?.startOffset ?? 0)
      if (idx !== trackIndex) {
        trackIndex = idx
        pendingTime = inTrackTime
        loadDirectTrack(tracks[trackIndex])
        // load() stopped the element
        if (isPlaying.value) play()
      } else if (pendingTime !== null) {
        pendingTime = inTrackTime
      } else {
        audio.currentTime = inTrackTime
      }
    } else {
      audio.currentTime = seconds
    }
    currentTime.value = position
  }

  function setSpeed(rate) {
    speed = rate
    applyRate()
  }

  /** Play a fraction faster (> 0) or slower (< 0) than the room's speed, to close a gap */
  function setNudge(fraction) {
    nudge = fraction
    applyRate()
  }

  function applyRate() {
    const rate = speed * (1 + nudge) * NORMAL_RATE
    // Stretching sound to keep its pitch is audible in Chromium, the pitch of a 1-3% change
    // hardly is. A real speed setting does need it.
    audio.preservesPitch = speed !== 1
    if (audio.playbackRate !== rate) audio.playbackRate = rate
  }

  function setVolume(v) {
    audio.volume = v
    volume.value = v
    localStorage.setItem('absPartyVolume', v)
  }

  function startSyncTimer() {
    clearInterval(syncTimer)
    lastSyncTime = audio.currentTime

    syncTimer = setInterval(async () => {
      if (!sessionId.value) return
      const now = currentTime.value
      const delta = Math.max(0, now - lastSyncTime)
      listenedSinceSync += isPlaying.value ? delta : 0
      lastSyncTime = now

      if (listenedSinceSync >= 10) {
        try {
          await syncProgress(sessionId.value, now, listenedSinceSync)
          listenedSinceSync = 0
        } catch (e) {
          console.warn('Progress sync failed:', e)
        }
      }
    }, SYNC_INTERVAL_MS)
  }

  async function close() {
    clearInterval(syncTimer)
    audio.pause()
    hls?.destroy()
    hls = null
    tracks = []
    trackIndex = 0
    pendingTime = null
    loadId++ // a track still being prepared must not start
    exactTracks.clear()
    if (sessionId.value && currentItemId) {
      const time = Math.max(0, currentTime.value)
      const ts = new Date().toISOString().slice(0, 19)
      try {
        await createBookmark(currentItemId, time, `leave_${ts}`)
      } catch {}
      try {
        await closeSession(sessionId.value, time, listenedSinceSync)
      } catch {}
    }
    sessionId.value = null
    isPlaying.value = false
  }

  onUnmounted(close)

  return { open, play, pause, seekTo, setSpeed, setNudge, setAhead, setVolume, close, position, hasData, currentTime, duration, volume, isPlaying, blocked, failed, audio }
}
