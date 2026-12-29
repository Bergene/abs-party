# abs-party

Listen to an audiobook together on a shared [Audiobookshelf](https://www.audiobookshelf.org/) (ABS) instance. One person (the host) opens a room with a book, others join by link or room code, and playback stays in sync for everyone.

Requires Audiobookshelf 2.26 or newer; tested with 3.0.0.

## Credits

abs-party was created by [0xpr03](https://github.com/0xpr03). This is a fork of the original project, [0xpr03/abs-party](https://github.com/0xpr03/abs-party); thanks to its author and contributors.

## What this fork adds

**Compatibility and installation**

- Support for Audiobookshelf 3.0 and its new login tokens, which are renewed while you listen.
- Installation with Portainer from a ready-made image.
- Separate Audiobookshelf addresses for the container and for browsers (`ABS_PUBLIC_URL`).
- Updates show up right away, without old pages lingering in the browser's cache.

**Sync**

- Listeners follow the server's clock and are normally kept within a tenth of a second, instead of only being corrected once they were seconds apart.
- Small corrections are made by playing 1–3% faster or slower, in a way that avoids clicks and static.
- Everyone re-aligns at the start of a chapter, and about every five minutes in a pause in the narration, where nobody notices.
- MP3s and faulty M4Bs, which browsers play differently, get an exact index so that everyone hears the same.
- **Settings** show how well your player is in sync. See [Staying in sync](#staying-in-sync) for how it all works.
- An **Audio timing** setting per device, to make up for speakers that play late, such as Bluetooth ones.
- Fixes for rooms that never started, and much less skipping on slow connections.

**Rooms**

- **Currently listening:** the books you're in the middle of, on the start page and when picking a book. ✕ takes a book off the list, in Audiobookshelf too, and keeps your progress; playing it brings it back.
- Room codes of your own choice, such as `friday-books`.
- Invite links that work for everyone with an account: they lead through signing in if needed, and open the room again if everyone had left.
- **Change book** for everyone without leaving the room.

**Room page**

- A chapter list: click a chapter to take everyone there. It shows where chapters start or how long they are. The **Chapters** button hides it.
- Buttons for the previous and next chapter, and adjustable skip lengths.
- A progress bar for the current chapter or the whole book, with a tooltip that shows where you'll land. Dragging it makes everyone jump once, when you let go.
- Three columns: chapters, player, listeners and bookmarks. On phones they are stacked.
- A **Settings** window with the room's settings and those of your own device clearly apart.
- A larger, scrollable log, which can be hidden.
- Bookmarks without a title are named after the chapter and the time in it: `Chapter 4 - 12:34 - 2026-01-31 20:15:00`.

GitHub builds the Docker image of this fork, `ghcr.io/bergene/abs-party`, after every change to `main`, for amd64 and arm64.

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

4. Choose **Deploy the stack**. If the image is refused with `denied` or `unauthorized`, the package is private: add `ghcr.io` under **Registries** in Portainer, with a GitHub token (classic) that has `read:packages`.
5. Open `http://<docker host>:3456` and sign in with your Audiobookshelf account.

### Which Audiobookshelf address?

Both the abs-party container and every listener's browser need to reach Audiobookshelf: the container for logins and book details, the browsers for the audio.

- **One address that works everywhere**, such as `https://abs.example.com` or `http://192.168.1.10:13378` on a home network: set only `ABS_BASE_URL`.
- **Different addresses inside and outside**: set `ABS_BASE_URL` to the one the container can use and `ABS_PUBLIC_URL` to the one browsers can use.
- Don't use `localhost` in `ABS_BASE_URL`: there it means the abs-party container itself, not the Docker host.

### HTTPS

To use abs-party over the internet, put it behind an HTTPS reverse proxy that points to `<docker host>:3456`, with WebSocket support enabled (`/ws`). Browsers then only play the audio if they reach Audiobookshelf over HTTPS too.

### Updating

Open the stack in Portainer and choose **Pull and redeploy**. It downloads the latest image. After a change to `main`, wait until the **CI** run under **Actions** on GitHub is green; until then you get the previous image. Open rooms are closed by the restart.

To check that it worked, reload the page, enter a room and open **Settings**: the version and the time it was built are at the bottom. If there was no newer image, both stay the same.

## How it works

- **Log in with your ABS account.** The party server forwards the login to ABS; there are no separate accounts. The browser keeps the ABS tokens and renews them as needed.
- **Everyone streams from ABS themselves.** Each listener has their own ABS playback session, so progress is saved to their own account. The party server only relays audio for books that ABS has to transcode, for MP3s and for M4Bs with inaccurate time stamps. It reads each MP3 once in full to index it, so their first start can take a few seconds longer.
- **The party server is a sync bus.** A WebSocket per listener relays play/pause/seek; play waits until everyone has buffered, and each listener keeps itself in step with the room (see [Staying in sync](#staying-in-sync)).
- **ABS API calls go through a reverse proxy** (`/api/abs-proxy/*`) to avoid CORS. Only an allowlist of read and playback-session endpoints is forwarded.
- **Chapters:** the room page lists the book's chapters. Clicking one takes everyone there and starts playing once all have loaded it.
- **Safety bookmarks:** when you open a room, your own ABS position is saved as a bookmark (`pre_party_<datetime>`); clicking Leave saves another (`leave_<datetime>`). The room sidebar lists your bookmarks for the book; clicking one seeks everyone there.
- **Who controls playback:** by default *everyone* in the room can play, pause and seek, and it applies to all listeners. The host can restrict this to themselves.
- **The host** is whoever created the room. If they leave or lose their connection, the longest-present listener becomes host and keeps it (reconnecting doesn't give it back).
- **Room settings** (under **Settings**; only the host can change them; your last choice is remembered for your next room):

  | Setting | Default | |
  |---|---|---|
  | Only host controls playback | off | Guests can't play, pause or seek |
  | Progress bar shows the current chapter only | on | Position and length of the chapter instead of the book. Books without chapters always show the whole book |
  | Skip back / forward | 10 s | 1 to 600 seconds, also for headset and lock screen buttons |
  | Pause on join / leave | on | A join pauses everyone until the newcomer has loaded and buffered, then playback resumes on its own. A leave pauses. When off, playback continues and newcomers catch up on their own |
- **Device settings** (under **Settings**; only for you, remembered in this browser):

  | Setting | Default | |
  |---|---|---|
  | Show the log at the bottom | on | Who joined, paused, jumped and so on |
  | Chapter list shows how long chapters are, not where they start | off | |
  | Keep screen on | on for phones and tablets | While you're in a room |
  | Audio timing | 0 ms | Plays up to a second earlier or later than the room |
- **Changing the book:** whoever may control playback can do it. Everyone's place in the old book is saved, and the new one waits, paused, at the progress of the person who picked it. A listener whose account has no access to it stays in the room, but hears nothing.
- **Room codes** have 3 to 32 letters (a-z), digits or dashes; upper and lower case are the same. Leave the field empty for a random code.
- **Invite links** contain the room code and the book. If the room is open, the link joins it, whatever it's playing. If not, whoever comes first opens it with the book from the link, at their own progress, and becomes host. With just a code, they pick a book first.
- **Rooms live in memory** and disappear when the last person leaves. No database.

## Staying in sync

Every player keeps itself in step with the room, in several ways:

| What | When | What you hear |
|---|---|---|
| **Following the server's clock.** Every 2 seconds each player asks the server where the room is, and takes the time the answer travelled into account | Always | Nothing |
| **Speed corrections** of 1% (3% if more than 0.2 s off) until the player is back in place | More than 0.03 s off | Hardly anything |
| **Jump**, with a sound and "Desync detected" in the log | More than 1 s off, for example after a hiccup in the connection | A short interruption |
| **Re-aligning at the start of a chapter** | Every chapter, but not within 2 minutes of the last time | At most a very short pause |
| **Re-aligning in a quiet moment** | About every 5 minutes within a chapter, or in a book without chapters | Usually nothing |

Re-aligning is there because the position a browser reports isn't always exactly what comes out of the speakers. The other corrections can't see that difference, but a small jump to the right position clears it. After a jump, a player needs a moment to get going again. It measures how long, and aims that much further ahead the next time. To hide the jump, the party server listens to the audio around the planned time (45 seconds either way) and picks the middle of the best pause. If it can't, players re-align at the planned time. That goes for audio other than MP3 and AAC (M4B, M4A), and for books that ABS has to transcode.

**Files that browsers play differently.** In MP3s, browsers only guess where they are after a jump. In M4Bs with gaps or errors in their time stamps, some play a gap as silence and others skip it. The party server checks every MP3 and M4B, and gives those files an exact index, filling long gaps with silence. Your files aren't changed.

**Under Settings**, while playing:

- **Sync right now** is how far your player is from the room. A few hundredths of a second are normal. It's what the browser reports; if you hear a difference that isn't shown here, the next time everyone re-aligns should clear it.
- **Audio** tells what the party server made of the file:
  - *corrected index from the party server*: browsers would play this file differently, so everyone gets the version with the exact index.
  - *original file, checked and fine*: nothing to correct.
  - *original file, couldn't be checked, so it may drift*: an unknown kind of audio, or something went wrong. The container's log says more.
  - If the line is missing, ABS is transcoding the book.
- **Audio timing** makes up for speakers that always play late by the same amount, such as Bluetooth ones.

## Development

Rust (axum) server that also serves the Vue 3 SPA. See [ARCHITECTURE.md](ARCHITECTURE.md) for internals.

```sh
cd server && cargo run                    # Rust 1.85+
cd client && npm install && npm run dev   # http://localhost:5173, proxies /api and /ws to :3456
```

Tests: `cargo test` in `server/`, `npm test` in `client/`. GitHub runs them before it publishes an image.

To build the image yourself: `docker build -t abs-party .`

## License

[GPL-3.0](LICENSE), like the original project.
