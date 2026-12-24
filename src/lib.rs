//! An MP3 decoder in pure Rust, with no dependencies and no unsafe code.
//!
//! [`decode`] gives all samples of a file at once:
//!
//! ```no_run
//! let mp3 = std::fs::read("song.mp3")?;
//! let audio = mp3_tracer::decode(&mp3)?;
//! println!("{} Hz, {} channels", audio.sample_rate, audio.channels);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! [`Decoder`] gives them in small parts, and can jump to any place in the file.

mod bands;
mod bit_reader;
mod decoder;
mod frame;
mod header;
mod huffman;
mod huffman_tables;
mod hybrid;
mod requantize;
mod scale_factors;
mod side_info;
mod stereo;
mod stream;
mod synthesis;

pub use decoder::Decoder;

use std::fmt;
use std::time::Duration;

/// Why a file could not be decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DecodeError {
    /// There are no MP3 frames in the data.
    NotMp3,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::NotMp3 => write!(f, "no MP3 audio found"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// What is known about a file without decoding it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Info {
    /// Samples per second, from 8000 to 48000.
    pub sample_rate: u32,
    /// 1 or 2.
    pub channels: u16,
    /// The exact number of samples of each channel.
    pub samples: u64,
    /// The average number of bits per second.
    pub bitrate: u32,
}

impl Info {
    /// How long the audio plays.
    pub fn duration(&self) -> Duration {
        let rate = self.sample_rate as u64;
        let nanoseconds = self.samples % rate * 1_000_000_000 / rate;
        Duration::new(self.samples / rate, nanoseconds as u32)
    }
}

/// The decoded audio of a whole file.
#[derive(Clone, Debug, PartialEq)]
pub struct Audio {
    /// Samples per second, from 8000 to 48000.
    pub sample_rate: u32,
    /// 1 or 2.
    pub channels: u16,
    /// The samples, where 1.0 is the full volume. Loud files can go a little beyond that. If there
    /// are two channels, left and right alternate.
    pub samples: Vec<f32>,
}

/// Decodes a whole file.
///
/// Damaged parts become silence. See [`Decoder`] for the details.
pub fn decode(data: &[u8]) -> Result<Audio, DecodeError> {
    let mut decoder = Decoder::new(data)?;
    let info = decoder.info();
    let mut samples = Vec::with_capacity(info.samples as usize * info.channels as usize);
    while let Some(chunk) = decoder.next_chunk() {
        samples.extend_from_slice(chunk);
    }
    Ok(Audio {
        sample_rate: info.sample_rate,
        channels: info.channels,
        samples,
    })
}

/// Reads the properties of a file. This only looks at the start of every frame.
pub fn read_info(data: &[u8]) -> Result<Info, DecodeError> {
    Ok(Decoder::new(data)?.info())
}

/// Converts samples to 16-bit integers. What is louder than the full volume is cut off.
pub fn to_i16(samples: &[f32]) -> Vec<i16> {
    let convert = |&sample: &f32| (sample * 32768.0).round_ties_even() as i16;
    samples.iter().map(convert).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_to_integers() {
        let samples = [0.0, 0.5, -1.0, 1.0, -7.0, 1.4 / 32768.0];
        assert_eq!(to_i16(&samples), [0, 16384, -32768, 32767, -32768, 1]);
    }
}
