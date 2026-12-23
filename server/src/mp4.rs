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
/// A bigger hole is meant to be silence, which leaving out would make everyone skip
const MAX_GAP: f64 = 0.25;
const TIMELINE_STEP: f64 = 10.0;

/// What a header describes: frames of equal duration, somewhere in the file that follows it.
pub struct Track {
    pub sample_rate: u32,
    pub samples_per_frame: u32,
    pub frames: u32,
    /// Contents of the boxes of the same name
    pub stsd: Vec<u8>,
    pub stsc: Vec<u8>,
    pub stsz: Vec<u8>,
    pub chunk_offsets: Vec<u64>,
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
    /// `None` if the file is too big for the 32-bit fields we use
    pub fn header(&self, file_len: u64) -> Option<Vec<u8>> {
        let duration = u32::try_from(u64::from(self.frames) * u64::from(self.samples_per_frame)).ok()?;
        // The offsets in the header depend on its length, which doesn't depend on the offsets
        let len = self.build(duration, 0, 0).len() as u64;
        let total = u32::try_from(file_len + len).ok()?;
        if self.chunk_offsets.iter().any(|&o| o > file_len) {
            return None;
        }
        Some(self.build(duration, total - len as u32, len))
    }

    fn build(&self, duration: u32, file_len: u32, shift: u64) -> Vec<u8> {
        let rate = self.sample_rate;
        const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

        let mvhd = b32(&[&[0, 0, 0, rate, duration, 0x10000, 0x0100_0000, 0, 0][..], &MATRIX, &[0; 6], &[2]].concat());
        // Flags 7: enabled, in movie, in preview
        let tkhd = b32(&[&[7, 0, 0, 1, 0, duration, 0, 0, 0, 0x0100_0000][..], &MATRIX, &[0, 0]].concat());
        let mdhd = b32(&[0, 0, 0, rate, duration, 0x55c4_0000]); // language "und"
        let mut hdlr = b32(&[0, 0, u32::from_be_bytes(*b"soun"), 0, 0, 0]);
        hdlr.push(0);

        let offsets: Vec<u32> = self.chunk_offsets.iter().map(|&o| (o + shift) as u32).collect();
        let stbl = mp4_box(b"stbl", &[
            &mp4_box(b"stsd", &[&self.stsd]),
            &mp4_box(b"stts", &[&b32(&[0, 1, self.frames, self.samples_per_frame])]),
            &mp4_box(b"stsc", &[&self.stsc]),
            &mp4_box(b"stsz", &[&self.stsz]),
            &mp4_box(b"stco", &[&b32(&[0, offsets.len() as u32]), &b32(&offsets)]),
        ]);
        let dinf = mp4_box(b"dinf", &[&mp4_box(b"dref", &[&b32(&[0, 1]), &mp4_box(b"url ", &[&b32(&[1])])])]);
        let minf = mp4_box(b"minf", &[&mp4_box(b"smhd", &[&b32(&[0, 0])]), &dinf, &stbl]);
        let mdia = mp4_box(b"mdia", &[&mp4_box(b"mdhd", &[&mdhd]), &mp4_box(b"hdlr", &[&hdlr]), &minf]);
        let trak = mp4_box(b"trak", &[&mp4_box(b"tkhd", &[&tkhd]), &mdia]);

        let mut out = mp4_box(b"ftyp", &[b"M4A \0\0\x02\0M4A isomiso2"]);
        out.extend(mp4_box(b"moov", &[&mp4_box(b"mvhd", &[&mvhd]), &trak]));
        // The original file follows as the contents of this box
        out.extend((file_len + 8).to_be_bytes());
        out.extend(b"mdat");
        out
    }
}

/// Points `[time according to the file, real time]` in seconds; straight lines in between.
pub type Timeline = Vec<[f64; 2]>;

/// Checks a file's `moov` contents. `None`: the time stamps are fine, or it's nothing we know.
pub fn repair(moov: &[u8]) -> Option<(Track, Timeline)> {
    let trak = boxes(moov)
        .filter(|(kind, _)| kind == b"trak")
        .map(|(_, trak)| trak)
        .find(|trak| find(trak, &[b"mdia", b"hdlr"]).is_some_and(|h| h.get(8..12) == Some(b"soun")))?;
    let mdhd = find(trak, &[b"mdia", b"mdhd"])?;
    let timescale = f64::from(be32(mdhd, if *mdhd.first()? == 1 { 20 } else { 12 })?);
    let stbl = find(trak, &[b"mdia", b"minf", b"stbl"])?;
    let table = |kind: &[u8; 4]| find(stbl, &[kind]);

    let stsd = table(b"stsd")?;
    let (sample_rate, samples_per_frame) = aac_frame(stsd)?;
    let real_frame = f64::from(samples_per_frame) / f64::from(sample_rate);
    let stsz = table(b"stsz")?;
    let frames = be32(stsz, 8)?;
    let chunk_offsets: Vec<u64> = match (table(b"stco"), table(b"co64")) {
        (Some(t), _) => t.get(8..)?.chunks_exact(4).map(|c| u64::from(u32::from_be_bytes(c.try_into().unwrap()))).collect(),
        (_, Some(t)) => t.get(8..)?.chunks_exact(8).map(|c| u64::from_be_bytes(c.try_into().unwrap())).collect(),
        _ => return None,
    };

    // The file's own times start after the encoder's run-in, if it says so
    let start = find(trak, &[b"edts", b"elst"]).map_or(0.0, |t| edit_start(t) / timescale);

    let mut timeline: Timeline = vec![[-start, 0.0]];
    let (mut stamp, mut frame, mut worst) = (0u64, 0u64, 0f64);
    for entry in table(b"stts")?.get(8..)?.chunks_exact(8) {
        let count = u64::from(be32(entry, 0)?);
        let delta = u64::from(be32(entry, 4)?);
        let step = delta as f64 / timescale;
        // The last frame may be cut short
        let is_last = frame + count >= u64::from(frames);
        if step - real_frame > MAX_GAP && !(is_last && count == 1) {
            return None;
        }
        let mut left = count;
        while left > 0 {
            let n = left.min((TIMELINE_STEP / real_frame) as u64);
            stamp += n * delta;
            frame += n;
            left -= n;
            let point = [stamp as f64 / timescale - start, frame as f64 * real_frame];
            if !(is_last && count == 1) {
                worst = worst.max((point[0] + start - point[1]).abs());
            }
            if point[0] - timeline.last()?[0] >= TIMELINE_STEP || (is_last && left == 0) {
                timeline.push(point);
            }
        }
    }
    if frame != u64::from(frames) || worst <= TOLERANCE {
        return None;
    }
    let track = Track {
        sample_rate,
        samples_per_frame,
        frames,
        stsd: stsd.to_vec(),
        stsc: table(b"stsc")?.to_vec(),
        stsz: stsz.to_vec(),
        chunk_offsets,
    };
    Some((track, simplify(timeline)))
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

/// Sample rate and samples per frame as encoded, from the decoder configuration. `None` unless
/// it's AAC (LC or HE, where the rate is that of the LC part).
fn aac_frame(stsd: &[u8]) -> Option<(u32, u32)> {
    const RATES: [u32; 13] =
        [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000, 7_350];
    let at = stsd.windows(4).position(|w| w == b"esds")? + 8;
    let (es, _) = descriptor(stsd.get(at..)?, 3)?;
    // ID and flags; the optional fields they announce aren't used in files
    let (decoder, _) = descriptor(es.get(3..).filter(|_| es[2] & 0xe0 == 0)?, 4)?;
    if decoder.first() != Some(&0x40) {
        return None;
    }
    let (config, _) = descriptor(decoder.get(13..)?, 5)?;

    let mut bits = config.iter().flat_map(|b| (0..8).rev().map(move |i| u32::from(b >> i & 1)));
    let mut read = |n: usize| (0..n).try_fold(0, |v, _| Some(v << 1 | bits.next()?));
    let mut object = read(5)?;
    let rate = match read(4)? {
        15 => read(24)?,
        i => *RATES.get(i as usize)?,
    };
    read(4)?; // channels
    if object == 5 || object == 29 {
        if read(4)? == 15 {
            read(24)?;
        }
        object = read(5)?;
    }
    let short = read(1)? == 1;
    (object == 2 && rate > 0).then_some((rate, if short { 960 } else { AAC_FRAME }))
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
        let stco = find(moov, &[b"trak", b"mdia", b"minf", b"stbl", b"stco"]).unwrap();
        assert_eq!(be32(stco, 8), Some(48 + header.len() as u32));
        assert_eq!(be32(&header, header.len() - 8), Some(5_000_008));
    }

    #[test]
    fn follows_small_gaps_but_leaves_real_silence() {
        let joined: Vec<_> = (0..20).flat_map(|_| [[2000, 1024], [1, 1024 + 2205]]).collect();
        let (_, timeline) = repair(&moov(&LC_44100, 44_100, &joined, None)).unwrap();
        let last = timeline.last().unwrap();
        assert!((last[0] - last[1] - 1.0).abs() < 1e-6, "20 gaps of 50 ms: {last:?}");
        assert!(timeline.windows(2).all(|w| w[1][0] > w[0][0] && w[1][1] > w[0][1]));
        assert!(repair(&moov(&LC_44100, 44_100, &[[900, 1024], [1, 88_200], [900, 1024]], None)).is_none());
    }

    #[test]
    fn survives_nonsense() {
        let good = moov(&LC_44100, 44_100, &[[43_000, 1025]], Some(0));
        for cut in 0..good.len() {
            repair(&good[..cut]);
            let mut broken = good.clone();
            broken[cut] ^= 0xff;
            repair(&broken);
        }
    }
}
