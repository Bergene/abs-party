import { it, expect } from 'vitest'
import { parseRoomCode, randomRoomCode } from './roomCode.js'

it('accepts the codes the server accepts', () => {
  expect(parseRoomCode(' Friday-Books ')).toBe('friday-books')
  for (const bad of ['', 'ab', 'a b c', '../x', 'x'.repeat(33)]) expect(parseRoomCode(bad)).toBeNull()
  expect(parseRoomCode(randomRoomCode())).not.toBeNull()
})
