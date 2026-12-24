//! Compares the decoder with FFmpeg. These tests need its command line tool.

use crate::files::SAMPLES;
use mp3_tracer::decode;
use std::io::Write;
use std::process::{Command, Stdio};
use std::thread;

/// Decodes with FFmpeg to 32-bit floating point samples.
fn decode_with_ffmpeg(mp3: &[u8]) -> Vec<f32> {
    let mut child = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "mp3", "-i", "-", "-f", "f32le", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("FFmpeg is not installed");
    let mut input = child.stdin.take().unwrap();
    let mp3 = mp3.to_vec();
    let writer = thread::spawn(move || input.write_all(&mp3).unwrap());
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(output.status.success());
    let samples = output.stdout.chunks_exact(4);
    samples
        .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()))
        .collect()
}

#[test]
#[ignore = "needs FFmpeg"]
fn samples_match_ffmpeg() {
    for sample in &SAMPLES {
        let expected = decode_with_ffmpeg(sample.data);
        let samples = decode(sample.data).unwrap().samples;
        // Some versions of FFmpeg keep what the encoder added at the end.
        assert!(expected.len() >= samples.len());
        for (i, (a, b)) in samples.iter().zip(&expected).enumerate() {
            // A quarter of a step of 16-bit audio.
            assert!(
                (a - b).abs() < 0.25 / 32768.0,
                "{} at {i}: {a} {b}",
                sample.name
            );
        }
    }
}
