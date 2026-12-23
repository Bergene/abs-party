// Local model of the room's playback clock, so each client can tell where the room
// *should* be right now (used for late starts and drift correction).

const MAX_SAMPLES = 10

export function createRoomClock(now = () => performance.now()) {
  let position = 0
  let playing = false
  let speed = 1
  let at = now()
  let changedAt = at
  let samples = []

  function set(update) {
    position = update.position ?? current()
    if (update.playing !== undefined) playing = update.playing
    if (update.speed !== undefined) speed = update.speed
    at = changedAt = now()
    samples = []
  }

  /**
   * Re-align with the server's clock: `position` is where it saw the room when it answered
   * a ping. Without this, every computer follows its own clock and they slowly drift apart.
   */
  function observe(pong) {
    // Asked before the last play/seek: the answer may describe the room as it was before that
    if (!playing || !pong.playing || pong.sentAt < changedAt) return
    const t = now()
    // Where the room was at local time 0; the same for every answer, apart from network jitter
    const origin = pong.position + (pong.rtt / 2000 - t / 1000) * speed
    samples = [...samples, { origin, rtt: pong.rtt }].slice(-MAX_SAMPLES)
    // The quickest round trip leaves the least room for error
    const best = samples.reduce((a, b) => (b.rtt <= a.rtt ? b : a))
    position = best.origin + t / 1000 * speed
    at = t
  }

  function current() {
    if (!playing) return position
    return position + (now() - at) / 1000 * speed
  }

  return { set, observe, current, isPlaying: () => playing }
}
