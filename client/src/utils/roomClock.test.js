import { describe, it, expect } from 'vitest'
import { createRoomClock } from './roomClock.js'

function fakeNow() {
  let t = 0
  const now = () => t
  now.advance = (ms) => { t += ms }
  return now
}

describe('createRoomClock', () => {
  it('stays put while paused', () => {
    const now = fakeNow()
    const clock = createRoomClock(now)
    clock.set({ position: 50, playing: false })
    now.advance(5000)
    expect(clock.current()).toBe(50)
  })

  it('advances while playing, scaled by speed', () => {
    const now = fakeNow()
    const clock = createRoomClock(now)
    clock.set({ position: 50, playing: true, speed: 1.5 })
    now.advance(2000)
    expect(clock.current()).toBe(53)
  })

  it('seek while playing keeps the clock running from the new position', () => {
    const now = fakeNow()
    const clock = createRoomClock(now)
    clock.set({ position: 0, playing: true })
    now.advance(10_000)
    clock.set({ position: 100 })
    now.advance(1000)
    expect(clock.current()).toBe(101)
    expect(clock.isPlaying()).toBe(true)
  })

  it('pausing freezes at the extrapolated position when none is given', () => {
    const now = fakeNow()
    const clock = createRoomClock(now)
    clock.set({ position: 10, playing: true })
    now.advance(3000)
    clock.set({ playing: false })
    now.advance(3000)
    expect(clock.current()).toBe(13)
  })

  it('follows the server clock, trusting the quickest answer most', () => {
    const now = fakeNow()
    const clock = createRoomClock(now)
    clock.set({ position: 100, playing: true })
    now.advance(10_000)
    // Our clock ran 0.5s behind the server's
    clock.observe({ position: 110.48, playing: true, rtt: 40, sentAt: 9960 })
    expect(clock.current()).toBeCloseTo(110.5)
    now.advance(2000)
    // Slow answer whose delay was all on one side: off by 0.4s, so not used
    clock.observe({ position: 112.5, playing: true, rtt: 800, sentAt: 11_200 })
    expect(clock.current()).toBeCloseTo(112.5)
  })

  it('ignores answers from before a seek, and while paused', () => {
    const now = fakeNow()
    const clock = createRoomClock(now)
    clock.set({ position: 0, playing: true })
    now.advance(5000)
    clock.set({ position: 300 })
    now.advance(20)
    clock.observe({ position: 5, playing: true, rtt: 40, sentAt: 4980 })
    expect(clock.current()).toBeCloseTo(300.02)
    clock.set({ playing: false, position: 310 })
    now.advance(100)
    clock.observe({ position: 400, playing: true, rtt: 10, sentAt: 5110 })
    expect(clock.current()).toBe(310)
  })
})
