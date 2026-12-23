// Remembers the host's last room settings so new rooms start with the same choices.

const STORAGE_KEY = 'absPartyRoomSettings'

export const DEFAULT_ROOM_SETTINGS = Object.freeze({
  host_only_controls: false,
  pause_on_join_leave: true,
  chapter_progress: true, // progress bar covers the chapter instead of the book
  skip_back: 10, // seconds
  skip_forward: 10,
})

export function loadRoomSettings() {
  try {
    const saved = JSON.parse(localStorage.getItem(STORAGE_KEY))
    return normalizeRoomSettings(saved)
  } catch {
    return { ...DEFAULT_ROOM_SETTINGS }
  }
}

export function saveRoomSettings(settings) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(normalizeRoomSettings(settings)))
  } catch {
    // Storage unavailable (private mode etc.) — settings just won't be remembered
  }
}

export function normalizeRoomSettings(settings) {
  const out = { ...DEFAULT_ROOM_SETTINGS }
  for (const key of Object.keys(DEFAULT_ROOM_SETTINGS)) {
    const value = settings?.[key]
    if (typeof value !== typeof out[key]) continue
    // Same limits as the server
    out[key] = typeof value === 'number' ? Math.min(600, Math.max(1, Math.round(value) || 1)) : value
  }
  return out
}
