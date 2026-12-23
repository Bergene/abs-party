import { randomId } from './id.js'

const KEY = 'absPartyRoomCode'

/** The code as the server stores it, or null if it isn't a valid one (see room_code in hub.rs) */
export function parseRoomCode(input) {
  const code = input.trim().toLowerCase()
  return /^[a-z0-9-]{3,32}$/.test(code) ? code : null
}

export const randomRoomCode = () => randomId().slice(0, 8)

/** The code the user chose for their last room; '' if it was a random one */
export function loadRoomCode() {
  try { return localStorage.getItem(KEY) ?? '' } catch { return '' }
}

export function saveRoomCode(code) {
  try { localStorage.setItem(KEY, code) } catch {}
}
