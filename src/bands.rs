//! The scale factor bands: groups of frequencies that share a scale factor.

/// The most bands that a granule can have: 13 for each of three short windows.
pub const MAX_BANDS: usize = 39;

/// The number of frequencies in a granule.
pub const LINES: usize = 576;

const LONG_BANDS: usize = 22;

// Where the long bands start, for each sample rate.
const LONG_16000: [u16; 23] = [
    0, 6, 12, 18, 24, 30, 36, 44, 54, 66, 80, 96, 116, 140, 168, 200, 238, 284, 336, 396, 464, 522,
    576,
];
const LONG: [[u16; 23]; 9] = [
    [
        0, 4, 8, 12, 16, 20, 24, 30, 36, 44, 52, 62, 74, 90, 110, 134, 162, 196, 238, 288, 342,
        418, 576,
    ],
    [
        0, 4, 8, 12, 16, 20, 24, 30, 36, 42, 50, 60, 72, 88, 106, 128, 156, 190, 230, 276, 330,
        384, 576,
    ],
    [
        0, 4, 8, 12, 16, 20, 24, 30, 36, 44, 54, 66, 82, 102, 126, 156, 194, 240, 296, 364, 448,
        550, 576,
    ],
    LONG_16000,
    [
        0, 6, 12, 18, 24, 30, 36, 44, 54, 66, 80, 96, 114, 136, 162, 194, 232, 278, 332, 394, 464,
        540, 576,
    ],
    LONG_16000,
    LONG_16000,
    LONG_16000,
    [
        0, 12, 24, 36, 48, 60, 72, 88, 108, 132, 160, 192, 232, 280, 336, 400, 476, 566, 568, 570,
        572, 574, 576,
    ],
];

// Where the short bands start in each of the three windows.
const SHORT_16000: [u16; 14] = [0, 4, 8, 12, 18, 26, 36, 48, 62, 80, 104, 134, 174, 192];
const SHORT: [[u16; 14]; 9] = [
    [0, 4, 8, 12, 16, 22, 30, 40, 52, 66, 84, 106, 136, 192],
    [0, 4, 8, 12, 16, 22, 28, 38, 50, 64, 80, 100, 126, 192],
    [0, 4, 8, 12, 16, 22, 30, 42, 58, 78, 104, 138, 180, 192],
    [0, 4, 8, 12, 18, 24, 32, 42, 56, 74, 100, 132, 174, 192],
    [0, 4, 8, 12, 18, 26, 36, 48, 62, 80, 104, 136, 180, 192],
    SHORT_16000,
    SHORT_16000,
    SHORT_16000,
    [0, 8, 16, 24, 36, 52, 72, 96, 124, 160, 162, 164, 166, 192],
];

/// Which transforms a granule uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocks {
    /// One long transform for every subband.
    Long,
    /// Three short transforms for every subband.
    Short,
    /// Long transforms for the lowest subbands and short ones above.
    Mixed,
}

/// The bands of one granule, in the order in which their values are stored. For short blocks,
/// a band of the first window is followed by the same band of the second and the third window.
#[derive(Clone, Debug)]
pub struct Bands {
    starts: [u16; MAX_BANDS + 1],
    count: usize,
    /// How many of the bands are long. They come first.
    pub long_count: usize,
}

impl Bands {
    pub fn new(rate_index: usize, blocks: Blocks) -> Bands {
        // Long and short bands meet at the start of the fourth short band.
        let (long_count, first_short) = match blocks {
            Blocks::Long => (LONG_BANDS, 13),
            Blocks::Short => (0, 0),
            Blocks::Mixed if rate_index < 3 => (8, 3),
            Blocks::Mixed => (6, 3),
        };
        let mut starts = [0; MAX_BANDS + 1];
        starts[..=long_count].copy_from_slice(&LONG[rate_index][..=long_count]);
        let mut count = long_count;
        for edges in SHORT[rate_index][first_short..].windows(2) {
            for _ in 0..3 {
                starts[count + 1] = starts[count] + edges[1] - edges[0];
                count += 1;
            }
        }
        debug_assert_eq!(starts[count] as usize, LINES);
        Bands {
            starts,
            count,
            long_count,
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// The first line of a band, or the end of the last one. Larger numbers give the end too.
    pub fn start(&self, band: usize) -> usize {
        self.starts[band.min(self.count)] as usize
    }

    pub fn range(&self, band: usize) -> std::ops::Range<usize> {
        self.start(band)..self.start(band + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_cover_every_line() {
        for rate_index in 0..9 {
            for (blocks, count) in [(Blocks::Long, 22), (Blocks::Short, 39)] {
                let bands = Bands::new(rate_index, blocks);
                assert_eq!(bands.count(), count);
                assert_eq!(bands.start(count), LINES);
            }
            let mixed = Bands::new(rate_index, Blocks::Mixed);
            assert_eq!(mixed.count(), mixed.long_count + 30);
            assert_eq!(mixed.start(mixed.count()), LINES);
            let subbands = if rate_index == 8 { 4 } else { 2 };
            assert_eq!(mixed.start(mixed.long_count), subbands * 18);
        }
    }
}
