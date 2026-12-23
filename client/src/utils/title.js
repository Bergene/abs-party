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

/** Title for a bookmark the user didn't name: "Chapter 3 - 2026-01-31 20:15:00", local time */
export function defaultBookmarkTitle(chapterTitle, date = new Date()) {
  const p = (n) => String(n).padStart(2, '0')
  const stamp = `${date.getFullYear()}-${p(date.getMonth() + 1)}-${p(date.getDate())} `
    + `${p(date.getHours())}:${p(date.getMinutes())}:${p(date.getSeconds())}`
  return chapterTitle ? `${chapterTitle} - ${stamp}` : stamp
}
