import { ref } from 'vue'

// Applies the room's commands to the player and keeps it in step with the room clock.
// Small gaps are closed by playing slightly faster or slower, which is barely audible;
// only a big gap is worth the interruption of a seek.

const NUDGE_START = 0.03 // seconds off before we act...
const NUDGE_STOP = 0.01 // ...and how close is close enough
const NUDGE_SMALL = 0.01
const NUDGE_BIG = 0.03
const NUDGE_BIG_ABOVE = 0.2
const SEEK_ABOVE = 1
// A seek that didn't help (slow connection) must not be repeated right away: every seek
// throws away loaded audio, so the listener would only hear snippets
const SEEK_WAIT_MIN_MS = 8_000
const SEEK_WAIT_MAX_MS = 60_000
// Not more often than this, as it can be heard as a very short pause
const REALIGN_WAIT_MS = 120_000
// A player takes a moment to get going after a seek, which makes it late: 0.05-0.6 s, depending
// on browser, book and computer. This is our guess until we've measured it...
const FIRST_LAG = 0.1
// ...which only works once it's really playing again
const LANDING_MS = 400
const MAX_LAG = 1
// Still this far off: try once more with what we just measured, as speed takes long to close it
const RETRY_ABOVE = 0.12
// Close enough to start from what's already buffered
const START_TOLERANCE = 0.3

export function useSyncEngine(player, rtt, onDesync, now = () => performance.now()) {
  /** Seconds this player is behind the room (< 0: ahead), null while unknown */
  const behind = ref(null)
  let nudge = 0
  let lastSeekAt = -Infinity
  let seekWait = SEEK_WAIT_MIN_MS
  let lastSpot
  let alignedAt = now()
  // How late we are after re-aligning, and since when we've been waiting to measure it
  let lag = FIRST_LAG
  let landingSince = null
  let retried = false

  function setNudge(value) {
    nudge = value
    player.setNudge(value)
  }

  function seekTo(position) {
    alignedAt = now()
    landingSince = null
    player.seekTo(position)
  }

  /** Aims ahead, to be in the right place by the time the pause we do this in is over */
  function realign(target) {
    setNudge(0)
    seekTo(target + lag)
    landingSince = now()
  }

  function learnLag(gap) {
    landingSince = null
    lag = Math.min(MAX_LAG, Math.max(0, lag + gap))
  }

  function handleMessage(msg) {
    switch (msg.type) {
      case 'play': {
        lastSpot = undefined
        // Compensate for network latency: advance position by half RTT
        const latencyOffset = (rtt.value || 0) / 2000
        const targetPosition = msg.position + latencyOffset
        setNudge(0)
        if (Math.abs(targetPosition - player.position()) > START_TOLERANCE) seekTo(targetPosition)
        player.play()
        break
      }
      case 'pause':
        setNudge(0)
        seekTo(msg.position)
        player.pause()
        break
      case 'seek':
        lastSpot = undefined
        seekTo(msg.position)
        break
      case 'speed':
        player.setSpeed(msg.rate)
        break
    }
  }

  /**
   * Call regularly during playback with the position the room is at right now.
   *
   * We can only compare what the browser says it's playing. If that isn't what comes out of the
   * speakers (a file that browsers read differently, dropped audio), the difference is invisible
   * here and grows. A seek makes them agree again, so we do one whenever `spot` changes: at the
   * start of a chapter, or in a quiet moment (see utils/alignPlan.js).
   */
  function follow(target, spot) {
    if (landingSince !== null && now() - landingSince < LANDING_MS) return
    // Still loading: seeking again would only start that over
    if (!player.hasData()) {
      landingSince = null // says nothing about the next time
      return
    }
    const gap = target - player.position()
    if (landingSince !== null) {
      learnLag(gap)
      if (Math.abs(gap) > RETRY_ABOVE && !retried) {
        retried = true
        realign(target)
        return
      }
    }
    const off = Math.abs(gap)
    behind.value = gap

    const reached = lastSpot !== undefined && spot !== lastSpot
    lastSpot = spot
    if (reached && now() - alignedAt >= REALIGN_WAIT_MS) {
      retried = false
      realign(target)
      return
    }

    if (off > SEEK_ABOVE) {
      const sinceSeek = now() - lastSeekAt
      if (sinceSeek >= seekWait) {
        seekWait = sinceSeek < seekWait * 2 ? Math.min(seekWait * 2, SEEK_WAIT_MAX_MS) : SEEK_WAIT_MIN_MS
        lastSeekAt = now()
        setNudge(0)
        seekTo(target)
        onDesync?.()
        return
      }
    }

    const keepGoing = nudge !== 0 && Math.sign(nudge) === Math.sign(gap) && off > NUDGE_STOP
    if (keepGoing || off > NUDGE_START) {
      // Once at the big step, stay there until nearly done: the fewer changes, the better
      const big = off > NUDGE_BIG_ABOVE || (keepGoing && Math.abs(nudge) === NUDGE_BIG && off > NUDGE_START)
      setNudge(Math.sign(gap) * (big ? NUDGE_BIG : NUDGE_SMALL))
    } else if (nudge !== 0) {
      setNudge(0)
    }
  }

  return { handleMessage, follow, behind }
}
