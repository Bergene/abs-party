// Device-level preferences for the room page (not room settings: these never leave the browser).

const KEEP_AWAKE_KEY = 'absPartyKeepAwake'
const MOBILE_HINT_KEY = 'absPartyMobileHintDismissed'

// What the settings dialog offers under "This device", besides keeping the screen on
const PREFS_KEY = 'absPartyDevicePrefs'
const DEFAULT_PREFS = {
  chapterProgress: false, // progress bar covers the chapter instead of the book
  showLog: true,
  audioTiming: 0, // ms to play ahead of the room, to make up for slow speakers
}

export function loadDevicePrefs(isMobile) {
  const prefs = { ...DEFAULT_PREFS, showChapters: !isMobile }
  let saved = null
  try { saved = JSON.parse(read(PREFS_KEY)) } catch {}
  for (const key of Object.keys(prefs)) {
    if (typeof saved?.[key] === typeof prefs[key]) prefs[key] = saved[key]
  }
  return prefs
}

export function saveDevicePrefs(prefs) {
  write(PREFS_KEY, JSON.stringify(prefs))
}

// Touch-only device: phones and tablets, whose OS suspends pages that aren't on screen
export function isMobileDevice() {
  return typeof matchMedia === 'function' && matchMedia('(pointer: coarse) and (hover: none)').matches
}

// The user's own choice wins; until they make one, keep the screen on only on mobile
export function loadKeepAwake(isMobile) {
  const saved = read(KEEP_AWAKE_KEY)
  return saved === null ? isMobile : saved === 'true'
}

export function saveKeepAwake(on) {
  write(KEEP_AWAKE_KEY, String(Boolean(on)))
}

export function mobileHintDismissed() {
  return read(MOBILE_HINT_KEY) === 'true'
}

export function dismissMobileHint() {
  write(MOBILE_HINT_KEY, 'true')
}

function read(key) {
  try { return localStorage.getItem(key) } catch { return null }
}

function write(key, value) {
  try { localStorage.setItem(key, value) } catch {
    // Storage unavailable (private mode etc.) — the choice just won't be remembered
  }
}
