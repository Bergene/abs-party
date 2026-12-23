<template>
  <section v-if="books.length > 0">
    <h3>Currently listening</h3>
    <div class="shelf">
      <button v-for="b in books" :key="b.id" class="book" :title="b.title" @click="$emit('pick', b)">
        <img v-if="b.hasCover" :src="`/api/abs-proxy/api/items/${b.id}/cover`" alt="" />
        <span v-else class="no-cover">🎵</span>
        <span class="track"><span :style="{ width: `${b.progress * 100}%` }"></span></span>
        <span class="title">{{ b.title }}</span>
        <span class="left">{{ Math.floor(b.progress * 100) }}%</span>
      </button>
    </div>
  </section>
</template>

<script setup>
import { onMounted, ref } from 'vue'
import { getBooksInProgress } from '../api/abs.js'

defineEmits(['pick'])
const books = ref([])

onMounted(async () => {
  // Only a shortcut: without it, the book can still be picked from the library
  try { books.value = await getBooksInProgress() } catch (e) { console.warn('No books in progress:', e) }
})
</script>

<style scoped>
section { min-width: 0; margin-bottom: 1.25rem; }
h3 { margin: 0 0 0.6rem; font-size: 0.95rem; color: #aaa; }
.shelf { display: flex; gap: 0.75rem; overflow-x: auto; padding-bottom: 0.5rem; }
.book { flex: 0 0 110px; width: 110px; display: flex; flex-direction: column; gap: 0.25rem; padding: 0; background: none; border: none; color: #e0e0e0; font: inherit; text-align: left; cursor: pointer; }
.book:hover .title { color: #a29bfe; }
img, .no-cover { width: 110px; height: 110px; border-radius: 8px; object-fit: cover; background: #0f3460; }
.no-cover { display: flex; align-items: center; justify-content: center; font-size: 2rem; }
.track { height: 4px; border-radius: 2px; background: #0f3460; overflow: hidden; }
.track span { display: block; height: 100%; background: #6c5ce7; }
.title { font-size: 0.8rem; line-height: 1.3; overflow: hidden; display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; }
.left { font-size: 0.75rem; color: #888; }
</style>
