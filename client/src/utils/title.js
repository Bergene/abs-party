import { fmt } from './time.js'

export function shortenTitle(title) {
  // Strip trailing parenthetical annotations, e.g. "(Unabridged)", "(Boxed Set)"
  let s = title.replace(/\s*\([^)]+\)\s*$/, '').trim()
  // For colon-separated parts: keep main title + any segments containing a digit (volume numbers)
  const parts = s.split(':').map(p => p.trim())
  if (parts.length > 1) {
    const kept = [parts[0], ...parts.slice(1).filter(p => /\d/.test(p))]
    s = kept.join(': ')
  }
  return s
}

/**
 * Title for a bookmark the user didn't name: "Chapter 3 - 12:34 - 2026-01-31 20:15:00" (time in
 * the chapter, local time). Without a chapter it starts with the position in the book.
 */
export function defaultBookmarkTitle(chapter, position, date = new Date()) {
  const p = (n) => String(n).padStart(2, '0')
  const stamp = `${date.getFullYear()}-${p(date.getMonth() + 1)}-${p(date.getDate())} `
    + `${p(date.getHours())}:${p(date.getMinutes())}:${p(date.getSeconds())}`
  return chapter
    ? `${chapter.title} - ${fmt(position - chapter.start)} - ${stamp}`
    : `${fmt(position)} - ${stamp}`
}
