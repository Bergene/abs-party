# abs-party

Listen to an audiobook together on a shared [Audiobookshelf](https://www.audiobookshelf.org/) (ABS) instance. One person (the host) opens a room with a book, others join by link or room code, and playback stays in sync for everyone.

Requires Audiobookshelf 2.26 or newer; tested with 3.0.0.

## Credits

abs-party was created by [0xpr03](https://github.com/0xpr03). This is a fork of the original project, [0xpr03/abs-party](https://github.com/0xpr03/abs-party); thanks to its author and contributors.

This fork adds:

- Support for Audiobookshelf 3.0 and its new login tokens
- Closer sync between listeners, and fixes for rooms that never started
- A chapter list in the room
- Deployment from this repository with Portainer

These changes are only available from this repository. There is no ready-made Docker image of this fork: Portainer builds it from the source code here.

## Install with Portainer

1. In Portainer, go to **Stacks > Add stack**, name it `abs-party` and choose the build method **Repository**.
2. Fill in:
   - **Repository URL**: `https://github.com/Bergene/abs-party`
   - **Repository reference**: `refs/heads/main`
   - **Compose path**: `docker-compose.yml`
3. Under **Environment variables**, add `ABS_BASE_URL` and any of the optional ones you need:

   | Variable | Default | |
   |---|---|---|
   | `ABS_BASE_URL` | | Your Audiobookshelf address as reached from the abs-party container (**required**) |
   | `ABS_PUBLIC_URL` | `ABS_BASE_URL` | Your Audiobookshelf address as reached from listeners' browsers, if that's a different one |
   | `ABS_PARTY_PORT` | `3456` | Port abs-party gets on the Docker host |

4. Choose **Deploy the stack**. The first build takes a few minutes.
5. Open `http://<docker host>:3456` and sign in with your Audiobookshelf account.

### Which Audiobookshelf address?

Both the abs-party container and every listener's browser need to reach Audiobookshelf: the container for logins and book details, the browsers for the audio.

- **One address that works everywhere**, such as `https://abs.example.com` or `http://192.168.1.10:13378` on a home network: set only `ABS_BASE_URL`.
- **Different addresses inside and outside**: set `ABS_BASE_URL` to the one the container can use and `ABS_PUBLIC_URL` to the one browsers can use.
- Don't use `localhost` in `ABS_BASE_URL`: there it means the abs-party container itself, not the Docker host.

### HTTPS

To use abs-party over the internet, put it behind an HTTPS reverse proxy that points to `<docker host>:3456`, with WebSocket support enabled (`/ws`). Browsers then only play the audio if they reach Audiobookshelf over HTTPS too.

### Updating

Open the stack in Portainer and choose **Pull and redeploy**. The image is rebuilt from the latest version of this repository. Open rooms are closed by the restart.

## How it works

- **Log in with your ABS account.** The party server forwards the login to ABS; there are no separate accounts. The browser keeps the ABS tokens and renews them as needed.
- **Everyone streams from ABS themselves.** Each listener has their own ABS playback session, so progress is saved to their own account. The party server only relays audio for books that ABS has to transcode.
- **The party server is a sync bus.** A WebSocket per listener relays play/pause/seek; play waits until everyone has buffered, and each listener keeps itself in step with the room: small gaps by playing very slightly faster or slower, gaps over 1.5s by jumping.
- **ABS API calls go through a reverse proxy** (`/api/abs-proxy/*`) to avoid CORS. Only an allowlist of read and playback-session endpoints is forwarded.
- **Chapters:** the room sidebar lists the book's chapters. Clicking one takes everyone there and starts playing once all have loaded it.
- **Safety bookmarks:** when you open a room, your own ABS position is saved as a bookmark (`pre_party_<datetime>`); clicking Leave saves another (`leave_<datetime>`). The room sidebar lists your bookmarks for the book; clicking one seeks everyone there.
- **Who controls playback:** by default *everyone* in the room can play, pause and seek, and it applies to all listeners. The host can restrict this to themselves.
- **The host** is whoever created the room. If they leave or lose their connection, the longest-present listener becomes host and keeps it (reconnecting doesn't give it back).
- **Room settings** (only the host can change them; set when creating the room, toggleable in the room; your last choice is remembered for your next room):

  | Setting | Default | |
  |---|---|---|
  | Only host controls playback | off | Guests can't play, pause or seek |
  | Pause on join / leave | on | A join pauses everyone until the newcomer has loaded and buffered, then playback resumes on its own. A leave pauses. When off, playback continues and newcomers catch up on their own |
- **Rooms live in memory** and disappear when the last person leaves. No database.

## Development

Rust (axum) server that also serves the Vue 3 SPA. See [ARCHITECTURE.md](ARCHITECTURE.md) for internals.

```sh
cd server && cargo run                    # Rust 1.85+
cd client && npm install && npm run dev   # http://localhost:5173, proxies /api and /ws to :3456
```

Tests: `cargo test` in `server/`, `npm test` in `client/`.

## License

[GPL-3.0](LICENSE), like the original project.
