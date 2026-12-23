//! `/api/audio/*`: variable-bitrate MP3s with an exact time index (see mp3.rs), so that every
//! browser plays the same audio at the same position. All other audio goes straight from ABS
//! to the browser.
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
use futures_util::{stream, StreamExt};
use tokio::sync::OnceCell;
use uuid::Uuid;

use crate::{mp3::Scanner, AppState};

/// Indexing reads the whole file once. If that takes longer, the listener plays the file the
/// ordinary way; the index is still finished, for the next time.
const PREPARE_WAIT: Duration = Duration::from_secs(12);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// About 4 bytes per 26 ms of audio, so this holds hundreds of hours
const CACHE_BYTES: usize = 128 * 1024 * 1024;
const CACHE_TRACKS: usize = 10_000;

struct Indexed {
    header: Bytes,
    file_len: u64,
}

/// `None` in the cell: not an MP3 we can index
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

/// `{ exact: true }` once `track.m4a` can be played, `false` if the track should be played
/// straight from ABS.
async fn prepare(State(state): State<AppState>, Path((session, index)): Path<TrackId>) -> Response {
    let exact = match tokio::time::timeout(PREPARE_WAIT, indexed(&state, (session, index))).await {
        Ok(Ok(found)) => found.is_some(),
        Ok(Err(e)) => {
            tracing::warn!("Could not index track {index}: {e:#}");
            false
        }
        Err(_) => {
            tracing::warn!("Indexing track {index} takes long; playing it without for now");
            false
        }
    };
    Json(serde_json::json!({ "exact": exact })).into_response()
}

async fn indexed(state: &AppState, track: TrackId) -> anyhow::Result<Option<Arc<Indexed>>> {
    if let Some(known) = state.exact_audio.get(&track) {
        return Ok(known);
    }
    let state = state.clone();
    // Its own task, so it completes even if this listener stops waiting
    tokio::spawn(async move {
        let resp = state.abs.session_track(track.0, track.1, None).await?.error_for_status()?;
        let h = |name| resp.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or_default();
        let file = match h(header::ETAG) {
            "" => format!("{}/{}", track.0, track.1),
            etag => format!("{etag} {} {}", h(header::CONTENT_LENGTH), h(header::LAST_MODIFIED)),
        };
        let slot = state.exact_audio.slot(track, file);
        slot.get_or_try_init(|| scan(resp)).await.cloned()
    })
    .await?
}

async fn scan(mut resp: reqwest::Response) -> anyhow::Result<Option<Arc<Indexed>>> {
    let mut scanner = Scanner::default();
    let mut file_len = 0;
    while let Some(data) = tokio::time::timeout(READ_TIMEOUT, resp.chunk()).await?? {
        file_len += data.len() as u64;
        scanner.feed(&data);
    }
    Ok(scanner.finish().map(|h| Arc::new(Indexed { header: h.into(), file_len })))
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
        let from = start.saturating_sub(head_len);
        let bytes = format!("bytes={from}-{}", end - head_len - 1);
        let resp = match state.abs.session_track(session, index, Some(&bytes)).await {
            // 200 would be the whole file instead of the requested part
            Ok(r) if r.status() == 206 || (from == 0 && r.status() == 200 && end == total) => r,
            _ => return StatusCode::BAD_GATEWAY.into_response(),
        };
        let file = stream::try_unfold(resp, |mut resp| async move {
            Ok::<_, reqwest::Error>(resp.chunk().await?.map(|data| (data, resp)))
        });
        Body::from_stream(stream::iter([Ok(header_part)]).chain(file))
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
    fn parses_ranges() {
        assert_eq!(parse_range("bytes=0-"), Some((Some(0), None)));
        assert_eq!(parse_range("bytes=5-9"), Some((Some(5), Some(9))));
        assert_eq!(parse_range("bytes=-100"), Some((None, Some(100))));
        for bad in ["bytes=-", "bytes=1-2,5-6", "bytes=x-", "items=0-1", ""] {
            assert_eq!(parse_range(bad), None, "{bad}");
        }
    }
}
