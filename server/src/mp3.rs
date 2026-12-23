//! Gives a variable-bitrate MP3 an exact time index.
//!
//! An MP3 has no such index, so browsers estimate where to land when they seek, each in its own
//! way: two of them can both report 25:00 and be seconds apart. An MP4 lists every frame. So we
//! find the frames once, and describe them in an MP4 header that goes in front of the untouched
//! MP3 file; the audio itself is neither copied nor re-encoded.

const FRAMES_PER_CHUNK: u32 = 40; // about a second
const HEADER: usize = 4;
/// Enough of the first frame to recognise the info frame that encoders put there
const INFO_PEEK: usize = 64;

#[derive(Clone, Copy)]
struct Frame {
    len: usize,
    samples: u32,
    sample_rate: u32,
    channels: u16,
}

fn parse_header(h: &[u8]) -> Option<Frame> {
    const V1: [u32; 14] = [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const V2: [u32; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    if h[0] != 0xff || h[1] & 0xe6 != 0xe2 {
        return None; // no sync word, or not layer III
    }
    let divisor = match (h[1] >> 3) & 3 {
        3 => 1,             // MPEG 1
        2 => 2,             // MPEG 2
        0 => 4,             // MPEG 2.5
        _ => return None,
    };
    let sample_rate = [44_100, 48_000, 32_000].get(usize::from(h[2] >> 2 & 3))? / divisor;
    let rates = if divisor == 1 { V1 } else { V2 };
    let bitrate = rates.get(usize::from(h[2] >> 4).checked_sub(1)?)? * 1000;
    let samples = if divisor == 1 { 1152 } else { 576 };
    let padding = u32::from(h[2] >> 1 & 1);
    Some(Frame {
        len: (samples / 8 * bitrate / sample_rate + padding) as usize,
        samples,
        sample_rate,
        channels: if h[3] >> 6 == 3 { 1 } else { 2 },
    })
}

/// Finds the frames of an MP3 that is fed to it piece by piece.
#[derive(Default)]
pub struct Scanner {
    buf: Vec<u8>,
    /// File offset of `buf[0]`
    base: u64,
    /// File offset to continue at; may lie beyond `buf` when skipping a tag
    pos: u64,
    in_sync: bool,
    first: Option<Frame>,
    sizes: Vec<u16>,
    /// File offset and frame count of each run of adjacent frames
    chunks: Vec<(u64, u32)>,
    chunk_end: u64,
    garbage: u64,
}

impl Scanner {
    pub fn feed(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
        self.scan(false);
        let done = (self.pos - self.base).min(self.buf.len() as u64);
        self.buf.drain(..done as usize);
        self.base += done;
    }

    fn scan(&mut self, at_end: bool) {
        loop {
            let start = self.pos - self.base;
            if start + 10 > self.buf.len() as u64 {
                return;
            }
            let rest = &self.buf[start as usize..];
            if rest.starts_with(b"ID3") {
                let size = rest[6..10].iter().fold(0u64, |n, b| n << 7 | u64::from(b & 0x7f));
                self.pos += 10 + size;
                self.in_sync = false;
                continue;
            }
            let expected = |f: &Frame| self.first.map_or(true, |a| a.sample_rate == f.sample_rate);
            let Some(frame) = parse_header(rest).filter(expected) else {
                self.lost();
                continue;
            };
            if rest.len() < frame.len {
                return; // wait for the rest; at the end of the file: a cut-off frame
            }
            // Audio data can look like a header, so after a gap the next one has to fit as well
            if !self.in_sync {
                match rest.get(frame.len..frame.len + HEADER) {
                    Some(next) if parse_header(next).filter(expected).is_none() => {
                        self.lost();
                        continue;
                    }
                    None if !at_end => return,
                    _ => {}
                }
            }
            self.in_sync = true;
            let peek = &rest[..frame.len.min(INFO_PEEK)];
            let is_info = self.first.is_none()
                && [b"Xing", b"Info", b"VBRI"].iter().any(|t| peek.windows(4).any(|w| w == *t));
            self.first.get_or_insert(frame);
            if !is_info {
                self.add(frame.len);
            }
            self.pos += frame.len as u64;
        }
    }

    fn lost(&mut self) {
        self.in_sync = false;
        self.garbage += 1;
        self.pos += 1;
    }

    fn add(&mut self, len: usize) {
        match self.chunks.last_mut() {
            Some((_, count)) if self.chunk_end == self.pos && *count < FRAMES_PER_CHUNK => *count += 1,
            _ => self.chunks.push((self.pos, 1)),
        }
        self.sizes.push(len as u16);
        self.chunk_end = self.pos + len as u64;
    }

    /// The MP4 header to put in front of the file, or `None` if this isn't an MP3 we can index.
    pub fn finish(mut self) -> Option<Vec<u8>> {
        self.scan(true);
        let first = self.first?;
        let file_len = self.base + self.buf.len() as u64;
        let duration = self.sizes.len() as u64 * u64::from(first.samples);
        let fits = |n: u64| u32::try_from(n).is_ok();
        if self.sizes.is_empty()
            || self.garbage > file_len / 10
            || !fits(duration)
            || !fits(file_len + 6 * self.sizes.len() as u64 + 4096)
        {
            return None;
        }
        // The offsets in the header depend on its length, which doesn't depend on the offsets
        let len = self.header(first, duration as u32, file_len as u32, 0).len() as u32;
        Some(self.header(first, duration as u32, file_len as u32, len))
    }

    fn header(&self, first: Frame, duration: u32, file_len: u32, shift: u32) -> Vec<u8> {
        let rate = first.sample_rate;
        const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];
        let b32 = |values: &[u32]| values.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>();

        let mvhd = b32(&[&[0, 0, 0, rate, duration, 0x10000, 0x0100_0000, 0, 0][..], &MATRIX, &[0; 6], &[2]].concat());
        // Flags 7: enabled, in movie, in preview
        let tkhd = b32(&[&[7, 0, 0, 1, 0, duration, 0, 0, 0, 0x0100_0000][..], &MATRIX, &[0, 0]].concat());
        let mdhd = b32(&[0, 0, 0, rate, duration, 0x55c4_0000]); // language "und"
        let mut hdlr = b32(&[0, 0, u32::from_be_bytes(*b"soun"), 0, 0, 0]);
        hdlr.push(0);

        // MPEG-4 calls it 0x6b for MPEG 1 sample rates and 0x69 for the lower ones
        let object_type = if first.samples == 1152 { 0x6b } else { 0x69 };
        let mut esds = b32(&[0]);
        esds.extend([3, 21, 0, 1, 0, 4, 13, object_type, 0x15, 0, 0, 0]);
        esds.extend([0; 8]); // bitrates: unknown
        esds.extend([6, 1, 2]);
        let mut mp4a = b32(&[0, 1, 0, 0]);
        mp4a.extend(first.channels.to_be_bytes());
        mp4a.extend([0, 16, 0, 0, 0, 0]);
        mp4a.extend((rate << 16).to_be_bytes());
        mp4a.extend(mp4_box(b"esds", &[&esds]));

        let frames = self.sizes.len() as u32;
        let mut stsc = Vec::new();
        let mut last = 0;
        for (i, &(_, count)) in self.chunks.iter().enumerate() {
            if count != last {
                stsc.extend([i as u32 + 1, count, 1]);
                last = count;
            }
        }
        let offsets: Vec<u32> = self.chunks.iter().map(|&(at, _)| at as u32 + shift).collect();
        let sizes: Vec<u32> = self.sizes.iter().map(|&s| u32::from(s)).collect();
        let stbl = mp4_box(b"stbl", &[
            &mp4_box(b"stsd", &[&b32(&[0, 1]), &mp4_box(b"mp4a", &[&mp4a])]),
            &mp4_box(b"stts", &[&b32(&[0, 1, frames, first.samples])]),
            &mp4_box(b"stsc", &[&b32(&[0, stsc.len() as u32 / 3]), &b32(&stsc)]),
            &mp4_box(b"stsz", &[&b32(&[0, 0, frames]), &b32(&sizes)]),
            &mp4_box(b"stco", &[&b32(&[0, offsets.len() as u32]), &b32(&offsets)]),
        ]);
        let dinf = mp4_box(b"dinf", &[&mp4_box(b"dref", &[&b32(&[0, 1]), &mp4_box(b"url ", &[&b32(&[1])])])]);
        let minf = mp4_box(b"minf", &[&mp4_box(b"smhd", &[&b32(&[0, 0])]), &dinf, &stbl]);
        let mdia = mp4_box(b"mdia", &[&mp4_box(b"mdhd", &[&mdhd]), &mp4_box(b"hdlr", &[&hdlr]), &minf]);
        let trak = mp4_box(b"trak", &[&mp4_box(b"tkhd", &[&tkhd]), &mdia]);

        let mut out = mp4_box(b"ftyp", &[b"M4A \0\0\x02\0M4A isomiso2"]);
        out.extend(mp4_box(b"moov", &[&mp4_box(b"mvhd", &[&mvhd]), &trak]));
        // The MP3 file follows as the contents of this box
        out.extend((file_len + 8).to_be_bytes());
        out.extend(b"mdat");
        out
    }
}

fn mp4_box(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let len = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut out = Vec::with_capacity(len);
    out.extend((len as u32).to_be_bytes());
    out.extend(kind);
    parts.iter().for_each(|p| out.extend(*p));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 44.1 kHz mono MPEG 1 frame; `rate` is the index into the bitrate table
    fn frame(rate: u8) -> Vec<u8> {
        let mut f = vec![0xff, 0xfb, rate << 4, 0xc0];
        f.resize(parse_header(&f).unwrap().len, 0x55);
        f
    }

    fn scan(file: &[u8], piece: usize) -> Option<Vec<u8>> {
        let mut s = Scanner::default();
        file.chunks(piece).for_each(|c| s.feed(c));
        s.finish()
    }

    /// Contents of the first `kind` box, as numbers
    fn numbers(mp4: &[u8], kind: &[u8; 4]) -> Vec<u32> {
        let at = mp4.windows(4).position(|w| w == kind).unwrap();
        let len = u32::from_be_bytes(mp4[at - 4..at].try_into().unwrap()) as usize;
        mp4[at + 4..at - 4 + len].chunks(4).map(|c| u32::from_be_bytes(c.try_into().unwrap())).collect()
    }

    #[test]
    fn knows_frame_lengths() {
        let len = |h: [u8; 4]| parse_header(&h).map(|f| (f.len, f.samples, f.sample_rate, f.channels));
        assert_eq!(len([0xff, 0xfb, 0x90, 0x00]), Some((417, 1152, 44_100, 2)));
        assert_eq!(len([0xff, 0xfb, 0x92, 0xc0]), Some((418, 1152, 44_100, 1)));
        assert_eq!(len([0xff, 0xf3, 0x80, 0xc0]), Some((208, 576, 22_050, 1)));
        for bad in [[0xff, 0xfb, 0x00, 0], [0xff, 0xfb, 0xf0, 0], [0xff, 0xfb, 0x9c, 0], [0xff, 0xfd, 0x90, 0], [0; 4]] {
            assert_eq!(len(bad), None, "{bad:x?}");
        }
    }

    #[test]
    fn indexes_every_frame_wherever_it_is() {
        let mut info = frame(9);
        info[21..25].copy_from_slice(b"Xing");
        // Tag with a fake frame in it, info frame, audio, a second tag as in joined files, audio,
        // junk, audio, cut-off frame
        let tag = [&b"ID3\x04\0\0\0\0\x04\0"[..], &frame(1)[..], &[0; 512 - 104]].concat();
        let (a, b, c) = (frame(1), frame(9), frame(14));
        let file = [&tag[..], &info, &a, &b, &tag, &c, &c, b"some junk", &a, &b, &c[..50]].concat();

        let whole = scan(&file, file.len()).unwrap();
        for piece in [1, 7, 500] {
            assert_eq!(scan(&file, piece).unwrap(), whole, "in pieces of {piece}");
        }

        let sizes = numbers(&whole, b"stsz");
        assert_eq!(sizes[2..], [6, a.len() as u32, b.len() as u32, c.len() as u32, c.len() as u32, a.len() as u32, b.len() as u32]);
        assert_eq!(numbers(&whole, b"stts"), [0, 1, 6, 1152]);
        // Every chunk offset points at a frame in "header + original file"
        let mp4 = [&whole[..], &file].concat();
        let offsets = &numbers(&whole, b"stco")[2..];
        let starts: Vec<&[u8]> = offsets.iter().map(|&o| &mp4[o as usize..o as usize + 4]).collect();
        assert_eq!(starts, [&a[..4], &c[..4], &a[..4]]);
        assert_eq!(numbers(&whole, b"stsc"), [0, 1, 1, 2, 1]);
        // The last box spans the file exactly
        let mdat = u32::from_be_bytes(whole[whole.len() - 8..whole.len() - 4].try_into().unwrap());
        assert_eq!(mdat as usize, file.len() + 8);
    }

    #[test]
    fn refuses_what_is_not_mp3() {
        assert!(scan(b"", 1).is_none());
        assert!(scan(&[0x42; 5000], 100).is_none());
        assert!(scan(&[&frame(9)[..], &frame(9), &[0; 9000]].concat(), 100).is_none());
    }
}
