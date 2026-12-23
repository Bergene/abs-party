//! `/api/audio/*`: files that browsers disagree about get an exact time index here, so that
//! every browser plays the same audio at the same position: MP3s (see mp3.rs) and M4Bs with wrong time stamps (mp4.rs). All other audio goes straight from ABS to
//! the browser.
//!
//! No token needed, like ABS's own `/public/session/...`: the playback session ID is the secret.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use bytes::Bytes;
use futures_util::{stream, StreamExt, TryStreamExt};
use tokio::sync::OnceCell;
use uuid::Uuid;

use crate::{
    mp3::Scanner,
    mp4::{repair, Timeline},
    splice::{Insert, Splicer},
    AppState,
};

/// Indexing an MP3 reads the whole file once. If that takes longer than this, the client asks again;
/// proxies in between may cut off requests that take a minute.
const PREPARE_WAIT: Duration = Duration::from_secs(20);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// About 4 bytes per 26 ms of audio, so this holds hundreds of hours
const CACHE_BYTES: usize = 128 * 1024 * 1024;
const CACHE_TRACKS: usize = 10_000;

/// Enough to tell the kind of file
const PEEK_BYTES: u64 = 16;
const MAX_MOOV_BYTES: u64 = 64 * 1024 * 1024;

struct Indexed {
    header: Bytes,
    /// Silence to add to the file
    inserts: Vec<Insert>,
    /// Including the inserts
    file_len: u64,
    /// Empty if real time is the file's time
    timeline: Timeline,
}

/// `None` in the cell: browsers can play the file as it is, or we can't help
type Slot = Arc<OnceCell<Option<Arc<Indexed>>>>;
type TrackId = (Uuid, u32);

#[derive(Default)]
pub struct ExactAudio(Mutex<Cache>);

#[derive(Default)]
struct Cache {
    /// Every listener has their own ABS session, but they share the file
    tracks: HashMap<TrackId, String>,
    files: HashMap<String, Slot>,
}

impl ExactAudio {
    fn get(&self, track: &TrackId) -> Option<Option<Arc<Indexed>>> {
        let cache = self.0.lock().unwrap();
        cache.files.get(cache.tracks.get(track)?)?.get().cloned()
    }

    fn slot(&self, track: TrackId, file: String) -> Slot {
        let mut cache = self.0.lock().unwrap();
        let used: usize = cache
            .files
            .values()
            .filter_map(|s| s.get()?.as_ref().map(|i| i.header.len()))
            .sum();
        // Rare, and whatever is still playing is simply indexed again
        if used > CACHE_BYTES || cache.tracks.len() > CACHE_TRACKS {
            *cache = Cache::default();
        }
        cache.tracks.insert(track, file.clone());
        cache.files.entry(file).or_default().clone()
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/:session_id/:index/prepare", get(prepare))
        .route("/:session_id/:index/track.m4a", get(track))
}

/// `{ exact: true, timeline }` once `track.m4a` can be played, `false` if the track should be played
/// straight from ABS. `{ pending }`: ask again. `{ failed }`: we couldn't tell, so listeners may
/// drift apart.
async fn prepare(State(state): State<AppState>, Path((session, index)): Path<TrackId>) -> Response {
    let found = match tokio::time::timeout(PREPARE_WAIT, indexed(&state, (session, index))).await {
        Ok(Ok(found)) => found,
        Ok(Err(e)) => {
            tracing::warn!("Could not index track {index}: {e:#}");
            return Json(serde_json::json!({ "exact": false, "failed": true })).into_response();
        }
        Err(_) => {
            tracing::info!("Still indexing track {index}");
            return Json(serde_json::json!({ "exact": false, "pending": true })).into_response();
        }
    };
    tracing::info!("Track {index}: {}", if found.is_some() { "exact index" } else { "played as it is" });
    let timeline = found.as_ref().map(|f| &f.timeline[..]).unwrap_or_default();
    Json(serde_json::json!({ "exact": found.is_some(), "timeline": timeline })).into_response()
}

async fn indexed(state: &AppState, track: TrackId) -> anyhow::Result<Option<Arc<Indexed>>> {
    if let Some(known) = state.exact_audio.get(&track) {
        return Ok(known);
    }
    let state = state.clone();
    // Its own task, so it completes even if this listener stops waiting
    tokio::spawn(async move {
        let source = Source { state: &state, track };
        let (head, total, headers) = source.read(0, PEEK_BYTES).await?;
        let h = |name| headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default();
        let file = match h(header::ETAG) {
            "" => format!("{}/{}", track.0, track.1),
            etag => format!("{etag} {total} {}", h(header::LAST_MODIFIED)),
        };
        let slot = state.exact_audio.slot(track, file);
        let index = || async {
            let found = match head.get(4..8) {
                Some(b"ftyp") => index_mp4(&source, total).await?,
                _ => index_mp3(&source).await?,
            };
            Ok::<_, anyhow::Error>(found.map(|(header, inserts, timeline)| {
                let file_len = total + inserts.iter().map(Insert::len).sum::<u64>();
                Arc::new(Indexed { header: header.into(), inserts, file_len, timeline })
            }))
        };
        slot.get_or_try_init(index).await.cloned()
    })
    .await?
}

struct Source<'a> {
    state: &'a AppState,
    track: TrackId,
}

impl Source<'_> {
    /// Up to `len` bytes at `from`, and the size of the whole file
    async fn read(&self, from: u64, len: u64) -> anyhow::Result<(Bytes, u64, reqwest::header::HeaderMap)> {
        let range = format!("bytes={from}-{}", from + len - 1);
        let resp = self.state.abs.session_track(self.track.0, self.track.1, Some(&range)).await?.error_for_status()?;
        let headers = resp.headers().clone();
        let total = headers
            .get(header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok()?.rsplit('/').next()?.parse().ok())
            .ok_or_else(|| anyhow::anyhow!("Audiobookshelf didn't answer with a part of the file"))?;
        Ok((tokio::time::timeout(READ_TIMEOUT, resp.bytes()).await??, total, headers))
    }
}

type Found = Option<(Vec<u8>, Vec<Insert>, Timeline)>;

async fn index_mp3(source: &Source<'_>) -> anyhow::Result<Found> {
    let mut resp = source.state.abs.session_track(source.track.0, source.track.1, None).await?.error_for_status()?;
    let mut scanner = Scanner::default();
    while let Some(data) = tokio::time::timeout(READ_TIMEOUT, resp.chunk()).await?? {
        scanner.feed(&data);
    }
    Ok(scanner.finish().map(|header| (header, Vec::new(), Vec::new())))
}

/// Length of a box's own header, and of the whole box, from its first 16 bytes
fn box_size(head: &[u8], rest_of_file: u64) -> Option<(u64, u64)> {
    let (skip, len) = match u32::from_be_bytes(head[..4].try_into().ok()?) {
        0 => (8, rest_of_file),
        1 => (16, u64::from_be_bytes(head[8..16].try_into().ok()?)),
        n => (8, u64::from(n)),
    };
    // An empty box is fine (ffmpeg writes one), anything smaller would make us go in circles
    (len >= skip).then_some((skip, len))
}

/// Only reads the file's own index, wherever that is
async fn index_mp4(source: &Source<'_>, total: u64) -> anyhow::Result<Found> {
    let mut at = 0;
    while at + 16 <= total {
        let (head, ..) = source.read(at, 16).await?;
        if head.len() < 16 {
            break;
        }
        let Some((skip, len)) = box_size(&head, total - at) else { break };
        if &head[4..8] == b"moov" {
            if len > MAX_MOOV_BYTES {
                break;
            }
            let (moov, ..) = source.read(at + skip, len - skip).await?;
            return Ok(repair(&moov).and_then(|(track, timeline)| Some((track.header(total)?, track.inserts, timeline))));
        }
        at = at.saturating_add(len);
    }
    Ok(None)
}

/// The header we made up, followed by the file as ABS has it.
async fn track(
    State(state): State<AppState>,
    Path((session, index)): Path<TrackId>,
    headers: HeaderMap,
) -> Response {
    let found = match indexed(&state, (session, index)).await {
        Ok(Some(found)) => found,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
    };
    let head_len = found.header.len() as u64;
    let total = head_len + found.file_len;

    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(parse_range);
    let (start, end) = match range {
        Some((Some(start), end)) => (start, end.map_or(total, |e| e.saturating_add(1).min(total))),
        Some((None, Some(last))) => (total.saturating_sub(last), total),
        _ => (0, total),
    };
    if start >= end {
        return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{total}"))])
            .into_response();
    }

    let part = |n: u64| n.min(head_len) as usize;
    let header_part = found.header.slice(part(start)..part(end));
    let body = if end > head_len {
        let mut splicer = Splicer::new(&found.inserts, start.saturating_sub(head_len), end - head_len);
        let mut first = vec![header_part];
        first.extend(splicer.feed(Bytes::new()));
        let first = stream::iter(first.into_iter().map(Ok::<_, reqwest::Error>));
        let part = splicer.file.clone();
        if part.is_empty() {
            Body::from_stream(first)
        } else {
            let bytes = format!("bytes={}-{}", part.start, part.end - 1);
            let resp = match state.abs.session_track(session, index, Some(&bytes)).await {
                // 200 would be the whole file instead of the requested part
                Ok(r) if r.status() == 206 || (part.start == 0 && r.status() == 200 && end == total) => r,
                _ => return StatusCode::BAD_GATEWAY.into_response(),
            };
            let file = stream::try_unfold((resp, splicer), |(mut resp, mut splicer)| async move {
                let Some(data) = resp.chunk().await? else { return Ok(None) };
                let pieces = splicer.feed(data).into_iter().map(Ok::<_, reqwest::Error>);
                Ok::<_, reqwest::Error>(Some((stream::iter(pieces), (resp, splicer))))
            });
            Body::from_stream(first.chain(file.try_flatten()))
        }
    } else {
        Body::from(header_part)
    };

    let mut resp = Response::builder()
        .header(header::CONTENT_TYPE, "audio/mp4")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, end - start);
    if range.is_some() {
        resp = resp
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {start}-{}/{total}", end - 1));
    }
    resp.body(body).unwrap()
}

/// First and last byte of `bytes=a-b`, `bytes=a-` or `bytes=-n` (the last n bytes)
fn parse_range(value: &str) -> Option<(Option<u64>, Option<u64>)> {
    let (a, b) = value.strip_prefix("bytes=")?.split_once('-')?;
    let number = |s: &str| if s.is_empty() { Some(None) } else { s.parse().ok().map(Some) };
    match (number(a)?, number(b)?) {
        (None, None) => None,
        range => Some(range),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_box_sizes() {
        let head = |a: u32, b: u64| [&a.to_be_bytes()[..], b"free", &b.to_be_bytes()].concat();
        assert_eq!(box_size(&head(8, 0), 99), Some((8, 8)));
        assert_eq!(box_size(&head(500, 0), 99), Some((8, 500)));
        assert_eq!(box_size(&head(0, 0), 99), Some((8, 99)));
        assert_eq!(box_size(&head(1, 5 << 32), 99), Some((16, 5 << 32)));
        assert_eq!(box_size(&head(7, 0), 99), None);
        assert_eq!(box_size(&head(1, 8), 99), None);
    }

    #[test]
    fn parses_ranges() {
        assert_eq!(parse_range("bytes=0-"), Some((Some(0), None)));
        assert_eq!(parse_range("bytes=5-9"), Some((Some(5), Some(9))));
        assert_eq!(parse_range("bytes=-100"), Some((None, Some(100))));
        for bad in ["bytes=-", "bytes=1-2,5-6", "bytes=x-", "items=0-1", ""] {
            assert_eq!(parse_range(bad), None, "{bad}");
        }
    }
}
