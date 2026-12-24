//! Combines the 32 subbands into samples.

use crate::hybrid::{Subbands, SLOTS, SUBBANDS};
use std::f64::consts::PI;
use std::sync::LazyLock;

/// The first half of the window that the standard defines (ISO/IEC 11172-3, table B.3), times
/// 65536. The second half mirrors it, partly with the opposite sign.
#[rustfmt::skip]
const HALF_WINDOW: [i32; 257] = [
    0, -1, -1, -1, -1, -1, -1, -2, -2, -2, -2, -3, -3, -4, -4, -5,
    -5, -6, -7, -7, -8, -9, -10, -11, -13, -14, -16, -17, -19, -21, -24, -26,
    -29, -31, -35, -38, -41, -45, -49, -53, -58, -63, -68, -73, -79, -85, -91, -97,
    -104, -111, -117, -125, -132, -139, -147, -154, -161, -169, -176, -183, -190, -196, -202, -208,
    213, 218, 222, 225, 227, 228, 228, 227, 224, 221, 215, 208, 200, 189, 177, 163,
    146, 127, 106, 83, 57, 29, -2, -36, -72, -111, -153, -197, -244, -294, -347, -401,
    -459, -519, -581, -645, -711, -779, -848, -919, -991, -1064, -1137, -1210, -1283, -1356, -1428, -1498,
    -1567, -1634, -1698, -1759, -1817, -1870, -1919, -1962, -2001, -2032, -2057, -2075, -2085, -2087, -2080, -2063,
    2037, 2000, 1952, 1893, 1822, 1739, 1644, 1535, 1414, 1280, 1131, 970, 794, 605, 402, 185,
    -45, -288, -545, -814, -1095, -1388, -1692, -2006, -2330, -2663, -3004, -3351, -3705, -4063, -4425, -4788,
    -5153, -5517, -5879, -6237, -6589, -6935, -7271, -7597, -7910, -8209, -8491, -8755, -8998, -9219, -9416, -9585,
    -9727, -9838, -9916, -9959, -9966, -9935, -9863, -9750, -9592, -9389, -9139, -8840, -8492, -8092, -7640, -7134,
    6574, 5959, 5288, 4561, 3776, 2935, 2037, 1082, 70, -998, -2122, -3300, -4533, -5818, -7154, -8540,
    -9975, -11455, -12980, -14548, -16155, -17799, -19478, -21189, -22929, -24694, -26482, -28289, -30112, -31947, -33791, -35640,
    -37489, -39336, -41176, -43006, -44821, -46617, -48390, -50137, -51853, -53534, -55178, -56778, -58333, -59838, -61289, -62684,
    -64019, -65290, -66494, -67629, -68692, -69679, -70590, -71420, -72169, -72835, -73415, -73908, -74313, -74630, -74856, -74992,
    75038,
];

/// How many earlier slots each sample depends on.
const HISTORY: usize = 15;

/// Both halves of what the transform gives for one slot. The first half is used when the slot is
/// an even number of slots old, and the second one otherwise.
type Slot = [[f32; SUBBANDS]; 2];

/// The filter for one channel.
#[derive(Clone)]
pub struct Synthesis {
    /// The slots of the previous granule that are still needed, then the ones of this granule.
    slots: [Slot; HISTORY + SLOTS],
}

/// The full window, in rows of 32.
static WINDOW: LazyLock<[[f32; SUBBANDS]; 16]> = LazyLock::new(|| {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| {
            let i = row * SUBBANDS + column;
            let value = match i {
                0..=256 => HALF_WINDOW[i],
                _ if i % 64 == 0 => HALF_WINDOW[512 - i],
                _ => -HALF_WINDOW[512 - i],
            };
            value as f32 / 65536.0
        })
    })
});

impl Synthesis {
    pub fn new() -> Synthesis {
        Synthesis {
            slots: [[[0.0; SUBBANDS]; 2]; HISTORY + SLOTS],
        }
    }

    /// Turns the subbands of a granule into 576 samples. `output` takes them at every
    /// `channels`-th place, from the first one on.
    /// `subbands` is not useful after that.
    pub fn run(&mut self, subbands: &mut Subbands, output: &mut [f32], channels: usize) {
        self.slots.copy_within(SLOTS.., 0);

        cosine_transform(subbands);
        for (i, slot) in self.slots[HISTORY..].iter_mut().enumerate() {
            unfold(&std::array::from_fn(|line| subbands[line][i]), slot);
        }

        let window = &*WINDOW;
        let frames = output.chunks_mut(SUBBANDS * channels);
        for (newest, output) in (HISTORY..).zip(frames).take(SLOTS) {
            let mut sums = [0.0; SUBBANDS];
            for (age, window) in window.iter().enumerate() {
                let values = &self.slots[newest - age][age % 2];
                for ((sum, value), factor) in sums.iter_mut().zip(values).zip(window) {
                    *sum += value * factor;
                }
            }
            for (output, sum) in output.iter_mut().step_by(channels).zip(sums) {
                *output = sum;
            }
        }
    }
}

/// The standard asks for 64 values per slot, but they repeat the 32 of the cosine transform.
fn unfold(lines: &[f32; SUBBANDS], [first, second]: &mut Slot) {
    for i in 0..16 {
        first[i] = lines[16 + i];
        second[i] = -lines[16 - i];
    }
    first[16] = 0.0;
    second[16] = -lines[0];
    for i in 17..32 {
        first[i] = -lines[48 - i];
        second[i] = -lines[i - 16];
    }
}

/// The factors of each step of the cosine transform, from 32 lines down to 2.
static FACTORS: LazyLock<[[f32; 16]; 5]> = LazyLock::new(|| {
    std::array::from_fn(|step| {
        let length = (SUBBANDS >> step) as f64;
        std::array::from_fn(|i| {
            let angle = PI * (2 * i + 1) as f64 / (2.0 * length);
            (0.5 / angle.cos()) as f32
        })
    })
});

/// Replaces the values `x` of every slot with `sum(x[i] * cos(pi / 32 * k * (i + 1/2)))` for
/// each `k`. This is Lee's method: a transform becomes two of half the length.
fn cosine_transform(lines: &mut Subbands) {
    let mut other = [[0.0; SLOTS]; SUBBANDS];
    // Each step writes from one to the other. The number of steps is even, so the result ends up
    // where the input was.
    let (mut from, mut to) = (lines, &mut other);
    // Split the lines into sums and differences. After each step, the blocks are half as long.
    for (step, factors) in FACTORS.iter().enumerate() {
        let length = SUBBANDS >> step;
        let half = length / 2;
        for (input, output) in from.chunks_exact(length).zip(to.chunks_exact_mut(length)) {
            for i in 0..half {
                let factor = factors[i];
                for slot in 0..SLOTS {
                    let (a, b) = (input[i][slot], input[length - 1 - i][slot]);
                    output[i][slot] = a + b;
                    output[half + i][slot] = (a - b) * factor;
                }
            }
        }
        std::mem::swap(&mut from, &mut to);
    }
    // Merge them again: the sums give the even lines, and neighbors in the differences the odd.
    for step in (0..5).rev() {
        let length = SUBBANDS >> step;
        let half = length / 2;
        for (input, output) in from.chunks_exact(length).zip(to.chunks_exact_mut(length)) {
            let (even, odd) = input.split_at(half);
            for i in 0..half {
                output[2 * i] = even[i];
                output[2 * i + 1] = odd[i];
                if i + 1 < half {
                    for slot in 0..SLOTS {
                        output[2 * i + 1][slot] += odd[i + 1][slot];
                    }
                }
            }
        }
        std::mem::swap(&mut from, &mut to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosine_transform_matches_its_definition() {
        let input: Subbands = std::array::from_fn(|i| {
            std::array::from_fn(|slot| ((i * 37 + slot * 11) % 19) as f32 / 19.0 - 0.5)
        });
        let mut output = input;
        cosine_transform(&mut output);
        for (k, output) in output.iter().enumerate() {
            for (slot, &output) in output.iter().enumerate() {
                let expected: f64 = (0..SUBBANDS)
                    .map(|i| {
                        let angle = PI / 32.0 * k as f64 * (i as f64 + 0.5);
                        input[i][slot] as f64 * angle.cos()
                    })
                    .sum();
                assert!((output as f64 - expected).abs() < 1e-5);
            }
        }
    }
}
