//! Decodes the frequencies of a granule, which are stored with Huffman codes.

use crate::bands::LINES;
use crate::bit_reader::BitReader;
use crate::huffman_tables::{PairCodes, PAIR_CODES, QUADS_A_CODES, QUADS_A_LENGTHS, TABLES};
use crate::side_info::Granule;
use std::sync::LazyLock;

/// Codes up to this length are found in one step, longer ones in two.
const FIRST_BITS: u32 = 9;

/// What the next bits stand for.
#[derive(Clone, Copy, Default)]
struct Entry {
    /// The decoded values, or where the second step starts in the table.
    value: u16,
    /// The bits to skip.
    length: u8,
    /// The number of bits to use for the second step, or 0 if there is none.
    next_bits: u8,
}

struct Decoder {
    entries: Vec<Entry>,
}

impl Decoder {
    /// Takes the value, the length and the bits of each code.
    fn new(codes: &[(u16, u32, u32)]) -> Decoder {
        let mut entries = vec![Entry::default(); 1 << FIRST_BITS];
        // The longest code of all that start with the same bits decides the size of a second step.
        let mut longest = [0; 1 << FIRST_BITS];
        for &(_, length, code) in codes {
            if length > FIRST_BITS {
                let start = &mut longest[(code >> (length - FIRST_BITS)) as usize];
                *start = length.max(*start);
            }
        }
        for (start, &length) in longest.iter().enumerate() {
            if length > 0 {
                entries[start] = Entry {
                    value: entries.len() as u16,
                    length: FIRST_BITS as u8,
                    next_bits: (length - FIRST_BITS) as u8,
                };
                entries.resize(
                    entries.len() + (1 << (length - FIRST_BITS)),
                    Entry::default(),
                );
            }
        }
        for &(value, length, code) in codes {
            let (first, bits, code, length) = if length <= FIRST_BITS {
                (0, FIRST_BITS, code, length)
            } else {
                let rest = length - FIRST_BITS;
                let link = entries[(code >> rest) as usize];
                let rest_code = code & ((1 << rest) - 1);
                (link.value as usize, link.next_bits as u32, rest_code, rest)
            };
            let first = first + ((code as usize) << (bits - length));
            entries[first..first + (1 << (bits - length))].fill(Entry {
                value,
                length: length as u8,
                next_bits: 0,
            });
        }
        Decoder { entries }
    }

    fn for_pairs(table: &PairCodes) -> Decoder {
        let codes: Vec<_> = (0..table.lengths.len())
            .map(|i| {
                let value = i / table.size * 16 + i % table.size;
                (value as u16, table.lengths[i] as u32, table.codes[i] as u32)
            })
            .collect();
        Decoder::new(&codes)
    }

    #[inline(always)]
    fn read(&self, bits: &mut BitReader) -> u16 {
        let mut entry = self.entries[bits.peek(FIRST_BITS) as usize];
        if entry.next_bits > 0 {
            bits.skip(FIRST_BITS);
            let next = bits.peek(entry.next_bits as u32);
            entry = self.entries[entry.value as usize + next as usize];
        }
        bits.skip(entry.length as u32);
        entry.value
    }
}

static PAIR_DECODERS: LazyLock<Vec<Decoder>> =
    LazyLock::new(|| PAIR_CODES.iter().map(Decoder::for_pairs).collect());

static QUAD_DECODERS: LazyLock<[Decoder; 2]> = LazyLock::new(|| {
    let first: Vec<_> = (0..16)
        .map(|i| {
            (
                i,
                QUADS_A_LENGTHS[i as usize] as u32,
                QUADS_A_CODES[i as usize] as u32,
            )
        })
        .collect();
    let second: Vec<_> = (0..16).map(|i| (i, 4, 15 - i as u32)).collect();
    [Decoder::new(&first), Decoder::new(&second)]
});

/// Reads the quantized value of each line, up to the bit at `end`. Returns how many lines have
/// values. The ones above are 0.
pub fn read_lines(
    bits: &mut BitReader,
    end: usize,
    granule: &Granule,
    lines: &mut [i16; LINES],
) -> usize {
    lines.fill(0);
    let mut line = 0;
    let region_ends = [granule.region_starts[0], granule.region_starts[1], LINES];
    for (region_end, table) in region_ends.into_iter().zip(granule.tables) {
        let region_end = region_end.min(granule.paired_lines);
        let Some((codes, extra_bits)) = TABLES[table as usize] else {
            line = line.max(region_end);
            continue;
        };
        let decoder = &PAIR_DECODERS[codes as usize];
        while line < region_end {
            let pair = decoder.read(bits);
            let first = read_value(bits, pair >> 4, extra_bits);
            let second = read_value(bits, pair & 15, extra_bits);
            if bits.position() > end {
                return line; // The data is damaged.
            }
            lines[line] = first;
            lines[line + 1] = second;
            line += 2;
        }
    }

    let decoder = &QUAD_DECODERS[granule.quad_table as usize];
    while line + 4 <= LINES && bits.position() < end {
        let quad = decoder.read(bits);
        let values: [i16; 4] = std::array::from_fn(|i| read_value(bits, quad >> (3 - i) & 1, 0));
        // Some encoders fill the end of the granule with bits that are not a whole code.
        if bits.position() > end {
            break;
        }
        lines[line..line + 4].copy_from_slice(&values);
        line += 4;
    }
    line
}

/// Reads what follows the code of a value: the rest of a large one, and the sign.
#[inline(always)]
fn read_value(bits: &mut BitReader, value: u16, extra_bits: u8) -> i16 {
    let mut value = value as i16;
    if value == 0 {
        return 0;
    }
    if value == 15 && extra_bits > 0 {
        value += bits.read(extra_bits as u32) as i16;
    }
    if bits.read_flag() {
        -value
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_is_found() {
        for (table, decoder) in PAIR_CODES.iter().zip(PAIR_DECODERS.iter()) {
            assert_eq!(table.lengths.len(), table.size * table.size);
            for (i, (&length, &code)) in table.lengths.iter().zip(table.codes).enumerate() {
                let bytes = ((code as u32) << (32 - length)).to_be_bytes();
                let mut bits = BitReader::new(&bytes);
                let value = decoder.read(&mut bits) as usize;
                assert_eq!((value / 16, value % 16), (i / table.size, i % table.size));
                assert_eq!(bits.position(), length as usize);
            }
        }
    }

    #[test]
    fn codes_leave_no_gaps() {
        // Every sequence of bits starts with a code if the lengths add up to exactly 1.
        let quads: &[u8] = &QUADS_A_LENGTHS;
        for lengths in PAIR_CODES.iter().map(|t| t.lengths).chain([quads]) {
            let sum: u32 = lengths.iter().map(|&length| 1 << (20 - length)).sum();
            assert_eq!(sum, 1 << 20);
        }
    }
}
