//! Jumps to places in the audio.

use crate::files::{sample_data, SAMPLES};
use mp3_tracer::{decode, Decoder};

#[test]
fn jumps_do_not_change_the_audio() {
    for sample in &SAMPLES {
        let audio = decode(sample.data).unwrap();
        let channels = audio.channels as usize;
        let mut decoder = Decoder::new(sample.data).unwrap();
        let samples = decoder.info().samples;
        // Backwards, so that no jump leads to the frame that comes next anyway.
        for target in (0..samples).rev().step_by(97) {
            decoder.seek(target);
            assert_eq!(decoder.position(), target);
            let chunk = decoder.next_chunk().unwrap().to_vec();
            let expected = &audio.samples[target as usize * channels..][..chunk.len()];
            assert!(chunk == expected, "{} at {target}", sample.name);
            assert_eq!(decoder.position(), target + (chunk.len() / channels) as u64);
        }
    }
}

#[test]
fn decoding_goes_on_after_a_jump() {
    let mp3 = sample_data("stereo_22050");
    let audio = decode(mp3).unwrap();
    let mut decoder = Decoder::new(mp3.to_vec()).unwrap();
    decoder.next_chunk();
    decoder.seek(5000);
    let mut rest = Vec::new();
    while let Some(chunk) = decoder.next_chunk() {
        rest.extend_from_slice(chunk);
    }
    assert!(rest == audio.samples[5000 * 2..]);
}

#[test]
fn there_is_nothing_beyond_the_end() {
    let mut decoder = Decoder::new(sample_data("mono_8000")).unwrap();
    decoder.seek(u64::MAX);
    assert_eq!(decoder.position(), decoder.info().samples);
    assert_eq!(decoder.next_chunk(), None);
    decoder.seek(0);
    assert!(decoder.next_chunk().is_some());
}
