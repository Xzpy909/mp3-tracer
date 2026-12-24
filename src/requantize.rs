//! Turns the stored values of a granule into the strength of each frequency.

use crate::bands::LINES;
use crate::scale_factors::ScaleFactors;
use crate::side_info::Granule;
use std::f32::consts::SQRT_2;
use std::sync::LazyLock;

/// The largest value: 15 and 13 extra bits.
const MAX_VALUE: usize = 15 + (1 << 13) - 1;

/// Each value to the power of 4/3.
static POWERS: LazyLock<Vec<f32>> = LazyLock::new(|| {
    (0..=MAX_VALUE)
        .map(|value| (value as f64).powf(4.0 / 3.0) as f32)
        .collect()
});

/// Added to the scale factors of long blocks to raise the high frequencies.
const PREEMPHASIS: [u8; 22] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 3, 2, 0,
];

/// Only the first `count` lines are used. The others are set to 0.
pub fn requantize(
    lines: &[i16; LINES],
    count: usize,
    granule: &Granule,
    scales: &ScaleFactors,
    output: &mut [f32; LINES],
) {
    let powers = POWERS.as_slice();
    let bands = &granule.bands;
    let scale_step = if granule.coarse_scale { 4 } else { 2 };
    for (band, &scale) in scales.values[..bands.count()].iter().enumerate() {
        let range = bands.range(band);
        if range.start >= count {
            break;
        }
        let mut scale = scale as i32;
        let mut exponent = granule.global_gain as i32 - 210;
        if band < bands.long_count {
            if scales.preemphasis {
                scale += PREEMPHASIS[band] as i32;
            }
        } else {
            let window = (band - bands.long_count) % 3;
            exponent -= 8 * granule.window_gains[window] as i32;
        }
        let gain = quarter_power(exponent - scale_step * scale);
        for (output, &value) in output[range.clone()].iter_mut().zip(&lines[range]) {
            let power = powers[value.unsigned_abs() as usize] * gain;
            *output = if value < 0 { -power } else { power };
        }
    }
    output[count..].fill(0.0);
}

/// 2 to the power of a quarter of the exponent.
fn quarter_power(exponent: i32) -> f32 {
    const ROOTS: [f32; 4] = [1.0, 1.189_207_1, SQRT_2, 1.681_792_8];
    let power = f32::from_bits(((exponent.div_euclid(4) + 127) as u32) << 23);
    power * ROOTS[exponent.rem_euclid(4) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn powers_are_exact_for_every_possible_exponent() {
        for exponent in -210 - 56 - 4 * 18..=45 {
            let expected = 2f64.powf(exponent as f64 / 4.0);
            let error = quarter_power(exponent) as f64 / expected - 1.0;
            assert!(error.abs() < 1e-7, "{exponent}: {error}");
        }
    }
}
