//! The scale factors, which set the volume of each band.

use crate::bands::{Blocks, MAX_BANDS};
use crate::bit_reader::BitReader;
use crate::header::{Header, Version};
use crate::side_info::Granule;

#[derive(Clone, Debug)]
pub struct ScaleFactors {
    /// In the order of [`Bands`](crate::bands::Bands). The highest bands have none, so theirs
    /// are 0.
    pub values: [u8; MAX_BANDS],
    /// With intensity stereo, the values of the right channel are directions. From this one on,
    /// they mean that the band doesn't use it.
    pub first_invalid_direction: [u8; MAX_BANDS],
    /// Whether a fixed curve is added to the values.
    pub preemphasis: bool,
    /// Whether directions have a stronger effect. Only for MPEG-2.
    pub coarse_directions: bool,
}

/// The bits per scale factor in the lower and the upper bands, for each `scale_compress`.
const LENGTHS_MPEG1: [[u32; 2]; 16] = [
    [0, 0],
    [0, 1],
    [0, 2],
    [0, 3],
    [3, 0],
    [1, 1],
    [1, 2],
    [1, 3],
    [2, 1],
    [2, 2],
    [2, 3],
    [3, 1],
    [3, 2],
    [3, 3],
    [4, 2],
    [4, 3],
];

/// The first bands of the groups that the second granule can take from the first, and the end.
const SHARED_GROUPS: [usize; 5] = [0, 6, 11, 16, 21];

/// In MPEG-2, the number of bands with each length, for long, short and mixed blocks.
const COUNTS_MPEG2: [[[usize; 4]; 3]; 6] = [
    [[6, 5, 5, 5], [9, 9, 9, 9], [6, 9, 9, 9]],
    [[6, 5, 7, 3], [9, 9, 12, 6], [6, 9, 12, 6]],
    [[11, 10, 0, 0], [18, 18, 0, 0], [15, 18, 0, 0]],
    // The right channel of intensity stereo:
    [[7, 7, 7, 0], [12, 12, 12, 0], [6, 15, 12, 0]],
    [[6, 6, 6, 3], [12, 9, 9, 6], [6, 12, 9, 6]],
    [[8, 8, 5, 0], [15, 12, 9, 0], [6, 18, 9, 0]],
];

impl ScaleFactors {
    /// Reads the scale factors of one channel. `shared` has the ones of the first granule, and
    /// which groups of them to use again.
    pub fn read(
        bits: &mut BitReader,
        header: &Header,
        granule: &Granule,
        channel: usize,
        shared: Option<(&ScaleFactors, [bool; 4])>,
    ) -> ScaleFactors {
        if header.version == Version::Mpeg1 {
            Self::read_mpeg1(bits, granule, shared)
        } else {
            let has_directions = channel == 1 && header.joint_stereo.intensity;
            Self::read_mpeg2(bits, granule, has_directions)
        }
    }

    fn read_mpeg1(
        bits: &mut BitReader,
        granule: &Granule,
        shared: Option<(&ScaleFactors, [bool; 4])>,
    ) -> ScaleFactors {
        let [low, high] = LENGTHS_MPEG1[granule.scale_compress as usize];
        let mut values = [0; MAX_BANDS];
        if granule.blocks == Blocks::Long {
            for (group, edges) in SHARED_GROUPS.windows(2).enumerate() {
                let bands = edges[0]..edges[1];
                match shared {
                    Some((first, groups)) if groups[group] => {
                        values[bands.clone()].copy_from_slice(&first.values[bands]);
                    }
                    _ => {
                        let length = if group < 2 { low } else { high };
                        values[bands].fill_with(|| bits.read(length) as u8);
                    }
                }
            }
        } else {
            // The upper 18 values are six bands of three windows.
            let count = granule.bands.count() - 3;
            values[..count - 18].fill_with(|| bits.read(low) as u8);
            values[count - 18..count].fill_with(|| bits.read(high) as u8);
        }
        ScaleFactors {
            values,
            first_invalid_direction: [7; MAX_BANDS],
            preemphasis: granule.preemphasis,
            coarse_directions: false,
        }
    }

    fn read_mpeg2(bits: &mut BitReader, granule: &Granule, has_directions: bool) -> ScaleFactors {
        let compress = granule.scale_compress as u32;
        let (kind, lengths) = if has_directions {
            match compress >> 1 {
                c @ 0..=179 => (3, [c / 36, c % 36 / 6, c % 6, 0]),
                c @ 180..=243 => (4, [(c - 180) >> 4, (c - 180) >> 2 & 3, (c - 180) & 3, 0]),
                c => (5, [(c - 244) / 3, (c - 244) % 3, 0, 0]),
            }
        } else {
            match compress {
                c @ 0..=399 => (0, [(c >> 4) / 5, (c >> 4) % 5, c >> 2 & 3, c & 3]),
                c @ 400..=499 => (1, [((c - 400) >> 2) / 5, ((c - 400) >> 2) % 5, c & 3, 0]),
                c => (2, [(c - 500) / 3, (c - 500) % 3, 0, 0]),
            }
        };
        let counts = COUNTS_MPEG2[kind][match granule.blocks {
            Blocks::Long => 0,
            Blocks::Short => 1,
            Blocks::Mixed => 2,
        }];

        let mut values = [0; MAX_BANDS];
        let mut first_invalid_direction = [u8::MAX; MAX_BANDS];
        let mut band = 0;
        for (count, length) in counts.into_iter().zip(lengths) {
            let bands = band..band + count;
            band += count;
            if length > 0 {
                values[bands.clone()].fill_with(|| bits.read(length) as u8);
                first_invalid_direction[bands].fill((1 << length) - 1);
            }
        }
        ScaleFactors {
            values,
            first_invalid_direction,
            preemphasis: kind == 2,
            coarse_directions: has_directions && compress & 1 == 1,
        }
    }
}
