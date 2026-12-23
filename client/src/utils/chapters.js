/** Index of the chapter playing at `time`, or -1. `chapters` is ABS's list, in book order. */
export function currentChapterIndex(chapters, time) {
  return chapters.findLastIndex((c) => c.start <= time)
}

// In long chapters, and in books without any
const LONGEST_STRETCH = 15 * 60

/** Changes at each chapter, and now and then within a long one: where players re-align. */
export function alignSpot(chapters, time) {
  const index = currentChapterIndex(chapters, time)
  return `${index}/${Math.floor((time - (chapters[index]?.start ?? 0)) / LONGEST_STRETCH)}`
}

/** `{ start, end }` in seconds of the chapter at `index`, or null if there is none. */
export function chapterSpan(chapters, index, duration) {
  const chapter = chapters[index]
  if (!chapter) return null
  const end = chapters[index + 1]?.start ?? chapter.end ?? duration
  return end > chapter.start ? { start: chapter.start, end } : null
}
