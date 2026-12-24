//! Decodes small files and compares the result with the signal that they were made from.

use mp3_tracer::{decode, read_info, DecodeError};
use std::time::Duration;

pub struct Sample {
    pub name: &'static str,
    pub data: &'static [u8],
    sample_rate: u32,
    /// The original signal of each channel at a time in seconds.
    signals: &'static [fn(f64) -> f64],
}

macro_rules! sample {
    ($name:literal, $rate:literal, $signals:expr) => {
        Sample {
            name: $name,
            data: include_bytes!(concat!("../data/", $name, ".mp3")),
            sample_rate: $rate,
            signals: $signals,
        }
    };
}

/// Half a second each, encoded with LAME.
pub const SAMPLES: [Sample; 5] = [
    sample!("stereo_44100", 44100, &[pulses, high_tone]),
    sample!(
        "joint_48000",
        48000,
        &[tone, |t| tone(t) + high_tone(t) / 4.0]
    ),
    sample!("stereo_22050", 22050, &[pulses, high_tone]),
    sample!("mono_32000", 32000, &[pulses]),
    sample!("mono_8000", 8000, &[pulses]),
];

fn tone(time: f64) -> f64 {
    0.4 * (std::f64::consts::TAU * 440.0 * time).sin()
}

fn high_tone(time: f64) -> f64 {
    0.2 * (std::f64::consts::TAU * 1000.0 * time).sin()
}

/// The sudden starts and ends make the encoder use short blocks.
fn pulses(time: f64) -> f64 {
    if (time * 20.0) as u32 % 2 == 1 {
        tone(time)
    } else {
        0.0
    }
}

#[test]
fn audio_is_close_to_the_original() {
    for sample in &SAMPLES {
        let audio = decode(sample.data).unwrap();
        let channels = sample.signals.len();
        assert_eq!(audio.sample_rate, sample.sample_rate);
        assert_eq!(audio.channels as usize, channels);
        // The samples that the encoder added are gone.
        assert_eq!(
            audio.samples.len(),
            sample.sample_rate as usize / 2 * channels
        );

        for (channel, signal) in sample.signals.iter().enumerate() {
            let (mut power, mut noise) = (0.0, 0.0);
            let decoded = audio.samples.iter().skip(channel).step_by(channels);
            for (i, &decoded) in decoded.enumerate() {
                let original = signal(i as f64 / sample.sample_rate as f64);
                power += original.powi(2);
                noise += (decoded as f64 - original).powi(2);
            }
            let decibels = 10.0 * (power / noise).log10();
            assert!(decibels > 20.0, "{} {channel}: {decibels}", sample.name);
        }
    }
}

#[test]
fn info_matches_the_audio() {
    for sample in &SAMPLES {
        let info = read_info(sample.data).unwrap();
        assert_eq!(info.sample_rate, sample.sample_rate);
        assert_eq!(info.channels as usize, sample.signals.len());
        assert_eq!(info.samples, sample.sample_rate as u64 / 2);
        assert_eq!(info.duration(), Duration::from_millis(500));
    }
    assert_eq!(read_info(sample_data("mono_32000")).unwrap().bitrate, 64000);
}

#[test]
fn tags_do_not_change_the_audio() {
    let mp3 = sample_data("stereo_44100");
    let expected = decode(mp3).unwrap();

    // A tag whose picture has something like a header in it.
    let mut tagged = b"ID3\x04\0\0\0\0\x01\x00".to_vec();
    tagged.extend([0xff, 0xfb, 0x92, 0x64].repeat(32));
    tagged.extend(mp3);
    tagged.extend(b"TAG");
    tagged.extend([b' '; 125]);
    assert_eq!(decode(&tagged).unwrap(), expected);

    let mut other = vec![0; 1000];
    other.extend([0xff; 5]);
    other.extend(mp3);
    other.extend([0; 1000]);
    assert_eq!(decode(&other).unwrap(), expected);
}

#[test]
fn free_format_gives_the_same_audio() {
    let mp3 = sample_data("mono_32000");
    let start = first_frame(mp3);
    // At 32 kHz and 64 kbit/s, every frame has 288 bytes.
    let mut free = mp3[start..].to_vec();
    for frame in free.chunks_exact_mut(288) {
        assert_eq!(frame[..2], [0xff, 0xfb]);
        frame[2] &= 0x0f;
    }
    assert_eq!(decode(&free).unwrap(), decode(mp3).unwrap());
}

#[test]
fn other_data_is_an_error() {
    let text = b"Whiplash, Moonforge and Calypso".repeat(100);
    for data in [
        &[][..],
        &[0xff],
        &[0xff; 5000],
        &[0; 5000],
        &text,
        b"ID3\x04\0\0\x7f\x7f\x7f\x7f",
    ] {
        assert_eq!(decode(data), Err(DecodeError::NotMp3));
    }
}

pub fn sample_data(name: &str) -> &'static [u8] {
    SAMPLES
        .iter()
        .find(|sample| sample.name == name)
        .unwrap()
        .data
}

/// Where the first frame of a sample file starts, after the ID3 tag.
pub fn first_frame(mp3: &[u8]) -> usize {
    mp3.windows(2)
        .position(|bytes| bytes[0] == 0xff && bytes[1] & 0xe0 == 0xe0)
        .unwrap()
}
