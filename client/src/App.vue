<template>
  <div class="app-root">
    <nav class="nav">
      <span class="nav-brand">🎧 ABS Party</span>
      <span v-if="auth.username" class="nav-user">
        {{ auth.username }}
        <button class="btn-sm" @click="logout">Logout</button>
      </span>
    </nav>
    <div class="app-content">
      <router-view />
    </div>
  </div>
</template>

<script setup>
import { provide } from 'vue'
import { useRouter } from 'vue-router'
import { auth, logout as endSession } from './api/session.js'

const props = defineProps({
  absBaseUrl: { type: String, default: '' },
})

const router = useRouter()

async function logout() {
  // Leaves an open room first: it still needs the session to save progress
  await router.push('/')
  await endSession()
}

provide('ABS_BASE', props.absBaseUrl)
</script>

<style scoped>
.nav {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 0.75rem 1.5rem;
  background: #16213e;
  border-bottom: 1px solid #0f3460;
}
/* dvh: mobile browsers' 100vh includes the area behind their URL bar */
.app-root { display: flex; flex-direction: column; height: 100vh; height: 100dvh; overflow: hidden; }
.app-content { flex: 1; overflow: hidden; min-height: 0; }
.nav-brand { font-size: 1.2rem; font-weight: 700; color: #a29bfe; }
.nav-user { display: flex; align-items: center; gap: 0.75rem; font-size: 0.9rem; }
.btn-sm { padding: 0.25rem 0.75rem; background: #6c5ce7; border: none; border-radius: 4px; color: #fff; cursor: pointer; font-size: 0.8rem; }
@media (max-width: 700px) {
  .nav { padding: 0.6rem 1rem; }
}
</style>
