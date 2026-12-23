<template>
  <div class="progress-wrap">
    <span class="time">{{ fmt(shown) }}</span>
    <div class="bar" @pointermove="onHover" @pointerleave="hover = null">
      <input
        type="range"
        class="progress"
        :aria-label="inChapter ? 'Position in the chapter' : 'Position in the book'"
        :aria-valuetext="tooltip(shown)"
        :value="shown"
        :max="length || 1"
        step="1"
        :disabled="disabled"
        @input="onDrag"
        @change="onRelease"
      />
      <output v-if="hint" class="tooltip" :style="{ left: `${hint.x}px` }">{{ tooltip(hint.value) }}</output>
    </div>
    <span class="time">{{ fmt(length) }}</span>
  </div>
</template>

<script setup>
import { computed, ref } from 'vue'
import { currentChapterIndex } from '../utils/chapters.js'
import { fmt } from '../utils/time.js'

const props = defineProps({
  /** The part of the book the bar covers, { start, end } in seconds */
  span: { type: Object, required: true },
  time: { type: Number, required: true },
  inChapter: Boolean,
  chapters: { type: Array, default: () => [] },
  disabled: Boolean,
})
const emit = defineEmits(['seek'])

const THUMB = 16 // px, about the same in every browser

// While dragging, the bar stays with the chapter it started in, even if playback moves on
const drag = ref(null)
const hover = ref(null)
const span = computed(() => drag.value?.span ?? props.span)
const length = computed(() => Math.max(0, span.value.end - span.value.start))
const shown = computed(() => drag.value?.value ?? Math.max(0, props.time - span.value.start))
const hint = computed(() => drag.value ?? hover.value)

function tooltip(value) {
  if (props.inChapter) return fmt(value)
  const chapter = props.chapters[currentChapterIndex(props.chapters, value)]
  return chapter ? `${fmt(value)} · ${chapter.title}` : fmt(value)
}

function onHover(evt) {
  const box = evt.currentTarget.getBoundingClientRect()
  const x = Math.min(Math.max(evt.clientX - box.left, 0), box.width)
  const fraction = Math.min(Math.max((x - THUMB / 2) / (box.width - THUMB), 0), 1)
  hover.value = { x, value: fraction * length.value }
}

function onDrag(evt) {
  const value = Number(evt.target.value)
  const x = THUMB / 2 + (value / (length.value || 1)) * (evt.target.clientWidth - THUMB)
  drag.value = { x, value, span: span.value }
}

function onRelease(evt) {
  const { start, end } = span.value
  let position = start + Number(evt.target.value)
  // The very end of a chapter is the start of the next one
  if (props.inChapter) position = Math.max(start, Math.min(position, end - 1))
  emit('seek', position)
  drag.value = null
}
</script>

<style scoped>
.progress-wrap { display: flex; align-items: center; gap: 0.75rem; width: 100%; }
.time { font-size: 0.8rem; color: #888; white-space: nowrap; min-width: 45px; font-variant-numeric: tabular-nums; }
.bar { position: relative; flex: 1; min-width: 0; display: flex; }
.progress { width: 100%; margin: 0; accent-color: #6c5ce7; cursor: pointer; }
/* Otherwise the disabled bar swallows the pointer and shows no tooltip */
.progress:disabled { pointer-events: none; }
.tooltip { position: absolute; bottom: calc(100% + 8px); transform: translateX(-50%); padding: 0.25rem 0.5rem; max-width: 260px; overflow: hidden; text-overflow: ellipsis; background: #080815; border: 1px solid #1a4a80; border-radius: 6px; color: #e0e0e0; font-size: 0.8rem; white-space: nowrap; pointer-events: none; z-index: 5; }
</style>
