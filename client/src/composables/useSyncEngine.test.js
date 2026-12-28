import { describe, it, expect, vi } from 'vitest'
import { ref } from 'vue'
import { useSyncEngine } from './useSyncEngine.js'

function makePlayer(initialTime = 0) {
  return {
    position: vi.fn(() => initialTime),
    hasData: vi.fn(() => true),
    setNudge: vi.fn(),
    isPlaying: ref(false),
    play: vi.fn(),
    pause: vi.fn(),
    seekTo: vi.fn(),
    setSpeed: vi.fn(),
  }
}

describe('useSyncEngine', () => {
  it('applies play with latency compensation', () => {
    const player = makePlayer()
    const rtt = ref(400) // 400ms → 0.2s offset
    const { handleMessage } = useSyncEngine(player, rtt)

    handleMessage({ type: 'play', position: 100 })

    expect(player.seekTo).toHaveBeenCalledWith(100.2)
    expect(player.play).toHaveBeenCalled()
  })

  it('applies play with zero latency when rtt is 0', () => {
    const player = makePlayer()
    const { handleMessage } = useSyncEngine(player, ref(0))

    handleMessage({ type: 'play', position: 50 })

    expect(player.seekTo).toHaveBeenCalledWith(50)
    expect(player.play).toHaveBeenCalled()
  })

  it('applies pause at given position', () => {
    const player = makePlayer()
    const { handleMessage } = useSyncEngine(player, ref(0))

    handleMessage({ type: 'pause', position: 77.5 })

    expect(player.seekTo).toHaveBeenCalledWith(77.5)
    expect(player.pause).toHaveBeenCalled()
  })

  it('applies seek directly', () => {
    const player = makePlayer()
    const { handleMessage } = useSyncEngine(player, ref(0))

    handleMessage({ type: 'seek', position: 200 })

    expect(player.seekTo).toHaveBeenCalledWith(200)
    expect(player.play).not.toHaveBeenCalled()
  })

  it('applies speed change', () => {
    const player = makePlayer()
    const { handleMessage } = useSyncEngine(player, ref(0))

    handleMessage({ type: 'speed', rate: 1.5 })

    expect(player.setSpeed).toHaveBeenCalledWith(1.5)
  })

  it('starts from the buffer when already at the right spot', () => {
    const player = makePlayer(100)
    const { handleMessage } = useSyncEngine(player, ref(40))

    handleMessage({ type: 'play', position: 100 })

    expect(player.seekTo).not.toHaveBeenCalled()
    expect(player.play).toHaveBeenCalled()
  })

  it('unknown message type does nothing', () => {
    const player = makePlayer()
    const { handleMessage } = useSyncEngine(player, ref(0))

    // Should not throw
    handleMessage({ type: 'room_state', position: 0 })

    expect(player.play).not.toHaveBeenCalled()
    expect(player.seekTo).not.toHaveBeenCalled()
  })
})

describe('follow', () => {
  function setup() {
    let time = 0
    const player = makePlayer(100)
    const onDesync = vi.fn()
    const { follow } = useSyncEngine(player, ref(0), onDesync, () => time)
    return { player, onDesync, follow, at: (seconds) => { time = seconds * 1000 } }
  }

  it('leaves a barely noticeable gap alone', () => {
    const { player, follow } = setup()
    follow(100.025)
    follow(99.975)
    expect(player.setNudge).not.toHaveBeenCalled()
    expect(player.seekTo).not.toHaveBeenCalled()
  })

  it('closes a small gap by speed, until nearly exact', () => {
    const { player, follow, onDesync } = setup()
    for (const target of [100.9, 100.1, 100.02, 100.005]) follow(target)
    expect(player.setNudge.mock.calls.flat()).toEqual([0.03, 0.03, 0.01, 0])
    follow(99.9) // ahead of the room
    expect(player.setNudge).toHaveBeenLastCalledWith(-0.01)
    expect(player.seekTo).not.toHaveBeenCalled()
    expect(onDesync).not.toHaveBeenCalled()
  })

  it('seeks when far off, in either direction', () => {
    for (const target of [107, 93]) {
      const { player, follow, onDesync } = setup()
      follow(target)
      expect(player.seekTo).toHaveBeenCalledWith(target)
      expect(onDesync).toHaveBeenCalledTimes(1)
    }
  })

  it('re-aligns at the start of a chapter, even if nothing seems wrong', () => {
    const { player, onDesync, follow, at } = setup()
    follow(100, 'a')
    at(60)
    follow(100, 'b')
    expect(player.seekTo).not.toHaveBeenCalled() // too soon
    at(130)
    follow(100, 'b')
    expect(player.seekTo).not.toHaveBeenCalled() // in the middle of a chapter
    follow(100.01, 'c')
    expect(player.seekTo.mock.calls).toEqual([[100.01]])
    expect(onDesync).not.toHaveBeenCalled()
    at(140)
    follow(100, 'd')
    expect(player.seekTo).toHaveBeenCalledTimes(1)
  })

  it('does not interrupt audio that is still loading', () => {
    const { player, follow } = setup()
    player.hasData.mockReturnValue(false)
    follow(200)
    expect(player.seekTo).not.toHaveBeenCalled()
    expect(player.setNudge).not.toHaveBeenCalled()
  })

  it('seeks less and less often when it does not help', () => {
    const { player, follow, at } = setup()
    const seeks = []
    for (let t = 0; t < 200; t += 0.5) {
      at(t)
      const before = player.seekTo.mock.calls.length
      follow(110)
      if (player.seekTo.mock.calls.length > before) seeks.push(t)
    }
    expect(seeks).toEqual([0, 8, 24, 56, 116, 176])
  })
})
