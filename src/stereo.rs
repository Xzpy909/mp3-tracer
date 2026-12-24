//! Turns joint stereo back into a left and a right channel.

use crate::bands::{Bands, LINES};
use crate::header::{JointStereo, Version};
use crate::scale_factors::ScaleFactors;
use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_4};
use std::ops::Range;

/// Changes the lines of both channels in place. `directions` are the scale factors of the right
/// channel, and `bands` are its bands.
pub fn apply(
    joint: JointStereo,
    version: Version,
    bands: &Bands,
    directions: &ScaleFactors,
    [left, right]: [&mut [f32; LINES]; 2],
) {
    if !joint.intensity {
        if joint.mid_side {
            apply_mid_side(left, right);
        }
        return;
    }

    let first_directed = first_directed_bands(bands, right);
    for band in 0..bands.count() {
        let range = bands.range(band);
        let gains = if band >= first_directed[window_of(bands, band)] {
            direction(bands, band, version, directions, &first_directed)
                .map(|value| gains(version, value, directions.coarse_directions))
        } else {
            None
        };
        if let Some([left_gain, right_gain]) = gains {
            for (left, right) in left[range.clone()].iter_mut().zip(&mut right[range]) {
                *right = *left * right_gain;
                *left *= left_gain;
            }
        } else if joint.mid_side {
            apply_mid_side(&mut left[range.clone()], &mut right[range]);
        }
    }
}

fn apply_mid_side(left: &mut [f32], right: &mut [f32]) {
    for (left, right) in left.iter_mut().zip(right) {
        let (mid, side) = (*left, *right);
        *left = (mid + side) * FRAC_1_SQRT_2;
        *right = (mid - side) * FRAC_1_SQRT_2;
    }
}

/// 0 to 2 for the short windows, 3 for long bands.
fn window_of(bands: &Bands, band: usize) -> usize {
    if band < bands.long_count {
        3
    } else {
        (band - bands.long_count) % 3
    }
}

/// Finds where the directions start: above the last band of the right channel that has a line
/// other than 0. This differs between the short windows. Entry 3 is for the long bands.
fn first_directed_bands(bands: &Bands, right: &[f32; LINES]) -> [usize; 4] {
    let has_lines = |range: Range<usize>| right[range].iter().any(|&line| line != 0.0);
    let mut first = [0; 4];
    for band in 0..bands.count() {
        if has_lines(bands.range(band)) {
            first[window_of(bands, band)] = band + 1;
        }
    }
    // In mixed blocks, the long bands come below all of the short ones.
    if first[..3].iter().any(|&band| band > 0) {
        first[3] = bands.long_count;
    }
    first
}

/// The direction of a band, or `None` if it has two channels like the lower bands.
fn direction(
    bands: &Bands,
    band: usize,
    version: Version,
    directions: &ScaleFactors,
    first_directed: &[usize; 4],
) -> Option<u8> {
    // The highest band has no direction of its own, so it takes the one of the band below. If that
    // one has two channels, the direction is the middle. The standard doesn't tell what to do then,
    // and decoders differ. This is what the known test files with this case expect.
    let windows = if bands.long_count == bands.count() {
        1
    } else {
        3
    };
    let mut source = band;
    if band + windows >= bands.count() {
        source -= windows;
        if source < first_directed[window_of(bands, band)] {
            let middle = if version == Version::Mpeg1 { 3 } else { 0 };
            return Some(middle);
        }
    }
    let value = directions.values[source];
    (value < directions.first_invalid_direction[source]).then_some(value)
}

/// How loud the common signal is on the left and on the right.
fn gains(version: Version, direction: u8, coarse: bool) -> [f32; 2] {
    if version == Version::Mpeg1 {
        // The ratio of left to right is the tangent of the angle. 3 is the middle.
        if direction == 6 {
            return [1.0, 0.0];
        }
        let ratio = (direction as f32 * (FRAC_PI_4 / 3.0)).tan();
        [ratio / (1.0 + ratio), 1.0 / (1.0 + ratio)]
    } else {
        // 0 is the middle. Odd values lower the left channel and even ones the right.
        let steps = direction.div_ceil(2) as f32;
        let gain = (-steps * if coarse { 0.5 } else { 0.25 }).exp2();
        if direction % 2 == 1 {
            [gain, 1.0]
        } else {
            [1.0, gain]
        }
    }
}
