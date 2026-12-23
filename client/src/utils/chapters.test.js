import { describe, it, expect } from 'vitest'
import { alignSpot, chapterSpan, currentChapterIndex } from './chapters.js'

describe('currentChapterIndex', () => {
  const chapters = [{ start: 5 }, { start: 600 }, { start: 1200 }]
  it('finds the chapter a position is in', () => {
    expect([0, 5, 599.9, 600, 9999].map((t) => currentChapterIndex(chapters, t))).toEqual([-1, 0, 0, 1, 2])
    expect(currentChapterIndex([], 10)).toBe(-1)
  })
})

it('knows where a chapter starts and ends', () => {
  const chapters = [{ start: 0, end: 60 }, { start: 60, end: 100 }, { start: 100 }]
  expect(chapterSpan(chapters, 0, 150)).toEqual({ start: 0, end: 60 })
  expect(chapterSpan(chapters, 2, 150)).toEqual({ start: 100, end: 150 })
  expect(chapterSpan(chapters, -1, 150)).toBeNull()
  expect(chapterSpan([], 0, 150)).toBeNull()
})

describe('alignSpot', () => {
  it('changes at chapters and every 15 minutes in long ones', () => {
    const chapters = [{ start: 0 }, { start: 100 }]
    expect([0, 99, 100, 999, 1000, 1901].map((t) => alignSpot(chapters, t)))
      .toEqual(['0/0', '0/0', '1/0', '1/0', '1/1', '1/2'])
    expect([10, 899, 900].map((t) => alignSpot([], t))).toEqual(['-1/0', '-1/0', '-1/1'])
  })
})
