/** Index of the chapter playing at `time`, or -1. `chapters` is ABS's list, in book order. */
export function currentChapterIndex(chapters, time) {
  return chapters.findLastIndex((c) => c.start <= time)
}

/** `{ start, end }` in seconds of the chapter at `index`, or null if there is none. */
export function chapterSpan(chapters, index, duration) {
  const chapter = chapters[index]
  if (!chapter) return null
  const end = chapters[index + 1]?.start ?? chapter.end ?? duration
  return end > chapter.start ? { start: chapter.start, end } : null
}
