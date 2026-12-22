import { describe, it, expect, vi, afterEach } from 'vitest'
import { randomId } from './id.js'

afterEach(() => vi.unstubAllGlobals())

describe('randomId', () => {
  it('works on plain http, where crypto.randomUUID is missing', () => {
    const { crypto } = globalThis
    vi.stubGlobal('crypto', { getRandomValues: (a) => crypto.getRandomValues(a) })
    expect(randomId()).toMatch(/^[0-9a-f]{32}$/)
    expect(randomId()).not.toBe(randomId())
  })
})
