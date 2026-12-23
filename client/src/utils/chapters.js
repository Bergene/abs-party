/** Index of the chapter playing at `time`, or -1. `chapters` is ABS's list, in book order. */
export function currentChapterIndex(chapters, time) {
  return chapters.findLastIndex((c) => c.start <= time)
}
