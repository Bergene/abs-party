// REST API calls go through our own backend proxy at /api/abs-proxy to avoid CORS issues.
// Audio files are the exception: the browser streams them straight from ABS (see trackUrl).
import { authFetch } from './session.js'
import { randomId } from '../utils/id.js'

const PROXY = '/api/abs-proxy'

function post(path, body) {
  return authFetch(`${PROXY}${path}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
}

export async function login(username, password) {
  const resp = await fetch('/api/abs/login', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ username, password }),
  })
  if (resp.status === 401) throw new Error('Login failed. Check your credentials.')
  if (resp.status === 429) throw new Error('Too many login attempts. Try again later.')
  if (!resp.ok) throw new Error('Login failed: the party server got no usable answer from Audiobookshelf (2.26 or newer is required).')
  return resp.json()
}

export async function getMe() {
  const resp = await authFetch(`${PROXY}/api/me`)
  if (!resp.ok) throw new Error('Failed to fetch user')
  return resp.json()
}

export async function getLibraries() {
  const resp = await authFetch(`${PROXY}/api/libraries`)
  if (!resp.ok) throw new Error('Failed to fetch libraries')
  return resp.json()
}

export async function getLibraryItems(libraryId, page = 0, sort = 'progress', desc = true) {
  const params = new URLSearchParams({ limit: 40, page, mediaType: 'book' })
  if (sort) { params.set('sort', sort); params.set('desc', desc ? 1 : 0) }
  const resp = await authFetch(`${PROXY}/api/libraries/${libraryId}/items?${params}`)
  if (!resp.ok) throw new Error('Failed to fetch items')
  return resp.json()
}

export async function searchLibraryItems(libraryId, query) {
  const params = new URLSearchParams({ q: query, limit: 40 })
  const resp = await authFetch(`${PROXY}/api/libraries/${libraryId}/search?${params}`)
  if (!resp.ok) throw new Error('Search failed')
  const data = await resp.json()
  return (data.book || []).map(b => b.libraryItem)
}

export async function getItem(itemId) {
  const resp = await authFetch(`${PROXY}/api/items/${itemId}?expanded=1`)
  if (!resp.ok) throw new Error('Failed to fetch item')
  return resp.json()
}

export async function getProgress(libraryItemId) {
  const resp = await authFetch(`${PROXY}/api/me/progress/${libraryItemId}`)
  if (resp.status === 404) return null
  if (!resp.ok) throw new Error('Failed to fetch progress')
  return resp.json()
}

/** Books the user is in the middle of, last played first, with `progress` from 0 to 1 */
export async function getBooksInProgress() {
  const [resp, me] = await Promise.all([authFetch(`${PROXY}/api/me/items-in-progress?limit=25`), getMe()])
  if (!resp.ok) throw new Error('Failed to fetch books in progress')
  const progress = new Map((me.mediaProgress || []).map((p) => [p.libraryItemId, p]))
  const { libraryItems = [] } = await resp.json()
  return libraryItems
    // ABS lists books here that the user has removed from "Continue Listening"
    .filter((item) => item.mediaType === 'book' && !progress.get(item.id)?.hideFromContinueListening)
    .map((item) => ({
      id: item.id,
      title: item.media?.metadata?.title || 'Unknown',
      hasCover: Boolean(item.media?.coverPath),
      progress: Math.min(1, progress.get(item.id)?.progress || 0),
      progressId: progress.get(item.id)?.id,
    }))
}

/** Takes a book off "Continue Listening", in ABS too. The progress is kept; playing it brings it back. */
export async function hideFromContinueListening(progressId) {
  const resp = await authFetch(`${PROXY}/api/me/progress/${progressId}/remove-from-continue-listening`)
  if (!resp.ok) throw new Error('Failed to remove the book from Continue Listening')
}

export async function getBookmarks(libraryItemId) {
  const me = await getMe()
  return (me.bookmarks || []).filter(b => b.libraryItemId === libraryItemId)
}

export async function createBookmark(libraryItemId, time, title) {
  const resp = await post(`/api/me/item/${libraryItemId}/bookmark`, { time, title })
  if (!resp.ok) throw new Error('Failed to create bookmark')
  return resp.json()
}

export async function startPlaybackSession(libraryItemId) {
  const resp = await post(`/api/items/${libraryItemId}/play`, {
    mediaPlayer: 'html5',
    supportedMimeTypes: playableMimeTypes(),
    deviceInfo: { deviceId: getDeviceId(), deviceName: 'ABS Party Web' },
    forceDirectPlay: false,
  })
  if (!resp.ok) throw new Error('Failed to start playback session')
  return resp.json()
}

/** ABS transcodes whatever isn't listed here */
function playableMimeTypes() {
  const audio = document.createElement('audio')
  return ['audio/mpeg', 'audio/mp4', 'audio/aac', 'audio/ogg', 'audio/webm', 'audio/flac']
    .filter((type) => audio.canPlayType(type))
}

/**
 * Transcoded (HLS) books go through our proxy: hls.js loads them with XHR, which the browser
 * blocks cross-origin because ABS sends no CORS headers by default.
 */
export function hlsUrl(track) {
  return `${PROXY}${track.contentUrl}`
}

/**
 * Direct-play URL of one track. ABS serves it without a token for as long as the playback
 * session is open; a `?token=` URL would stop working mid-book once the token expires.
 */
export function trackUrl(absBase, sessionId, track) {
  return `${absBase}/public/session/${sessionId}/track/${track.index ?? 1}`
}

/** Same track with an exact time index, served by the party server */
export function exactTrackUrl(sessionId, track) {
  return `/api/audio/${sessionId}/${track.index ?? 1}/track.m4a`
}

/**
 * Have the party server check whether browsers would disagree about the track's audio, and have
 * it indexed if so. Returns `{ timeline }` (see utils/timeline.js) for the track at exactTrackUrl,
 * or null if the ordinary URL is fine. Throws if there's no telling: listeners may drift apart.
 */
export async function prepareExactTrack(sessionId, track, retryDelayMs = 2000) {
  const url = `/api/audio/${sessionId}/${track.index ?? 1}/prepare`
  let failures = 0
  // A big MP3 can take a while: the server answers `pending` every 20 seconds
  for (let attempt = 0; attempt < 12; attempt++) {
    const result = await fetch(url).then((r) => (r.ok ? r.json() : { failed: true })).catch(() => ({ failed: true }))
    if (result.exact) return { timeline: result.timeline }
    if (result.pending) continue
    if (result.checked === false) break
    if (!result.failed) return null
    if (++failures === 3) break
    await new Promise((resolve) => setTimeout(resolve, retryDelayMs))
  }
  throw new Error("The party server couldn't check the audio file")
}

/** The quietest moment between two times in the track, or null if the party server can't tell */
export async function findQuietMoment(sessionId, track, from, to) {
  const span = new URLSearchParams({ from: from.toFixed(3), to: to.toFixed(3) })
  const r = await fetch(`/api/audio/${sessionId}/${track.index ?? 1}/quiet?${span}`)
  return r.ok ? (await r.json()).at : null
}

export async function syncProgress(sessionId, currentTime, timeListened) {
  await post(`/api/session/${sessionId}/sync`, { currentTime, timeListened })
}

export async function closeSession(sessionId, currentTime, timeListened) {
  await post(`/api/session/${sessionId}/close`, { currentTime, timeListened })
}

function getDeviceId() {
  let id = localStorage.getItem('absPartyDeviceId')
  if (!id) {
    id = randomId()
    localStorage.setItem('absPartyDeviceId', id)
  }
  return id
}
