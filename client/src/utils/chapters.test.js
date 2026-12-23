import { describe, it, expect } from 'vitest'
import { currentChapterIndex } from './chapters.js'

describe('currentChapterIndex', () => {
  const chapters = [{ start: 5 }, { start: 600 }, { start: 1200 }]
  it('finds the chapter a position is in', () => {
    expect([0, 5, 599.9, 600, 9999].map((t) => currentChapterIndex(chapters, t))).toEqual([-1, 0, 0, 1, 2])
    expect(currentChapterIndex([], 10)).toBe(-1)
  })
})
