import { currentChapterIndex } from './chapters.js'

// Players re-align at the start of each chapter and about every five minutes in between, at the
// quietest moment within reach. That makes 2 to 8 minutes from one to the next, or less in short
// chapters.
const INTERVAL = 5 * 60
const REACH = 45

/**
 * Where players re-align in a book. Everyone comes to the same moments, as they're counted from
 * the start of the chapter. `findQuiet(from, to)` resolves to the quietest moment, or null.
 */
export function createAlignPlan(findQuiet) {
  // Planned moment -> the quiet one nearby, once we know
  const moments = new Map()

  function moment(planned) {
    if (!moments.has(planned)) {
      moments.set(planned, planned)
      findQuiet(planned - REACH, planned + REACH)
        .then((at) => { if (at != null) moments.set(planned, at) })
        .catch(() => {})
    }
    return moments.get(planned)
  }

  /** `spot` changes whenever a moment has passed; `next` is when that will be, or null */
  return function look(time, chapters, duration) {
    const index = currentChapterIndex(chapters, time)
    const start = chapters[index]?.start ?? 0
    const end = chapters[index + 1]?.start ?? duration
    if (!(end > start)) return { spot: `${index}/0`, next: null }

    const parts = Math.max(1, Math.round((end - start) / INTERVAL))
    const length = (end - start) / parts
    const near = Math.min(parts - 1, Math.max(0, Math.round((time - start) / length)))
    const part = near > 0 && time < moment(start + near * length) ? near - 1 : near
    return {
      spot: `${index}/${part}`,
      next: part + 1 < parts ? moment(start + (part + 1) * length) : end,
    }
  }
}
