<!-- Libraries to pick a book from; emits pick({ id, title }) -->
<template>
  <div>
  <div v-if="pageLoading" class="status">Loading libraries…</div>
  <div v-else-if="error" class="error">{{ error }}</div>

  <template v-else>
    <ContinueListening @pick="$emit('pick', $event)" />

    <div class="lib-tabs">
      <button
        v-for="lib in libraries"
        :key="lib.id"
        :class="['lib-tab', { active: selectedLibId === lib.id }]"
        @click="selectLib(lib.id)"
      >{{ lib.name }}</button>
    </div>

    <div class="toolbar">
      <input
        v-model="search"
        class="search"
        placeholder="Filter by title or author…"
      />
      <select v-model="sort" class="sort-select" @change="onSortChange">
        <option value="progress">Last listened</option>
        <option value="media.metadata.title">Title</option>
        <option value="addedAt">Date added</option>
      </select>
    </div>

    <div :class="['grid', { 'grid--loading': gridLoading }]">
      <div
        v-for="item in items"
        :key="item.id"
        class="book-card"
        @click="$emit('pick', { id: item.id, title: item.media?.metadata?.title || 'Unknown' })"
      >
        <img
          v-if="item.media?.coverPath"
          :src="`/api/abs-proxy/api/items/${item.id}/cover`"
          :alt="item.media.metadata.title"
          class="cover"
          @load="e => e.target.classList.add('loaded')"
        />
        <div v-else class="cover cover-placeholder">🎵</div>
        <div class="book-info">
          <div class="book-title">{{ item.media?.metadata?.title || 'Unknown' }}</div>
          <div class="book-author">{{ item.media?.metadata?.authorName || '' }}</div>
        </div>
      </div>
    </div>

    <div v-if="totalPages > 1 && !search" class="pagination">
      <button :disabled="page === 0" @click="changePage(page - 1)">‹</button>
      <span>{{ page + 1 }} / {{ totalPages }}</span>
      <button :disabled="page >= totalPages - 1" @click="changePage(page + 1)">›</button>
    </div>
  </template>
  </div>
</template>

<script setup>
import { ref, computed, onMounted, watch } from 'vue'
import ContinueListening from './ContinueListening.vue'
import { getLibraries, getLibraryItems, searchLibraryItems } from '../api/abs.js'

defineEmits(['pick'])

const libraries = ref([])
const selectedLibId = ref('')
const items = ref([])
const pageLoading = ref(true)
const gridLoading = ref(false)
const error = ref('')
const search = ref('')
const sort = ref('progress')
const page = ref(0)
const totalItems = ref(0)
const PAGE_SIZE = 40

const totalPages = computed(() => Math.ceil(totalItems.value / PAGE_SIZE))

let searchDebounce = null
watch(search, () => {
  clearTimeout(searchDebounce)
  searchDebounce = setTimeout(() => {
    page.value = 0
    loadResults()
  }, 350)
})

onMounted(async () => {
  try {
    const data = await getLibraries()
    libraries.value = data.libraries || []
    if (libraries.value.length > 0) {
      await selectLib(libraries.value[0].id)
    }
  } catch (e) {
    error.value = 'Failed to load libraries. Are you still signed in?'
  } finally {
    pageLoading.value = false
  }
})

async function selectLib(libId) {
  selectedLibId.value = libId
  page.value = 0
  await loadResults()
}

async function loadResults() {
  gridLoading.value = true
  try {
    const q = search.value.trim()
    if (q) {
      items.value = await searchLibraryItems(selectedLibId.value, q)
      totalItems.value = 0
    } else {
      const desc = sort.value !== 'media.metadata.title'
      const data = await getLibraryItems(selectedLibId.value, page.value, sort.value, desc)
      items.value = data.results || []
      totalItems.value = data.total || 0
    }
    if (sort.value === 'media.metadata.title') {
      items.value = [...items.value].sort((a, b) => {
        const ta = a.media?.metadata?.title?.toLowerCase() ?? ''
        const tb = b.media?.metadata?.title?.toLowerCase() ?? ''
        return ta.localeCompare(tb)
      })
    }
  } catch (e) {
    error.value = 'Failed to load.'
  } finally {
    gridLoading.value = false
  }
}

async function changePage(p) {
  page.value = p
  await loadResults()
}

async function onSortChange() {
  clearTimeout(searchDebounce)
  page.value = 0
  await loadResults()
}
</script>

<style scoped>
.lib-tabs { display: flex; gap: 0.5rem; flex-wrap: wrap; margin-bottom: 0.75rem; }
.lib-tab { background: #16213e; border: 1px solid #0f3460; color: #ccc; padding: 0.35rem 0.9rem; border-radius: 20px; cursor: pointer; font-size: 0.85rem; }
.lib-tab.active { background: #6c5ce7; border-color: #6c5ce7; color: #fff; }
.toolbar { display: flex; gap: 0.75rem; margin-bottom: 1rem; }
.search { flex: 1; padding: 0.6rem 0.75rem; border: 1px solid #0f3460; border-radius: 6px; background: #16213e; color: #fff; font-size: 1rem; }
.sort-select { padding: 0.6rem 0.75rem; border: 1px solid #0f3460; border-radius: 6px; background: #16213e; color: #ccc; font-size: 0.85rem; cursor: pointer; }
.grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(140px, 1fr)); gap: 1rem; transition: opacity 0.15s; }
.grid--loading { opacity: 0.4; pointer-events: none; }
.book-card { background: #16213e; border-radius: 8px; overflow: hidden; cursor: pointer; transition: transform 0.15s; }
.book-card:hover { transform: translateY(-3px); }
.cover { width: 100%; aspect-ratio: 1; object-fit: cover; background: #0f3460; filter: blur(8px); opacity: 0; transition: filter 0.35s ease, opacity 0.35s ease; }
.cover.loaded { filter: blur(0); opacity: 1; }
.cover-placeholder { width: 100%; aspect-ratio: 1; background: #0f3460; display: flex; align-items: center; justify-content: center; font-size: 2.5rem; filter: none; opacity: 1; }
.book-info { padding: 0.5rem; }
.book-title { font-size: 0.8rem; font-weight: 600; color: #e0e0e0; line-height: 1.3; }
.book-author { font-size: 0.75rem; color: #888; margin-top: 0.2rem; }
.pagination { display: flex; align-items: center; gap: 1rem; justify-content: center; margin-top: 1.5rem; }
.pagination button { background: #16213e; border: 1px solid #0f3460; color: #ccc; padding: 0.4rem 0.9rem; border-radius: 6px; cursor: pointer; }
.pagination button:disabled { opacity: 0.4; cursor: default; }
.status { text-align: center; color: #888; padding: 3rem; }
.error { color: #ff7675; }
@media (max-width: 700px) {
  .grid { grid-template-columns: repeat(auto-fill, minmax(105px, 1fr)); gap: 0.75rem; }
  .toolbar { flex-wrap: wrap; }
  .search { flex-basis: 100%; }
}
</style>
