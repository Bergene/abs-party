# Architecture

## Layout

```
server/src/
  lib.rs         route table, login/config handlers
  exact_audio.rs files browsers disagree about, with an exact time index
  mp3.rs         finds the frames of an MP3
  mp4.rs         checks MP4 time stamps, writes the MP4 header with the exact index
  quiet.rs       finds pauses in the narration
  splice.rs      weaves silence into a file while it's streamed
  proxy.rs       ABS REST proxy; its route table is the allowlist
  ws_handler.rs  per-connection WebSocket loop
  hub.rs         room registry, play/pause/seek/settings handling
  room.rs        Room state, host transfer, broadcast
  models.rs      WebSocket message types, RoomSettings
client/src/
  views/         Home (login), BookPicker (create room), Room (player)
  components/    BookBrowser, ContinueListening, ProgressBar, SettingsDialog
  composables/   useAbsPlayer (hls.js / direct play), useWebSocket, useSyncEngine
  api/abs.js     ABS REST calls via /api/abs-proxy
  api/session.js ABS tokens: storage, refresh, authFetch
  utils/roomSettings.js  last-used room settings (localStorage)
  utils/device.js  settings of this browser (localStorage)
```

## HTTP routes

| Route | |
|---|---|
| `GET /ws` | WebSocket |
| `POST /api/abs/login` | Username/password login, forwarded to ABS; returns `user.accessToken` and `user.refreshToken` |
| `POST /api/abs/refresh` | `{ refresh_token }` -> new token pair. 401 = session over, 502 = ABS unreachable |
| `POST /api/abs/logout` | `{ refresh_token }`, ends the ABS session |
| `POST /api/abs/validate-key` | Validate an ABS API key via `/api/me` (not used by the UI) |
| `/api/abs-proxy/api/...` | ABS REST proxy. Only the routes in `proxy.rs` (others 403, wrong method 405); every segment must be `[A-Za-z0-9_-]+` |
| `GET /api/audio/<session>/<index>/prepare` | Checks an MP3 or MP4 track and indexes it if needed; `{ exact, timeline }`, where `exact` tells whether to play `track.m4a`; or `pending` / `failed` |
| `GET /api/audio/<session>/<index>/track.m4a` | The track with an exact time index, supports ranges |
| `GET /api/config` | `{ abs_base_url }`, the public ABS URL (runtime config for the SPA) |
| `GET /health` | |
| `*` | SPA, falls back to `index.html` |

Covers go through the proxy too: `GET api/items/<id>/cover` is the one path allowed without a Bearer token (ABS serves covers unauthenticated and `<img>` can't send headers); no token is ever forwarded for it. Audio is loaded straight from ABS (`/public/session/<id>/track/<index>`), except books ABS has to transcode: their HLS files go through the proxy (`GET hls/<stream>/<file>`), because ABS sends no CORS headers for them. Neither needs a token while the playback session is open, so playback isn't cut off when the access token (1h by default) expires.

### Files browsers disagree about

Drift correction compares `currentTime`, so it can't notice when browsers report the same time but play different audio. That happens with

- **MP3s:** there is no exact time index, and after a seek every browser estimates where it is in its own way: a fixed offset, up to seconds (with files joined from several MP3s, minutes). ABS's HLS output has the same problem.
- **M4Bs whose time stamps don't add up to the audio in them:** Firefox goes by the time stamps and plays gaps as silence, Chromium counts the audio it has played and skips them. The offset grows: 1 ms per second for time stamps that are 0.1% off, or by the length of every gap, for example between chapters that were joined.

So for every direct-play MP3 and MP4 track the client first calls `prepare`. The server reads an MP3 once in full, or the `moov` box of an MP4 (time stamps within 30 ms and no long gaps: fine as it is). Otherwise it describes the frames, each with its real duration, in a new MP4 header (`mp3.rs`, `mp4.rs`), and serves "header + original file" as `track.m4a`, passing range requests on to ABS. Gaps over 250 ms are filled with silent AAC frames, which `splice.rs` weaves into the stream at the right place (Chromium ignores frames stored further back than the audio before them). Nothing is re-encoded or stored; only the header (4 bytes per frame) is cached in memory, shared by all sessions of the same file.

ABS's chapters and progress use the file's own time stamps. For repaired MP4s `prepare` therefore also returns a `timeline` of `[file time, audio time]` points; `useAbsPlayer` translates (`utils/timeline.js`), so positions everywhere else are file times.

While an index takes long, `prepare` answers `pending` every 20s and the client asks again. If it fails three times (`failed`), it's an unknown kind of audio (`checked: false`), or the browser can't play the result, the client uses the ordinary URL, and the settings dialog says that the listener may drift. Damaged audio that a browser refuses to decode is skipped, without leaving the indexed version.

## Sync model

- The server keeps the authoritative `position`, `playing` and `speed` for each room and extrapolates the position while playing.
- **Play is two-phase (ready-check):** a `play_intent` makes everyone pause, seek and buffer; each client replies `ready` once its session is open and the audio has data (`utils/playable.js`, 20s fallback); once all have replied, or after 25s, the server broadcasts `play`.
- **Drift correction is client-side:** each client keeps a room clock (`utils/roomClock.js`) from `room_state`/`play`/`pause`/`seek`, re-aligned with the server's clock by the position in every `pong` (each 2s; the quickest recent round trip counts). Twice a second `useSyncEngine.follow()` compares the player with it: a gap over 30 ms is closed by playing 1–3% faster or slower, over 1s by a seek. It never seeks while audio is still loading, and waits longer after each seek that didn't help (8–60s); otherwise a slow connection only ever plays snippets. (The server never sends `sync`.)
- **Re-aligning:** what a browser reports isn't always what is audible, and that difference is invisible to drift correction. A seek makes them agree again, so `follow()` does one at the start of a chapter and about every 5 minutes within longer ones, at most once in 2 minutes. `utils/alignPlan.js` plans those moments by dividing the chapter evenly, so they're the same for everyone. Ahead of time it asks `/api/audio/:session/:index/quiet?from=&to=` for the quietest 0.8s within 45s of the planned moment: `quiet.rs` decodes that part of the file (Symphonia; AAC-LC and MP3) and compares loudness. Frame sizes would be cheaper, but say nothing at a constant bitrate. No answer means the planned moment itself. A seek makes a player late by 50–600 ms, depending on browser, book and computer, so `useSyncEngine` measures that 0.4s after each re-align and seeks that much further ahead the next time (0.1s until it knows). If it's more than 0.12s off, it does so right away, once.
- **Playback rate:** each change of rate can be audible, so `useAbsPlayer` never plays at exactly 1 (Firefox clicks when it switches between plain and adjusted playback) and turns `preservesPitch` off unless the room has a speed set (Chromium's pitch correction distorts at small changes).
- **Audio timing:** the device setting makes the player run ahead of the room by a fixed time. Only `useAbsPlayer` knows about it; all positions outside are room positions.
- **Autoplay:** a browser may refuse `play()` without a user gesture (e.g. a guest opened the invite link directly). The player sets `blocked` and the room shows a "tap to listen along" button that resumes locally only.
- `pause`/`seek` are applied immediately and sent to everyone except the sender. A `seek` (or `pause`) while a ready-check is pending cancels that play; the play button has to be pressed again.
- **Changing the book:** `change_item` looks the book up with the sender's token, pauses the room at the sender's progress and broadcasts `item_changed`. Clients close the old playback session (saving the position) before they open the new one. Someone who can't open it answers ready-checks at once, so nobody waits for them.
- **Room codes** are chosen by the client and normalized by `hub::room_code`. `create_room` joins the room if it exists and creates it otherwise; invite links (`/room/<code>?book=<item>`) and reconnects use it too. `join` is only for codes without a known book: if there is no such room, the server answers `book_needed` and the client shows the picker.
- **Host** = room creator; on leave, host passes to the next participant in join order (`host_changed`).
- **Permissions:**

  | Message | Who may send |
  |---|---|
  | `play_intent`, `pause`, `seek`, `change_item` | anyone; host only if `host_only_controls` (others get `control_denied` and snap back) |
  | `ready` | anyone (part of the play handshake) |
  | `update_settings` | host only (silently ignored otherwise) |
  | `speed` | host only (protocol only — no UI yet) |

- `RoomSettings.pause_on_join_leave`:
  - on: a join while playing becomes a ready-check including the newcomer (`play_intent` with `joined: true`), so everyone waits for them to load and then resumes together. A join during a pending ready-check adds the newcomer to it. A leave while playing pauses.
  - off: joins and leaves don't touch playback; a newcomer follows the room clock.
  - Either way, a leaver is dropped from a pending ready-check so it can't block play.

## WebSocket protocol

JSON with a `type` field.

Client → server:

```
create_room      { room_id, abs_token, item_id, settings? }  // title/author/library looked up from ABS
join             { room_id, abs_token }
play_intent      { position }
ready            {}
pause            { position }
seek             { position }
speed            { rate }                       // host only, 0.25–4.0, no UI yet
update_settings  { settings }                   // host only
change_item      { abs_token, item_id }
ping             { sent_at }
```

`create_room` for an ID that already exists joins that room instead, and the existing settings stay.

`create_room` loads the item with the host's token (`GET /api/items/<id>?expanded=1&include=progress`), so the title, author, library and a new room's start position (the host's progress; 0 if finished, like ABS) are ABS's, and a host can't open a room for an item they can't access (ABS 403/404 → `error`).

Input checks: `room_id` is exactly 8 letters/digits; `item_id` must be a UUID (reserialized canonically, since it ends up in every guest's proxied ABS URLs); title/author are clipped to 300 chars; positions must be finite and ≥ 0; WebSocket messages over 64 KiB close the connection.

Server → client:

```
room_state         { room_id, item, position, playing, speed, participants[{name,is_host}], settings }
play_intent        { position, sender_name, joined? }  // joined: sync-pause for a newcomer, resumes automatically
play               { position, host_time, sender_name }
pause              { position, sender_name }
seek               { position, sender_name }
speed              { rate, sender_name }
settings_changed   { settings }
item_changed       { item, position, sender_name }  // paused at position
book_needed        { message }                 // no such room, or no access to the book
control_denied     { position, playing }       // only to the rejected sender
participant_joined { name }
participant_left   { name }
host_changed       { name }
pong               { sent_at, position, playing }
error              { message }                 // client treats as fatal
```

`settings` = `{ host_only_controls: bool (false), pause_on_join_leave: bool (true) }`.
