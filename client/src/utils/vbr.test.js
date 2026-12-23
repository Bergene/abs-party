import { describe, it, expect } from 'vitest'
import { isVbrMp3 } from './vbr.js'

describe('isVbrMp3', () => {
  it('recognises variable bitrates by their odd average', () => {
    expect(isVbrMp3({ codec: 'mp3', bitRate: 72023 })).toBe(true)
    expect(isVbrMp3({ codec: 'mp3', bitRate: 128000 })).toBe(false)
  })

  it('leaves other formats and unknown bitrates alone', () => {
    expect(isVbrMp3({ codec: 'aac', bitRate: 95995 })).toBe(false)
    expect(isVbrMp3({ codec: 'mp3', bitRate: null })).toBe(false)
    expect(isVbrMp3({})).toBe(false)
  })
})
