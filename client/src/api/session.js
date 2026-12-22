// The signed-in ABS session. ABS access tokens are short-lived (1h by default), so every
// caller asks for one via freshToken()/authFetch() instead of holding on to a copy.
import { reactive } from 'vue'

const KEYS = {
  token: 'abs_token',
  refreshToken: 'abs_refresh_token',
  tokenExpiresAt: 'abs_token_expires_at',
  username: 'abs_username',
  userId: 'abs_user_id',
}

export const auth = reactive({ token: '', refreshToken: '', tokenExpiresAt: '', username: '', userId: '' })

function readStorage() {
  // Without a refresh token it's a login from before ABS 2.26's token system;
  // ABS 3 rejects those, so the user has to sign in again
  const valid = !!localStorage.getItem(KEYS.refreshToken)
  for (const [field, key] of Object.entries(KEYS)) {
    auth[field] = (valid && localStorage.getItem(key)) || ''
  }
}
readStorage()
// Another tab signed in or out, or refreshed (which replaces the refresh token)
window.addEventListener('storage', readStorage)

/** When to refresh, on our own clock: 90% into the token's lifetime. */
function refreshTime(token) {
  try {
    const { iat, exp } = JSON.parse(atob(token.split('.')[1].replace(/-/g, '+').replace(/_/g, '/')))
    if (exp > iat) return Date.now() + (exp - iat) * 900
  } catch {}
  return Infinity // unknown: rely on the 401 retry
}

/** `user` as returned by /api/abs/login and /api/abs/refresh */
export function setSession(user) {
  Object.assign(auth, {
    token: user.accessToken,
    refreshToken: user.refreshToken,
    tokenExpiresAt: String(refreshTime(user.accessToken)),
    username: user.username,
    userId: user.id,
  })
  for (const [field, key] of Object.entries(KEYS)) localStorage.setItem(key, auth[field])
}

export function clearSession() {
  for (const [field, key] of Object.entries(KEYS)) {
    auth[field] = ''
    localStorage.removeItem(key)
  }
}

let refreshing = null

/** Concurrent callers share one refresh. */
function refresh() {
  refreshing ??= doRefresh().finally(() => { refreshing = null })
  return refreshing
}

async function doRefresh() {
  const refreshToken = auth.refreshToken
  if (!refreshToken) throw new Error('Not signed in')
  const resp = await fetch('/api/abs/refresh', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ refresh_token: refreshToken }),
  })
  if (resp.status === 401) {
    clearSession()
    throw new Error('Your session has expired. Please sign in again.')
  }
  // ABS restarting or unreachable: stay signed in, the next call tries again
  if (!resp.ok) throw new Error('Could not refresh the ABS session')
  const { user } = await resp.json()
  // Signed out while we were waiting
  if (!auth.refreshToken) throw new Error('Not signed in')
  setSession(user)
  return auth.token
}

/** An access token that isn't about to expire. Throws if the session is over. */
export async function freshToken() {
  if (auth.token && Date.now() < Number(auth.tokenExpiresAt)) return auth.token
  return refresh()
}

/** fetch() with the Bearer token; refreshes and retries once if ABS answers 401. */
export async function authFetch(url, init = {}) {
  const send = (token) =>
    fetch(url, { ...init, headers: { ...init.headers, Authorization: `Bearer ${token}` } })
  const token = await freshToken()
  const resp = await send(token)
  if (resp.status !== 401) return resp
  return send(auth.token && auth.token !== token ? auth.token : await refresh())
}

export async function logout() {
  const refreshToken = auth.refreshToken
  clearSession()
  if (!refreshToken) return
  try {
    await fetch('/api/abs/logout', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ refresh_token: refreshToken }),
    })
  } catch (e) {
    console.warn('Could not end the ABS session:', e)
  }
}
