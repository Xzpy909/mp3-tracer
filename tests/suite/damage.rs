//! Decodes damaged files. They must not cause a panic, and what is intact must still play.

use crate::files::{first_frame, sample_data, SAMPLES};
use mp3_tracer::{decode, read_info, Decoder};

/// A small generator of random numbers (xorshift), so that every run is the same.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % end as u64) as usize
    }
}

#[test]
fn random_changes_do_not_panic() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for sample in &SAMPLES {
        for round in 0..400 {
            let mut data = sample.data.to_vec();
            for _ in 0..1 + round / 4 {
                let place = random.below(data.len());
                data[place] = random.below(256) as u8;
            }
            if round % 3 == 0 {
                data.truncate(random.below(data.len()));
            }
            if round % 5 == 0 && !data.is_empty() {
                let start = random.below(data.len());
                let end = start + random.below(data.len() - start);
                data.drain(start..end);
            }
            let Ok(mut decoder) = Decoder::new(&data) else {
                continue;
            };
            let info = decoder.info();
            let mut count = 0;
            while let Some(chunk) = decoder.next_chunk() {
                assert!(chunk.iter().all(|sample| sample.is_finite()));
                count += chunk.len() as u64;
            }
            assert_eq!(count, info.samples * info.channels as u64);
            decoder.seek(random.below(info.samples as usize + 1) as u64);
            decoder.next_chunk();
        }
    }
}

#[test]
fn a_damaged_frame_keeps_the_rest() {
    let mp3 = sample_data("mono_32000");
    let expected = decode(mp3).unwrap().samples;
    // Every frame has 288 bytes and 1152 samples, but the first one has no sound. The encoder
    // added 1105 samples at the start.
    let missing = 5;
    let mut damaged = mp3.to_vec();
    damaged[first_frame(mp3) + 288 * (1 + missing)] = 0;
    let samples = decode(&damaged).unwrap().samples;

    let before = 1152 * missing - 1105;
    assert!(samples[..before] == expected[..before]);
    // The next frames can miss a part of their data.
    let after = before + 1152 * 3;
    let end = expected.len() - 1152;
    assert!(end > after + 1152);
    assert!(samples[before..after]
        .iter()
        .all(|sample| sample.abs() < 0.5));
    assert!(samples[after..end] == expected[after + 1152..]);
}

#[test]
fn a_cut_off_file_plays_up_to_there() {
    let mp3 = sample_data("stereo_44100");
    let expected = decode(mp3).unwrap().samples;
    let samples = decode(&mp3[..mp3.len() / 2]).unwrap().samples;
    assert!(samples.len() > expected.len() / 4);
    assert!(samples == expected[..samples.len()]);
}

#[test]
fn a_missing_start_is_silent() {
    // Without the first frames, the next ones can miss a part of their data, but the length stays.
    let mp3 = sample_data("stereo_22050");
    let start = first_frame(mp3);
    let cut = start + 1000;
    let info = read_info(&mp3[cut..]).unwrap();
    let samples = decode(&mp3[cut..]).unwrap().samples;
    assert_eq!(samples.len() as u64, info.samples * 2);
    assert!(samples.iter().all(|sample| sample.abs() < 1.0));
}
