import { describe, it, expect } from 'vitest'
import { averageRate, toAudioTime, toFileTime } from './timeline.js'

describe('timeline', () => {
  const timeline = [[0, 0], [100, 99], [200, 199], [301, 299]]

  it('translates along the lines between the points, both ways', () => {
    for (const [file, audio] of [[0, 0], [50, 49.5], [100, 99], [150, 149], [301, 299], [402, 399]]) {
      expect(toAudioTime(timeline, file)).toBeCloseTo(audio)
      expect(toFileTime(timeline, audio)).toBeCloseTo(file)
    }
  })

  it('knows the speed that keeps file time in step', () => {
    expect(averageRate(timeline)).toBeCloseTo(299 / 301)
    expect(averageRate([[0, 0], [100, 50]])).toBe(0.98) // nonsense: stay inaudible
    expect(averageRate([])).toBe(1)
  })

  it('changes nothing without a timeline', () => {
    expect(toAudioTime([], 12)).toBe(12)
    expect(toFileTime(undefined, 12)).toBe(12)
  })
})
