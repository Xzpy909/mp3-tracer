//! Turns the frequencies of a granule into samples of 32 subbands.

use crate::bands::{Blocks, LINES};
use crate::side_info::{Granule, Window};
use std::f64::consts::PI;
use std::sync::LazyLock;

/// The number of subbands.
pub const SUBBANDS: usize = 32;

/// The samples per subband in a granule, and also the lines per subband.
pub const SLOTS: usize = 18;

/// For each subband, one value for each slot.
pub type Subbands = [[f32; SLOTS]; SUBBANDS];

struct Tables {
    /// The transform of the long blocks, for each line. It gives 36 samples, but only 18 different
    /// ones: the first half mirrors its samples 0 to 8 with the opposite sign, and the second half
    /// mirrors its samples 0 to 8 as they are.
    long: [[f32; SLOTS]; SLOTS],
    /// The transform of a short block, for each line. The window is already applied.
    short: [[f32; 12]; 6],
    /// The normal, start and stop windows.
    windows: [[f32; 36]; 3],
    /// The factors against aliasing between subbands: the cosine and the sine of a rotation.
    rotations: [[f32; 2]; 8],
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let transform = |line: usize, sample: usize, length: f64| {
        let phase = (2 * sample + 1) as f64 + length / 2.0;
        (PI / (2.0 * length) * phase * (2 * line + 1) as f64).cos()
    };
    let slope = |i: usize, length: f64| (PI / length * (i as f64 + 0.5)).sin();
    let normal = |i| slope(i, 36.0);
    let start = |i: usize| match i {
        0..=17 => normal(i),
        18..=23 => 1.0,
        24..=29 => slope(i - 18, 12.0),
        _ => 0.0,
    };
    Tables {
        long: std::array::from_fn(|line| {
            std::array::from_fn(|i| {
                let sample = if i < 9 { i } else { i + 9 };
                transform(line, sample, 36.0) as f32
            })
        }),
        short: std::array::from_fn(|line| {
            std::array::from_fn(|i| (transform(line, i, 12.0) * slope(i, 12.0)) as f32)
        }),
        windows: [
            std::array::from_fn(|i| normal(i) as f32),
            std::array::from_fn(|i| start(i) as f32),
            std::array::from_fn(|i| start(35 - i) as f32),
        ],
        rotations: [
            -0.6, -0.535, -0.33, -0.185, -0.095, -0.041, -0.0142, -0.0037,
        ]
        .map(|c: f64| {
            let cosine = 1.0 / (1.0 + c * c).sqrt();
            [cosine as f32, (c * cosine) as f32]
        }),
    }
});

/// Sorts the lines of the short bands by frequency, so that the three windows alternate.
fn reorder(granule: &Granule, lines: &mut [f32; LINES]) {
    let bands = &granule.bands;
    let mut sorted = [0.0; LINES];
    for band in (bands.long_count..bands.count()).step_by(3) {
        let range = bands.start(band)..bands.start(band + 3);
        let width = bands.range(band).len();
        let (first, rest) = lines[range.clone()].split_at(width);
        let (second, third) = rest.split_at(width);
        for (i, sorted) in sorted[range].chunks_exact_mut(3).enumerate() {
            sorted.copy_from_slice(&[first[i], second[i], third[i]]);
        }
    }
    let start = bands.start(bands.long_count);
    lines[start..].copy_from_slice(&sorted[start..]);
}

/// Undoes the overlap between neighboring subbands, for the given number of borders.
fn reduce_aliasing(lines: &mut [f32; LINES], borders: usize) {
    for border in 1..=borders {
        let (below, above) = lines.split_at_mut(border * SLOTS);
        let pairs = below.iter_mut().rev().zip(above);
        for ((below, above), [cosine, sine]) in pairs.zip(&TABLES.rotations) {
            let (a, b) = (*below, *above);
            *below = a * cosine - b * sine;
            *above = b * cosine + a * sine;
        }
    }
}

/// Transforms the lines of one channel. `overlap` is the part that this granule adds to the next
/// one.
pub fn transform(
    granule: &Granule,
    lines: &mut [f32; LINES],
    overlap: &mut Subbands,
    output: &mut Subbands,
) {
    let long_subbands = granule.bands.start(granule.bands.long_count) / SLOTS;
    if granule.blocks != Blocks::Long {
        reorder(granule, lines);
    }
    // The subbands above the last line that is not 0 need no transform.
    let last = lines.iter().rposition(|&line| line != 0.0);
    let mut used = last.map_or(0, |last| last / SLOTS + 1);
    if long_subbands > 0 {
        let borders = used.min(long_subbands - 1);
        reduce_aliasing(lines, borders);
        used = used.max(borders + 1);
    }

    // In mixed blocks, the subbands of the long bands always have the normal window.
    let normal_subbands = match (granule.mixed, granule.blocks) {
        (false, _) => 0,
        (true, Blocks::Mixed) => long_subbands,
        (true, _) => 2,
    };
    for (subband, (lines, (overlap, output))) in lines
        .chunks_exact(SLOTS)
        .zip(overlap.iter_mut().zip(output.iter_mut()))
        .enumerate()
    {
        if subband >= used {
            finish_subband(overlap, output);
        } else if subband < long_subbands {
            let window = match granule.window {
                _ if subband < normal_subbands => 0,
                Window::Normal => 0,
                Window::Start => 1,
                Window::Stop => 2,
            };
            transform_long(lines, &TABLES.windows[window], overlap, output);
        } else {
            transform_short(lines, overlap, output);
        }
    }
    invert_frequencies(output);
}

/// Does the same for a granule that has no lines at all.
pub fn finish(overlap: &mut Subbands, output: &mut Subbands) {
    for (overlap, output) in overlap.iter_mut().zip(output.iter_mut()) {
        finish_subband(overlap, output);
    }
    invert_frequencies(output);
}

fn finish_subband(overlap: &mut [f32; SLOTS], output: &mut [f32; SLOTS]) {
    *output = std::mem::replace(overlap, [0.0; SLOTS]);
}

/// Every second subband is stored with its frequencies in reverse order.
fn invert_frequencies(output: &mut Subbands) {
    for subband in output.iter_mut().skip(1).step_by(2) {
        for value in subband.iter_mut().skip(1).step_by(2) {
            *value = -*value;
        }
    }
}

fn transform_long(
    lines: &[f32],
    window: &[f32; 36],
    overlap: &mut [f32; SLOTS],
    output: &mut [f32; SLOTS],
) {
    let mut samples = [0.0; SLOTS];
    for (&line, factors) in lines.iter().zip(&TABLES.long) {
        for (sample, factor) in samples.iter_mut().zip(factors) {
            *sample += line * factor;
        }
    }
    for i in 0..9 {
        output[i] = overlap[i] + samples[i] * window[i];
        output[17 - i] = overlap[17 - i] - samples[i] * window[17 - i];
    }
    for i in 0..9 {
        overlap[i] = samples[9 + i] * window[18 + i];
        overlap[17 - i] = samples[9 + i] * window[35 - i];
    }
}

fn transform_short(lines: &[f32], overlap: &mut [f32; SLOTS], output: &mut [f32; SLOTS]) {
    let mut samples = [0.0; 36];
    for window in 0..3 {
        let start = 6 + 6 * window;
        let samples = &mut samples[start..start + 12];
        for (lines, factors) in lines.chunks_exact(3).zip(&TABLES.short) {
            for (sample, factor) in samples.iter_mut().zip(factors) {
                *sample += lines[window] * factor;
            }
        }
    }
    for i in 0..SLOTS {
        output[i] = overlap[i] + samples[i];
        overlap[i] = samples[SLOTS + i];
    }
}
