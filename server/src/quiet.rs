//! Finds the quietest moment in a stretch of a book, by decoding that stretch. Listeners re-align
//! there, as nobody hears a jump in a pause between two sentences.
//!
//! The size of the compressed frames would be a much cheaper guess, but isn't any good: at a
//! constant bitrate, encoders spend just as many bytes on the noise in a silent room.

use symphonia_core::{
    audio::{Channels, SampleBuffer},
    codecs::{CodecParameters, Decoder, DecoderOptions, CODEC_TYPE_AAC, CODEC_TYPE_MP3},
    formats::Packet,
};

use crate::mp4::{Codec, Frame};

/// A pause has to be about this long to hide a jump
const PAUSE: f64 = 0.8;
/// Anything quieter than this is silence; how quiet exactly doesn't matter
const SILENCE_DB: f64 = -65.0;
/// Decoders need some frames to get going
const RUN_IN: usize = 4;

/// Middle of the quietest moment. `data` is the part of the file starting at `base` that contains
/// all `frames`.
pub fn quietest(codec: &Codec, frames: &[Frame], data: &[u8], base: u64) -> Option<f64> {
    let mut decoder = decoder(codec)?;
    let mut levels = Vec::with_capacity(frames.len());
    for (i, frame) in frames.iter().enumerate() {
        let at = usize::try_from(frame.offset.checked_sub(base)?).ok()?;
        let packet = Packet::new_from_slice(0, i as u64, 1, data.get(at..at + frame.size as usize)?);
        // Damaged audio is no silence
        let level = decoder.decode(&packet).map_or(0.0, |audio| {
            let mut samples = SampleBuffer::<f32>::new(audio.capacity() as u64, *audio.spec());
            samples.copy_interleaved_ref(audio);
            let samples = samples.samples();
            let power = samples.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / samples.len().max(1) as f64;
            (10.0 * power.max(1e-12).log10()).max(SILENCE_DB)
        });
        levels.push(if i < RUN_IN { 0.0 } else { level });
    }

    let step = (frames.last()?.time - frames[0].time) / (frames.len() - 1).max(1) as f64;
    let width = ((PAUSE / step).ceil() as usize).max(1);
    let (first, _) = levels
        .windows(width)
        .map(|w| w.iter().sum::<f64>())
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    Some((frames[first].time + frames[first + width - 1].time + step) / 2.0)
}

fn decoder(codec: &Codec) -> Option<Box<dyn Decoder>> {
    let mut params = CodecParameters::new();
    let options = DecoderOptions::default();
    match codec {
        Codec::Aac(aac) => {
            params
                .for_codec(CODEC_TYPE_AAC)
                .with_sample_rate(aac.sample_rate)
                .with_channels(if aac.channels == 1 { Channels::FRONT_LEFT } else { Channels::FRONT_LEFT | Channels::FRONT_RIGHT })
                .with_extra_data(aac.config()?.into());
            Some(Box::new(symphonia_codec_aac::AacDecoder::try_new(&params, &options).ok()?))
        }
        Codec::Mp3 => {
            params.for_codec(CODEC_TYPE_MP3);
            Some(Box::new(symphonia_bundle_mp3::MpaDecoder::try_new(&params, &options).ok()?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mp3::Scanner, mp4};

    /// 8 s of a tone with a pause from 4 to 5.2 s, at a constant bitrate
    const AAC: &[u8] = include_bytes!("../tests/fixtures/pause.m4a");
    const MP3: &[u8] = include_bytes!("../tests/fixtures/pause.mp3");

    fn check(moov: &[u8], file: &[u8]) {
        let codec = mp4::codec(moov).unwrap();
        let frames = mp4::frames_between(moov, 0.5, 7.5).unwrap();
        let at = quietest(&codec, &frames, file, 0).unwrap();
        assert!((4.3..4.9).contains(&at), "{at}");
        // Data that isn't there
        assert_eq!(quietest(&codec, &frames, &file[..100], 0), None);
        assert_eq!(quietest(&codec, &[], file, 0), None);
    }

    #[test]
    fn finds_the_pause() {
        let at = AAC.windows(4).position(|w| w == b"moov").unwrap();
        let len = u32::from_be_bytes(AAC[at - 4..at].try_into().unwrap()) as usize;
        check(&AAC[at + 4..at - 4 + len], AAC);

        let mut scanner = Scanner::default();
        scanner.feed(MP3);
        let header = scanner.finish().unwrap();
        // The offsets count from the start of the header
        check(mp4::moov(&header).unwrap(), &[&header, MP3].concat());
    }
}
