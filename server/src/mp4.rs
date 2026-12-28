//! Writes the MP4 header that goes in front of an audio file to give it an exact timeline, and
//! finds the M4B/M4A files that need one.
//!
//! In some M4Bs the time stamps don't add up to the audio they contain. Firefox goes by the time
//! stamps, Chromium counts the audio it has played, so they drift apart while reporting the same
//! position. Our header gives every frame its real length, and a timeline translates between
//! that and the times the file (and so ABS, with its chapters and progress) uses.

/// One AAC frame, unless the file says it's the 960 variant
const AAC_FRAME: u32 = 1024;
/// Time stamps may be this far off before it's worth doing anything
const TOLERANCE: f64 = 0.03;
/// Firefox plays a hole in the time stamps as silence, Chromium skips it. Holes longer than this
/// are filled with silent frames, so that everyone hears the pause.
const MAX_GAP: f64 = 0.25;
const TIMELINE_STEP: f64 = 10.0;

use crate::splice::Insert;

/// What a header describes: frames of equal duration, somewhere in the file that follows it.
pub struct Track {
    pub sample_rate: u32,
    pub samples_per_frame: u32,
    pub frames: u32,
    /// Contents of the boxes of the same name
    pub stsd: Vec<u8>,
    pub stsc: Vec<u8>,
    pub stsz: Vec<u8>,
    /// Where each chunk is in the file, counting the inserts
    pub chunk_offsets: Vec<u64>,
    /// Silent frames to add. Chromium ignores frames that are further back in the file than the
    /// audio before them, so they have to be where they're played.
    pub inserts: Vec<Insert>,
}

pub fn b32(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

pub fn mp4_box(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let len = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut out = Vec::with_capacity(len);
    out.extend((len as u32).to_be_bytes());
    out.extend(kind);
    parts.iter().for_each(|p| out.extend(*p));
    out
}

impl Track {
    /// `None` if the file's index points outside of the file
    pub fn header(&self, file_len: u64) -> Option<Vec<u8>> {
        let file_len = file_len + self.inserts.iter().map(Insert::len).sum::<u64>();
        if self.chunk_offsets.iter().any(|&o| o > file_len) {
            return None;
        }
        // The offsets in the header depend on its length, which doesn't depend on the offsets
        let len = self.build(0, 0).len() as u64;
        Some(self.build(file_len, len))
    }

    /// All lengths are 64-bit: at 44.1 kHz, 32 bits only last for 27 hours
    fn build(&self, file_len: u64, shift: u64) -> Vec<u8> {
        let duration = u64::from(self.frames) * u64::from(self.samples_per_frame);
        let (high, low) = ((duration >> 32) as u32, duration as u32);
        const V1: u32 = 0x0100_0000;
        let rate = self.sample_rate;
        const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

        let mvhd = b32(&[&[V1, 0, 0, 0, 0, rate, high, low, 0x10000, 0x0100_0000, 0, 0][..], &MATRIX, &[0; 6], &[2]].concat());
        // Flags 7: enabled, in movie, in preview
        let tkhd = b32(&[&[V1 | 7, 0, 0, 0, 0, 1, 0, high, low, 0, 0, 0, 0x0100_0000][..], &MATRIX, &[0, 0]].concat());
        let mdhd = b32(&[V1, 0, 0, 0, 0, rate, high, low, 0x55c4_0000]); // language "und"
        let mut hdlr = b32(&[0, 0, u32::from_be_bytes(*b"soun"), 0, 0, 0]);
        hdlr.push(0);

        let offsets: Vec<u8> = self.chunk_offsets.iter().flat_map(|o| (o + shift).to_be_bytes()).collect();
        let stbl = mp4_box(b"stbl", &[
            &mp4_box(b"stsd", &[&self.stsd]),
            &mp4_box(b"stts", &[&b32(&[0, 1, self.frames, self.samples_per_frame])]),
            &mp4_box(b"stsc", &[&self.stsc]),
            &mp4_box(b"stsz", &[&self.stsz]),
            &mp4_box(b"co64", &[&b32(&[0, self.chunk_offsets.len() as u32]), &offsets]),
        ]);
        let dinf = mp4_box(b"dinf", &[&mp4_box(b"dref", &[&b32(&[0, 1]), &mp4_box(b"url ", &[&b32(&[1])])])]);
        let minf = mp4_box(b"minf", &[&mp4_box(b"smhd", &[&b32(&[0, 0])]), &dinf, &stbl]);
        let mdia = mp4_box(b"mdia", &[&mp4_box(b"mdhd", &[&mdhd]), &mp4_box(b"hdlr", &[&hdlr]), &minf]);
        let trak = mp4_box(b"trak", &[&mp4_box(b"tkhd", &[&tkhd]), &mdia]);

        let mut out = mp4_box(b"ftyp", &[b"M4A \0\0\x02\0M4A isomiso2"]);
        out.extend(mp4_box(b"moov", &[&mp4_box(b"mvhd", &[&mvhd]), &trak]));
        // The original file follows as the contents of this box
        out.extend(b32(&[1, u32::from_be_bytes(*b"mdat")]));
        out.extend((16 + file_len).to_be_bytes());
        out
    }
}

/// Points `[time according to the file, real time]` in seconds; straight lines in between.
pub type Timeline = Vec<[f64; 2]>;

/// Checks a file's `moov` contents. `None`: the time stamps are fine, or it's nothing we know.
pub fn repair(moov: &[u8]) -> Option<(Track, Timeline)> {
    let Audio { timescale, start, stbl } = audio(moov)?;
    let table = |kind: &[u8; 4]| find(stbl, &[kind]);

    let stsd = table(b"stsd")?;
    let Codec::Aac(Aac { sample_rate, samples_per_frame, channels }) = codec_of(stsd)? else { return None };
    let real_frame = f64::from(samples_per_frame) / f64::from(sample_rate);
    let stsz = table(b"stsz")?;
    let frames = be32(stsz, 8)?;
    let chunk_offsets = chunk_offsets(stbl)?;

    let mut timeline: Timeline = vec![[-start, 0.0]];
    // `played` counts the frames including the silent ones we add
    let (mut stamp, mut frame, mut played, mut worst) = (0u64, 0u64, 0u64, 0f64);
    // Frame number and how many silent ones go in front of it
    let mut pauses: Vec<(u64, u64)> = Vec::new();
    for entry in table(b"stts")?.get(8..)?.chunks_exact(8) {
        let count = u64::from(be32(entry, 0)?);
        let delta = u64::from(be32(entry, 4)?);
        let step = delta as f64 / timescale;
        // The last frame may be cut short
        let is_last = frame + count >= u64::from(frames);
        let is_gap = step - real_frame > MAX_GAP && !(is_last && count == 1);
        let mut left = count;
        while left > 0 {
            let n = if is_gap { 1 } else { left.min((TIMELINE_STEP / real_frame) as u64) };
            stamp = stamp.checked_add(n * delta)?;
            frame += n;
            played += n;
            left -= n;
            if is_gap && frame < u64::from(frames) {
                let missing = stamp as f64 / timescale - played as f64 * real_frame;
                let silent = (missing.min(step) / real_frame).max(0.0) as u64;
                if silent > 0 {
                    pauses.push((frame, silent));
                    played += silent;
                }
                // More silence than audio: nonsense, not a book
                if played > 2 * u64::from(frames) + 1000 {
                    return None;
                }
            }
            let point = [stamp as f64 / timescale - start, played as f64 * real_frame];
            if !(is_last && count == 1) {
                worst = worst.max((point[0] + start - point[1]).abs());
            }
            if point[0] - timeline.last()?[0] >= TIMELINE_STEP || (is_last && left == 0) {
                timeline.push(point);
            }
        }
    }
    if frame != u64::from(frames) || (worst <= TOLERANCE && pauses.is_empty()) {
        return None;
    }
    let mut track = Track {
        sample_rate,
        samples_per_frame,
        frames,
        stsd: stsd.to_vec(),
        stsc: table(b"stsc")?.to_vec(),
        stsz: stsz.to_vec(),
        chunk_offsets,
        inserts: Vec::new(),
    };
    if !pauses.is_empty() {
        add_silence(&mut track, &pauses, channels)?;
    }
    Some((track, simplify(timeline)))
}

/// Contents of the `moov` box of a header we made
pub fn moov(header: &[u8]) -> Option<&[u8]> {
    find(header, &[b"moov"])
}

/// The audio track of a file
struct Audio<'a> {
    timescale: f64,
    /// The file's own times start after the encoder's run-in, if it says so (in seconds)
    start: f64,
    stbl: &'a [u8],
}

fn audio(moov: &[u8]) -> Option<Audio<'_>> {
    let trak = boxes(moov)
        .filter(|(kind, _)| kind == b"trak")
        .map(|(_, trak)| trak)
        .find(|trak| find(trak, &[b"mdia", b"hdlr"]).is_some_and(|h| h.get(8..12) == Some(b"soun")))?;
    let mdhd = find(trak, &[b"mdia", b"mdhd"])?;
    let timescale = f64::from(be32(mdhd, if *mdhd.first()? == 1 { 20 } else { 12 })?);
    let start = find(trak, &[b"edts", b"elst"]).map_or(0.0, |t| edit_start(t) / timescale);
    (timescale > 0.0).then_some(Audio { timescale, start, stbl: find(trak, &[b"mdia", b"minf", b"stbl"])? })
}

fn chunk_offsets(stbl: &[u8]) -> Option<Vec<u64>> {
    Some(match (find(stbl, &[b"stco"]), find(stbl, &[b"co64"])) {
        (Some(t), _) => t.get(8..)?.chunks_exact(4).map(|c| u64::from(u32::from_be_bytes(c.try_into().unwrap()))).collect(),
        (_, Some(t)) => t.get(8..)?.chunks_exact(8).map(|c| u64::from_be_bytes(c.try_into().unwrap())).collect(),
        _ => return None,
    })
}

/// First chunk (from 1) and frames per chunk, valid until the next entry
fn chunk_runs(stsc: &[u8]) -> Option<Vec<(usize, u32)>> {
    stsc.get(8..)?.chunks_exact(12).map(|e| Some((be32(e, 0)? as usize, be32(e, 4)?))).collect()
}

fn frame_size(stsz: &[u8], frame: u64) -> Option<u32> {
    match be32(stsz, 4)? {
        0 => be32(stsz, 12 + 4 * frame as usize),
        same => Some(same),
    }
}

/// How the audio in a file is encoded, if that's something we know
pub fn codec(moov: &[u8]) -> Option<Codec> {
    codec_of(find(audio(moov)?.stbl, &[b"stsd"])?)
}

pub struct Frame {
    /// In seconds, according to the file
    pub time: f64,
    pub offset: u64,
    pub size: u32,
}

/// The audio frames that start in this part of the file's time
pub fn frames_between(moov: &[u8], from: f64, to: f64) -> Option<Vec<Frame>> {
    let Audio { timescale, start, stbl } = audio(moov)?;
    let mut times = Vec::new();
    let (mut stamp, mut frame, mut first) = (0u64, 0u64, 0u64);
    'all: for entry in find(stbl, &[b"stts"])?.get(8..)?.chunks_exact(8) {
        let (count, delta) = (u64::from(be32(entry, 0)?), u64::from(be32(entry, 4)?));
        let end = stamp.checked_add(count.checked_mul(delta)?)?;
        if end as f64 / timescale - start <= from {
            (stamp, frame) = (end, frame + count);
            continue;
        }
        for _ in 0..count {
            let time = stamp as f64 / timescale - start;
            if time >= to || times.len() > 100_000 {
                break 'all;
            }
            if time >= from {
                if times.is_empty() {
                    first = frame;
                }
                times.push(time);
            }
            stamp += delta;
            frame += 1;
        }
    }

    let stsz = find(stbl, &[b"stsz"])?;
    let runs = chunk_runs(find(stbl, &[b"stsc"])?)?;
    let last = first + times.len() as u64;
    let mut found = Vec::with_capacity(times.len());
    let (mut frame, mut run) = (0u64, 0);
    for (i, mut offset) in chunk_offsets(stbl)?.into_iter().enumerate() {
        while runs.get(run + 1).is_some_and(|r| r.0 <= i + 1) {
            run += 1;
        }
        let end = frame + u64::from(runs.get(run)?.1);
        if end > first {
            for f in frame..end.min(last) {
                let size = frame_size(stsz, f)?;
                if f >= first {
                    found.push(Frame { time: times[(f - first) as usize], offset, size });
                }
                offset = offset.checked_add(u64::from(size))?;
            }
        }
        frame = end;
        if frame >= last {
            break;
        }
    }
    Some(found)
}

/// Puts silent frames in front of the given ones, by splitting the chunks they're in
fn add_silence(track: &mut Track, pauses: &[(u64, u64)], channels: u32) -> Option<()> {
    let silent: &'static [u8] = match channels {
        1 => &[0x00, 0xc8, 0x00, 0x80, 0x23, 0x80],
        2 => &[0x21, 0x00, 0x49, 0x90, 0x02, 0x19, 0x00, 0x23, 0x80],
        _ => return None,
    };
    let size = |frame: u64| frame_size(&track.stsz, frame);
    let runs = chunk_runs(&track.stsc)?;

    let mut pauses = pauses.iter().copied().peekable();
    let mut sizes = Vec::new();
    let mut chunks: Vec<(u64, u32)> = Vec::new();
    let mut inserts: Vec<Insert> = Vec::new();
    let (mut frame, mut run, mut shift, mut end) = (0u64, 0, 0u64, 0u64);
    for (i, &offset) in track.chunk_offsets.iter().enumerate() {
        while runs.get(run + 1).is_some_and(|r| r.0 <= i + 1) {
            run += 1;
        }
        if offset < end {
            return None; // not in the order it's played
        }
        // Start of the chunk we're building, and of the next frame
        let mut at = offset;
        end = offset;
        let mut count = 0;
        for _ in 0..runs.get(run)?.1 {
            if let Some((_, n)) = pauses.next_if(|p| p.0 == frame) {
                if count > 0 {
                    chunks.push((at + shift, count));
                    count = 0;
                }
                at = end;
                chunks.push((at + shift, n as u32));
                sizes.extend(std::iter::repeat(silent.len() as u32).take(n as usize));
                let insert = Insert { at, unit: silent, count: n };
                shift += insert.len();
                inserts.push(insert);
            }
            sizes.push(size(frame)?);
            end += u64::from(size(frame)?);
            count += 1;
            frame += 1;
        }
        if count > 0 {
            chunks.push((at + shift, count));
        }
    }
    if frame != u64::from(track.frames) {
        return None;
    }
    track.frames = u32::try_from(sizes.len()).ok()?;
    track.stsz = sizes_table(&sizes);
    track.stsc = chunk_table(chunks.iter().map(|c| c.1));
    track.chunk_offsets = chunks.iter().map(|c| c.0).collect();
    track.inserts = inserts;
    Some(())
}

/// Contents of `stsz`: the size of every frame
pub fn sizes_table(sizes: &[u32]) -> Vec<u8> {
    [b32(&[0, 0, sizes.len() as u32]), b32(sizes)].concat()
}

/// Contents of `stsc`: the number of frames in every chunk
pub fn chunk_table(counts: impl Iterator<Item = u32>) -> Vec<u8> {
    let mut runs = Vec::new();
    let mut last = 0;
    for (i, count) in counts.enumerate() {
        if count != last {
            runs.extend([i as u32 + 1, count, 1]);
            last = count;
        }
    }
    [b32(&[0, runs.len() as u32 / 3]), b32(&runs)].concat()
}

/// Leaves out points that are on the line between their neighbours anyway
fn simplify(points: Timeline) -> Timeline {
    let mut kept: Timeline = Vec::new();
    for (i, &p) in points.iter().enumerate() {
        let needed = match (kept.last(), points.get(i + 1)) {
            (Some(a), Some(b)) => {
                let on_line = a[1] + (b[1] - a[1]) * (p[0] - a[0]) / (b[0] - a[0]);
                (on_line - p[1]).abs() > 0.002
            }
            _ => true,
        };
        if needed {
            kept.push(p);
        }
    }
    kept
}

/// Type and contents of the boxes in `data`
fn boxes(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let len = be32(rest, 0)? as usize;
        let kind = rest.get(4..8)?.try_into().ok()?;
        let content = rest.get(8..len)?;
        rest = &rest[len..];
        Some((kind, content))
    })
}

fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |d, kind| boxes(d).find(|(k, _)| k == *kind).map(|(_, c)| c))
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Start of the first real edit (entries with -1 are leading silence)
fn edit_start(elst: &[u8]) -> f64 {
    let wide = elst.first() == Some(&1);
    let (size, at) = if wide { (20, 8) } else { (12, 4) };
    elst.get(8..)
        .into_iter()
        .flat_map(|entries| entries.chunks_exact(size))
        .map(|e| match wide {
            true => i64::from_be_bytes(e[at..at + 8].try_into().unwrap()),
            false => i64::from(i32::from_be_bytes(e[at..at + 4].try_into().unwrap())),
        })
        .find(|&start| start >= 0)
        .unwrap_or(0) as f64
}

const RATES: [u32; 13] =
    [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000, 7_350];

pub enum Codec {
    /// LC, or the LC part of HE
    Aac(Aac),
    Mp3,
}

pub struct Aac {
    pub sample_rate: u32,
    pub samples_per_frame: u32,
    pub channels: u32,
}

impl Aac {
    /// Decoder configuration for just the LC part
    pub fn config(&self) -> Option<[u8; 2]> {
        let rate = RATES.iter().position(|&r| r == self.sample_rate)? as u16;
        Some((2 << 11 | rate << 7 | (self.channels as u16) << 3).to_be_bytes())
    }
}

/// How the audio is encoded, from the decoder configuration
fn codec_of(stsd: &[u8]) -> Option<Codec> {
    let at = stsd.windows(4).position(|w| w == b"esds")? + 8;
    let (es, _) = descriptor(stsd.get(at..)?, 3)?;
    // ID and flags; the optional fields they announce aren't used in files
    let (decoder, _) = descriptor(es.get(3..).filter(|_| es[2] & 0xe0 == 0)?, 4)?;
    match decoder.first()? {
        0x40 => {}
        0x69 | 0x6b => return Some(Codec::Mp3),
        _ => return None,
    }
    let (config, _) = descriptor(decoder.get(13..)?, 5)?;

    let mut bits = config.iter().flat_map(|b| (0..8).rev().map(move |i| u32::from(b >> i & 1)));
    let mut read = |n: usize| (0..n).try_fold(0, |v, _| Some(v << 1 | bits.next()?));
    let mut object = read(5)?;
    let rate = match read(4)? {
        15 => read(24)?,
        i => *RATES.get(i as usize)?,
    };
    let channels = read(4)?;
    if object == 5 || object == 29 {
        if read(4)? == 15 {
            read(24)?;
        }
        object = read(5)?;
    }
    let short = read(1)? == 1;
    let samples_per_frame = if short { 960 } else { AAC_FRAME };
    (object == 2 && rate > 0).then_some(Codec::Aac(Aac { sample_rate: rate, samples_per_frame, channels }))
}

/// Contents of an MPEG-4 descriptor, and what follows it
fn descriptor(data: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    if *data.first()? != tag {
        return None;
    }
    let mut len = 0;
    for i in 1..5 {
        let b = *data.get(i)?;
        len = len << 7 | usize::from(b & 0x7f);
        if b & 0x80 == 0 {
            let rest = &data[i + 1..];
            // Some writers get the length of the outer ones wrong
            return Some(rest.split_at(len.min(rest.len())));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `moov` contents of an AAC file with these `stts` entries
    fn moov(config: &[u8], timescale: u32, stts: &[[u32; 2]], edit: Option<u32>) -> Vec<u8> {
        let frames = stts.iter().map(|e| e[0]).sum();
        let mut esds = b32(&[0]);
        // Long form lengths, as many writers use
        esds.extend([3, 0x80, 0x80, 0x80, 25 + config.len() as u8, 0, 1, 0, 4, 15 + config.len() as u8, 0x40]);
        esds.extend([0; 12]);
        esds.extend([5, config.len() as u8]);
        esds.extend(config);
        let mp4a = mp4_box(b"mp4a", &[&[0; 28], &mp4_box(b"esds", &[&esds])]);
        let table: Vec<u32> = [0, stts.len() as u32].into_iter().chain(stts.iter().flatten().copied()).collect();
        let stbl = mp4_box(b"stbl", &[
            &mp4_box(b"stsd", &[&b32(&[0, 1]), &mp4a]),
            &mp4_box(b"stts", &[&b32(&table)]),
            &mp4_box(b"stsc", &[&b32(&[0, 1, 1, frames, 1])]),
            &mp4_box(b"stsz", &[&b32(&[0, 100, frames])]),
            &mp4_box(b"stco", &[&b32(&[0, 1, 48])]),
        ]);
        let mdhd = mp4_box(b"mdhd", &[&b32(&[0, 0, 0, timescale, 0, 0])]);
        let hdlr = mp4_box(b"hdlr", &[&b32(&[0, 0]), b"soun", &[0; 13]]);
        let mdia = mp4_box(b"mdia", &[&mdhd, &hdlr, &mp4_box(b"minf", &[&stbl])]);
        let edts = edit.map(|e| mp4_box(b"edts", &[&mp4_box(b"elst", &[&b32(&[0, 1, 0, e, 0x10000])])]));
        let text = mp4_box(b"trak", &[&mp4_box(b"mdia", &[&mp4_box(b"hdlr", &[&b32(&[0, 0]), b"text"])])]);
        [text, mp4_box(b"trak", &[&edts.unwrap_or_default(), &mdia])].concat()
    }

    const LC_44100: [u8; 2] = [0x12, 0x10];

    #[test]
    fn leaves_files_with_correct_time_stamps_alone() {
        assert!(repair(&moov(&LC_44100, 44_100, &[[50_000, 1024], [1, 300]], Some(1024))).is_none());
        // Rounded to milliseconds, but right on average
        let stamp = |frame: u32| (f64::from(frame) * 1024.0 / 44.1).round() as u32;
        let rounded: Vec<_> = (0..50_000).map(|i| [1, stamp(i + 1) - stamp(i)]).collect();
        assert!(repair(&moov(&LC_44100, 1000, &rounded, None)).is_none());
        // HE-AAC: 22.05 kHz frames on a 44.1 kHz scale
        assert!(repair(&moov(&[0x2b, 0x92, 0x08, 0x00], 44_100, &[[50_000, 2048]], None)).is_none());
    }

    #[test]
    fn repairs_time_stamps_that_run_off() {
        // 0.1% too slow, starting after 1024 samples
        let (track, timeline) = repair(&moov(&LC_44100, 44_100, &[[43_000, 1025]], Some(1025))).unwrap();
        assert_eq!((track.sample_rate, track.samples_per_frame, track.frames), (44_100, 1024, 43_000));
        assert_eq!(timeline.len(), 2, "one straight line");
        let real = 43_000.0 * 1024.0 / 44_100.0;
        assert!((timeline[0][0] + 1025.0 / 44_100.0).abs() < 1e-9 && timeline[0][1] == 0.0);
        assert!((timeline[1][0] - (real * 1025.0 / 1024.0 - 1025.0 / 44_100.0)).abs() < 1e-6);
        assert!((timeline[1][1] - real).abs() < 1e-6);

        let header = track.header(5_000_000).unwrap();
        let moov = find(&header, &[b"moov"]).unwrap();
        // Our own header has correct time stamps
        assert!(repair(moov).is_none());
        let co64 = find(moov, &[b"trak", b"mdia", b"minf", b"stbl", b"co64"]).unwrap();
        assert_eq!(co64[8..], (48 + header.len() as u64).to_be_bytes());
        assert_eq!(header[header.len() - 8..], 5_000_016u64.to_be_bytes());
    }

    #[test]
    fn handles_books_of_any_length() {
        // 60 hours, 6 GB
        let (track, timeline) = repair(&moov(&LC_44100, 44_100, &[[9_300_000, 1025]], None)).unwrap();
        assert!(timeline[1][1] > 59.0 * 3600.0);
        let header = track.header(6_000_000_000).unwrap();
        let mdhd = find(&header, &[b"moov", b"trak", b"mdia", b"mdhd"]).unwrap();
        assert_eq!(mdhd[24..32], (9_300_000u64 * 1024).to_be_bytes());
        assert_eq!(header[header.len() - 8..], 6_000_000_016u64.to_be_bytes());
    }

    #[test]
    fn follows_small_gaps_and_fills_long_ones() {
        let joined: Vec<_> = (0..20).flat_map(|_| [[2000, 1024], [1, 1024 + 2205]]).collect();
        let (_, timeline) = repair(&moov(&LC_44100, 44_100, &joined, None)).unwrap();
        let last = timeline.last().unwrap();
        assert!((last[0] - last[1] - 1.0).abs() < 1e-6, "20 gaps of 50 ms: {last:?}");
        assert!(timeline.windows(2).all(|w| w[1][0] > w[0][0] && w[1][1] > w[0][1]));

        // 2 s from the start of frame 899 to that of 900: 85 silent frames fit in between
        let (track, timeline) = repair(&moov(&LC_44100, 44_100, &[[899, 1024], [1, 88_200], [900, 1024]], None)).unwrap();
        assert_eq!(track.frames, 1800 + 85);
        assert!(timeline.iter().all(|p| (p[0] - p[1]).abs() < 0.024), "{timeline:?}");
        // The frames were all in one chunk, 100 bytes each, from 48
        assert_eq!(track.chunk_offsets, [48, 90_048, 90_048 + 85 * 9]);
        assert_eq!((track.inserts[0].at, track.inserts[0].count, track.inserts.len()), (90_048, 85, 1));
        assert_eq!(track.stsc, b32(&[0, 3, 1, 900, 1, 2, 85, 1, 3, 900, 1]));
        assert_eq!(be32(&track.stsz, 12 + 4 * 899), Some(100));
        assert_eq!(be32(&track.stsz, 12 + 4 * 900), Some(9));
        assert_eq!(be32(&track.stsz, 12 + 4 * 985), Some(100));
        let header = track.header(1_000_000).unwrap();
        assert_eq!(header[header.len() - 8..], (1_000_016u64 + 85 * 9).to_be_bytes());
    }

    #[test]
    fn finds_the_frames_of_a_moment() {
        // Frames of 100 bytes in one chunk from 48; time starts at the second one
        let file = moov(&LC_44100, 44_100, &[[500, 1024], [500, 1024]], Some(1024));
        let len = 1024.0 / 44_100.0;
        let found = frames_between(&file, 498.5 * len, 501.5 * len).unwrap();
        let frames: Vec<_> = found.iter().map(|f| ((f.time / len).round() as u32, f.offset, f.size)).collect();
        assert_eq!(frames, [(499, 50_048, 100), (500, 50_148, 100), (501, 50_248, 100)]);
        assert!(frames_between(&file, 1e6, 2e6).unwrap().is_empty());
    }

    #[test]
    fn survives_nonsense() {
        let good = moov(&LC_44100, 44_100, &[[43_000, 1025]], Some(0));
        for cut in 0..good.len() {
            repair(&good[..cut]);
            let mut broken = good.clone();
            broken[cut] ^= 0xff;
            repair(&broken);
            frames_between(&broken, 1.0, 5.0);
        }
    }
}
