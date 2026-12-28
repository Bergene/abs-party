import { describe, it, expect, vi } from 'vitest'
import { createAlignPlan } from './alignPlan.js'

const settled = () => new Promise((resolve) => setTimeout(resolve))

describe('createAlignPlan', () => {
  const chapters = [{ start: 0 }, { start: 100 }, { start: 1000 }]

  it('uses chapter starts, and quiet moments in long chapters', async () => {
    const findQuiet = vi.fn(async (from) => from + 10)
    const look = createAlignPlan(findQuiet)
    expect(look(50, chapters, 1200)).toEqual({ spot: '0/0', next: 100 })
    expect(findQuiet).not.toHaveBeenCalled()

    // 900 s: three parts, planned at 400 and 700
    look(101, chapters, 1200)
    expect(findQuiet.mock.calls).toEqual([[355, 445]])
    await settled()
    expect(look(364, chapters, 1200)).toEqual({ spot: '1/0', next: 365 })
    expect(look(366, chapters, 1200).spot).toBe('1/1')
    await settled()
    expect(look(664, chapters, 1200)).toEqual({ spot: '1/1', next: 665 })
    expect(look(665, chapters, 1200)).toEqual({ spot: '1/2', next: 1000 })
    expect(look(1001, chapters, 1200)).toEqual({ spot: '2/0', next: 1200 })
    expect(findQuiet).toHaveBeenCalledTimes(2)
  })

  it('goes by the clock if there is no telling where it is quiet', async () => {
    for (const findQuiet of [async () => null, () => Promise.reject(new Error('offline'))]) {
      const look = createAlignPlan(findQuiet)
      look(0, [], 900)
      await settled()
      expect([299, 300, 599, 600, 899].map((t) => look(t, [], 900).spot)).toEqual(['-1/0', '-1/1', '-1/1', '-1/2', '-1/2'])
    }
  })

  it('has nothing to plan without a duration', () => {
    expect(createAlignPlan(async () => null)(5, [], 0)).toEqual({ spot: '-1/0', next: null })
  })
})
