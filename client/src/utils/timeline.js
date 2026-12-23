// In some files the time stamps don't match the audio. For those the party server sends
// points [time in the book's file, time in the audio we play], with straight lines in between
// (see server/src/mp4.rs). An empty timeline means both are the same.

export const toAudioTime = (timeline, fileTime) => translate(timeline, fileTime, 0, 1)
export const toFileTime = (timeline, audioTime) => translate(timeline, audioTime, 1, 0)

/** Speed to play the audio at so that file time passes in real time, on average */
export function averageRate(timeline) {
  if (!(timeline?.length > 1)) return 1
  const [a, b] = [timeline[0], timeline[timeline.length - 1]]
  return Math.min(1.02, Math.max(0.98, (b[1] - a[1]) / (b[0] - a[0])))
}

function translate(timeline, value, from, to) {
  if (!(timeline?.length > 1)) return value
  // Last line that starts at or before `value`; the first and last ones go on forever
  let low = 0
  let high = timeline.length - 2
  while (low < high) {
    const mid = Math.ceil((low + high) / 2)
    if (timeline[mid][from] <= value) low = mid
    else high = mid - 1
  }
  const a = timeline[low]
  const b = timeline[low + 1]
  return a[to] + (value - a[from]) * (b[to] - a[to]) / (b[from] - a[from])
}
