<template>
  <div class="page">
    <div class="picker">
      <header class="picker-header">
        <h2>Pick an audiobook</h2>
        <button class="btn-ghost" @click="router.back()">← Back</button>
      </header>
      <p v-if="route.query.room" class="hint">
        {{ reason || `Room "${route.query.room}" isn't open right now.` }} Pick a book to open it with.
      </p>

      <BookBrowser @pick="book => { picked = book }" />

      <div class="room-name-overlay" v-if="picked">
        <form class="overlay-card" @submit.prevent="createRoom">
          <h3>Create room for "{{ picked.title }}"?</h3>
          <label>Room code
            <input v-model="code" placeholder="Leave empty for a random one" maxlength="32" autocapitalize="none" spellcheck="false" />
          </label>
          <div class="room-options">
            <label class="option">
              <input type="checkbox" v-model="roomSettings.host_only_controls" />
              <span>Only I can control playback</span>
            </label>
            <label class="option">
              <input type="checkbox" v-model="roomSettings.pause_on_join_leave" />
              <span>Pause when someone joins or leaves</span>
            </label>
          </div>
          <p v-if="error" class="error">{{ error }}</p>
          <div class="overlay-actions">
            <button type="button" @click="picked = null">Cancel</button>
            <button type="submit" class="primary">Create Room</button>
          </div>
        </form>
      </div>
    </div>
  </div>
</template>

<script setup>
import { ref, reactive, onMounted } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import BookBrowser from '../components/BookBrowser.vue'
import { getItem } from '../api/abs.js'
import { auth } from '../api/session.js'
import { loadRoomSettings, saveRoomSettings } from '../utils/roomSettings.js'
import { loadRoomCode, parseRoomCode, randomRoomCode, saveRoomCode } from '../utils/roomCode.js'

const route = useRoute()
const router = useRouter()

// Set by the room page when it sent the user here
const reason = history.state?.reason
const picked = ref(null)
const code = ref(route.query.room ?? loadRoomCode())
const error = ref('')
const roomSettings = reactive(loadRoomSettings())

onMounted(async () => {
  if (!auth.token) {
    router.replace('/')
    return
  }
  // Picked on the start page already
  if (route.query.book) {
    try {
      const item = await getItem(route.query.book)
      picked.value = { id: item.id, title: item.media?.metadata?.title || 'Unknown' }
    } catch (e) {
      console.warn('Could not load the picked book:', e)
    }
  }
})

function createRoom() {
  const own = code.value.trim()
  const roomCode = own ? parseRoomCode(own) : randomRoomCode()
  if (!roomCode) {
    error.value = 'A room code has 3 to 32 letters (a-z), digits or dashes.'
    return
  }
  // A code from a link is only for this time
  if (!route.query.room) saveRoomCode(own)
  // Room.vue reads these back when sending create_room
  saveRoomSettings(roomSettings)
  router.push({ path: `/room/${roomCode}`, query: { book: picked.value.id }, state: { picked: true } })
}
</script>

<style scoped>
.page { height: 100%; overflow-y: auto; padding: 1.5rem; box-sizing: border-box; }
.picker { max-width: 900px; margin: 0 auto; }
.picker-header { display: flex; align-items: center; justify-content: space-between; margin-bottom: 1rem; }
h2 { margin: 0; }
.btn-ghost { background: none; border: 1px solid #444; color: #ccc; padding: 0.4rem 0.9rem; border-radius: 6px; cursor: pointer; }
.error { color: #ff7675; }
.room-name-overlay { position: fixed; inset: 0; background: rgba(0,0,0,0.7); display: flex; align-items: center; justify-content: center; z-index: 100; }
.overlay-card { background: #16213e; border-radius: 12px; padding: 2rem; width: 100%; max-width: 380px; }
.overlay-card h3 { margin: 0 0 1rem; }
.overlay-card label { display: flex; flex-direction: column; gap: 0.25rem; font-size: 0.85rem; color: #aaa; margin-bottom: 1rem; }
.overlay-card input { padding: 0.6rem 0.75rem; border: 1px solid #0f3460; border-radius: 6px; background: #0f3460; color: #fff; font-size: 1rem; }
.room-options { display: flex; flex-direction: column; gap: 0.5rem; margin-bottom: 1.25rem; }
.overlay-card .option { flex-direction: row; align-items: center; gap: 0.5rem; margin: 0; font-size: 0.85rem; color: #ccc; cursor: pointer; }
.overlay-card .option input { padding: 0; accent-color: #6c5ce7; }
.overlay-actions { display: flex; gap: 0.75rem; }
.overlay-actions button { flex: 1; padding: 0.65rem; border: none; border-radius: 6px; cursor: pointer; background: #2d3436; color: #ccc; }
.overlay-actions .primary { background: #6c5ce7; color: #fff; }
.hint { margin: 0 0 1rem; padding: 0.75rem 1rem; border-radius: 8px; background: #0f3460; color: #e0e0e0; font-size: 0.9rem; }
@media (max-width: 700px) {
  .page { padding: 1rem; }
  .overlay-card { margin: 1rem; padding: 1.5rem; }
}
</style>
