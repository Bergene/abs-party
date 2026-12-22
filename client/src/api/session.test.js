import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { auth, setSession, clearSession, freshToken, authFetch, logout } from './session.js'

function jwt(lifetimeSeconds, id) {
  const iat = Math.floor(Date.now() / 1000)
  return `h.${btoa(JSON.stringify({ iat, exp: iat + lifetimeSeconds, jti: id }))}.s`
}
const user = (accessToken, refreshToken) => ({ id: '1', username: 'alice', accessToken, refreshToken })
const reply = (status, body = {}) => ({ ok: status < 300, status, json: async () => body })

const T1 = jwt(3600, 'one')
const T2 = jwt(3600, 'two')

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  setSession(user(T1, 'r1'))
})
afterEach(() => {
  clearSession()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('freshToken', () => {
  it('returns the current token without a request while it is valid', async () => {
    const f = vi.fn()
    vi.stubGlobal('fetch', f)
    expect(await freshToken()).toBe(T1)
    expect(f).not.toHaveBeenCalled()
  })

  it('refreshes shortly before expiry, once for concurrent callers, and stores the result', async () => {
    vi.setSystemTime(Date.now() + 3500_000)
    const f = vi.fn().mockResolvedValue(reply(200, { user: user(T2, 'r2') }))
    vi.stubGlobal('fetch', f)
    expect(await Promise.all([freshToken(), freshToken()])).toEqual([T2, T2])
    expect(f).toHaveBeenCalledTimes(1)
    expect(JSON.parse(f.mock.calls[0][1].body)).toEqual({ refresh_token: 'r1' })
    expect(localStorage.getItem('abs_refresh_token')).toBe('r2')
  })

  it('signs out when ABS rejects the refresh token', async () => {
    vi.setSystemTime(Date.now() + 3600_000)
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(reply(401)))
    await expect(freshToken()).rejects.toThrow('sign in again')
    expect(auth.token).toBe('')
    expect(localStorage.getItem('abs_refresh_token')).toBeNull()
  })

  it('stays signed in when ABS is unreachable', async () => {
    vi.setSystemTime(Date.now() + 3600_000)
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(reply(502)))
    await expect(freshToken()).rejects.toThrow()
    expect(auth.refreshToken).toBe('r1')
  })
})

describe('authFetch', () => {
  it('refreshes and retries once on 401', async () => {
    const f = vi.fn()
      .mockResolvedValueOnce(reply(401))
      .mockResolvedValueOnce(reply(200, { user: user(T2, 'r2') }))
      .mockResolvedValueOnce(reply(200))
    vi.stubGlobal('fetch', f)
    expect((await authFetch('/x', { method: 'POST' })).status).toBe(200)
    expect(f.mock.calls.map((c) => c[0])).toEqual(['/x', '/api/abs/refresh', '/x'])
    expect(f.mock.calls[2][1]).toEqual({ method: 'POST', headers: { Authorization: `Bearer ${T2}` } })
  })
})

describe('storage', () => {
  it('picks up a refresh by another tab, and drops a login without refresh token', () => {
    localStorage.setItem('abs_token', T2)
    window.dispatchEvent(new Event('storage'))
    expect(auth.token).toBe(T2)
    localStorage.removeItem('abs_refresh_token')
    window.dispatchEvent(new Event('storage'))
    expect(auth.token).toBe('')
  })
})

describe('logout', () => {
  it('clears the session and ends it on ABS', async () => {
    const f = vi.fn().mockResolvedValue(reply(204))
    vi.stubGlobal('fetch', f)
    await logout()
    expect(auth.token).toBe('')
    expect(f.mock.calls[0][0]).toBe('/api/abs/logout')
    expect(JSON.parse(f.mock.calls[0][1].body)).toEqual({ refresh_token: 'r1' })
  })
})
