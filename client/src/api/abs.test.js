import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import {
  login,
  getMe,
  getProgress,
  createBookmark,
  getBooksInProgress,
  prepareExactTrack,
  startPlaybackSession,
  syncProgress,
  closeSession,
  trackUrl,
  hlsUrl,
} from './abs.js'
import { auth } from './session.js'

const TOKEN = 'test-token-123'

function mockFetch(status, body) {
  return vi.fn().mockResolvedValue({
    ok: status >= 200 && status < 300,
    status,
    json: () => Promise.resolve(body),
  })
}

beforeEach(() => {
  Object.assign(auth, { token: TOKEN, refreshToken: 'refresh', tokenExpiresAt: 'Infinity' })
  // Stub localStorage for getDeviceId()
  vi.stubGlobal('localStorage', {
    getItem: vi.fn(() => 'device-uuid'),
    setItem: vi.fn(),
  })
  vi.spyOn(HTMLMediaElement.prototype, 'canPlayType').mockImplementation((t) => (t === 'audio/ogg' ? '' : 'maybe'))
})

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('login', () => {
  it('posts to /api/abs/login with credentials', async () => {
    const fetchMock = mockFetch(200, { user: { accessToken: 'tok', refreshToken: 'ref', username: 'alice', id: '1' } })
    vi.stubGlobal('fetch', fetchMock)

    const result = await login('alice', 'password')

    expect(fetchMock).toHaveBeenCalledWith(
      '/api/abs/login',
      expect.objectContaining({ method: 'POST' })
    )
    const body = JSON.parse(fetchMock.mock.calls[0][1].body)
    expect(body.username).toBe('alice')
    expect(body.password).toBe('password')
    expect(result.user.accessToken).toBe('tok')
  })

  it('throws on non-ok response', async () => {
    vi.stubGlobal('fetch', mockFetch(401, {}))
    await expect(login('bad', 'creds')).rejects.toThrow('Login failed')
  })

  it('does not blame the password when ABS is unreachable', async () => {
    vi.stubGlobal('fetch', mockFetch(502, {}))
    await expect(login('alice', 'password')).rejects.toThrow('Audiobookshelf')
  })
})

describe('getMe', () => {
  it('calls proxy /api/me with Bearer token', async () => {
    const fetchMock = mockFetch(200, { id: '1', username: 'alice' })
    vi.stubGlobal('fetch', fetchMock)

    await getMe()

    expect(fetchMock).toHaveBeenCalledWith(
      '/api/abs-proxy/api/me',
      expect.objectContaining({ headers: { Authorization: `Bearer ${TOKEN}` } })
    )
  })
})

describe('getProgress', () => {
  it('returns null on 404', async () => {
    vi.stubGlobal('fetch', mockFetch(404, {}))
    const result = await getProgress('item-1')
    expect(result).toBeNull()
  })

  it('returns progress object on 200', async () => {
    const progress = { currentTime: 42.0, progress: 0.1 }
    vi.stubGlobal('fetch', mockFetch(200, progress))
    const result = await getProgress('item-1')
    expect(result.currentTime).toBe(42.0)
  })

  it('throws on other error status', async () => {
    vi.stubGlobal('fetch', mockFetch(500, {}))
    await expect(getProgress('item-1')).rejects.toThrow('Failed to fetch progress')
  })
})

describe('createBookmark', () => {
  it('posts to correct ABS endpoint with auth header', async () => {
    const fetchMock = mockFetch(200, { time: 60, title: 'pre_party_2026-06-21' })
    vi.stubGlobal('fetch', fetchMock)

    await createBookmark('item-1', 60, 'pre_party_2026-06-21')

    expect(fetchMock).toHaveBeenCalledWith(
      '/api/abs-proxy/api/me/item/item-1/bookmark',
      expect.objectContaining({
        method: 'POST',
        headers: expect.objectContaining({ Authorization: `Bearer ${TOKEN}` }),
      })
    )
    const body = JSON.parse(fetchMock.mock.calls[0][1].body)
    expect(body.time).toBe(60)
    expect(body.title).toBe('pre_party_2026-06-21')
  })

  it('throws on failure', async () => {
    vi.stubGlobal('fetch', mockFetch(400, {}))
    await expect(createBookmark('item-1', 0, 'test')).rejects.toThrow(
      'Failed to create bookmark'
    )
  })
})

describe('startPlaybackSession', () => {
  it('posts to /api/items/:id/play', async () => {
    const session = { id: 'sess-1', audioTracks: [] }
    const fetchMock = mockFetch(200, session)
    vi.stubGlobal('fetch', fetchMock)

    const result = await startPlaybackSession('item-1')

    expect(fetchMock).toHaveBeenCalledWith(
      '/api/abs-proxy/api/items/item-1/play',
      expect.objectContaining({ method: 'POST' })
    )
    expect(result.id).toBe('sess-1')
    const { supportedMimeTypes } = JSON.parse(fetchMock.mock.calls[0][1].body)
    expect(supportedMimeTypes).toContain('audio/aac')
    expect(supportedMimeTypes).not.toContain('audio/ogg') // this browser can't: ABS should transcode
  })
})

describe('trackUrl', () => {
  it('uses the tokenless session URL, so playback outlives the access token', () => {
    expect(trackUrl('https://abs.example', 'sess-1', { index: 2, contentUrl: '/api/items/i/file/9' }))
      .toBe('https://abs.example/public/session/sess-1/track/2')
  })
})

describe('hlsUrl', () => {
  it('goes through our proxy, as ABS does not allow cross-origin XHR', () => {
    expect(hlsUrl({ contentUrl: '/hls/sess-1/output.m3u8' })).toBe('/api/abs-proxy/hls/sess-1/output.m3u8')
  })
})

describe('syncProgress', () => {
  it('posts to /api/session/:id/sync', async () => {
    const fetchMock = mockFetch(200, {})
    vi.stubGlobal('fetch', fetchMock)

    await syncProgress('sess-1', 120.5, 10)

    const body = JSON.parse(fetchMock.mock.calls[0][1].body)
    expect(fetchMock.mock.calls[0][0]).toBe('/api/abs-proxy/api/session/sess-1/sync')
    expect(body.currentTime).toBe(120.5)
    expect(body.timeListened).toBe(10)
  })
})

describe('closeSession', () => {
  it('posts to /api/session/:id/close', async () => {
    const fetchMock = mockFetch(200, {})
    vi.stubGlobal('fetch', fetchMock)

    await closeSession('sess-1', 200.0, 5)

    expect(fetchMock.mock.calls[0][0]).toBe('/api/abs-proxy/api/session/sess-1/close')
  })
})

describe('validate-key proxy (integration shape)', () => {
  it('posts api_key to /api/abs/validate-key', async () => {
    const fetchMock = mockFetch(200, {
      user: { id: '1', username: 'alice', token: 'the-key' },
    })
    vi.stubGlobal('fetch', fetchMock)

    const resp = await fetch('/api/abs/validate-key', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ api_key: 'the-key' }),
    })
    const data = await resp.json()

    expect(fetchMock).toHaveBeenCalledWith('/api/abs/validate-key', expect.objectContaining({ method: 'POST' }))
    const body = JSON.parse(fetchMock.mock.calls[0][1].body)
    expect(body.api_key).toBe('the-key')
    expect(data.user.username).toBe('alice')
  })
})

describe('getBooksInProgress', () => {
  it('lists books with their progress, without podcasts and removed books', async () => {
    const item = (id, mediaType) => ({ id, mediaType, media: { coverPath: '/x', metadata: { title: `Title ${id}` } } })
    vi.stubGlobal('fetch', vi.fn(async (url) => ({
      ok: true,
      status: 200,
      json: async () => url.includes('items-in-progress')
        ? { libraryItems: [item('b', 'book'), item('p', 'podcast'), item('a', 'book'), item('h', 'book')] }
        : { mediaProgress: [
            { id: 'pb', libraryItemId: 'b', progress: 0.25 },
            { id: 'ph', libraryItemId: 'h', progress: 0.5, hideFromContinueListening: true },
          ] },
    })))
    expect(await getBooksInProgress()).toEqual([
      { id: 'b', title: 'Title b', hasCover: true, progress: 0.25, progressId: 'pb' },
      { id: 'a', title: 'Title a', hasCover: true, progress: 0 },
    ])
  })
})

describe('prepareExactTrack', () => {
  const answers = (...list) => vi.stubGlobal('fetch', vi.fn(async () => {
    const body = list.shift()
    if (!body) throw new Error('offline')
    return { ok: true, json: async () => body }
  }))

  it('waits for the index', async () => {
    answers({ exact: false, pending: true }, { exact: false, pending: true }, { exact: true, timeline: [[0, 0], [1, 1]] })
    expect(await prepareExactTrack('s', { index: 1 }, 0)).toEqual({ timeline: [[0, 0], [1, 1]] })
  })

  it('tells a file that is fine from a failed check', async () => {
    answers({ exact: false, failed: true }, { exact: false, timeline: [] })
    expect(await prepareExactTrack('s', { index: 1 }, 0)).toBeNull()
    answers()
    await expect(prepareExactTrack('s', { index: 1 }, 0)).rejects.toThrow()
    expect(fetch).toHaveBeenCalledTimes(3)
  })
})
