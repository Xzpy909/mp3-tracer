//! Reads bits, most significant first.

/// A position in a slice of bytes. Past the end of the slice, it reads zeros.
pub struct BitReader<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        BitReader { data, position: 0 }
    }

    /// Starts at the given bit instead of the first one.
    pub fn at(data: &'a [u8], position: usize) -> Self {
        BitReader { data, position }
    }

    /// The number of bits before the next one to read.
    pub fn position(&self) -> usize {
        self.position
    }

    /// The next `count` bits, without moving past them. `count` is from 1 to 32.
    #[inline]
    pub fn peek(&self, count: u32) -> u32 {
        debug_assert!((1..=32).contains(&count));
        let start = self.position / 8;
        let window = match self.data.get(start..start + 8) {
            Some(bytes) => u64::from_be_bytes(bytes.try_into().unwrap()),
            None => self.last_bytes(start),
        };
        ((window << (self.position % 8)) >> (64 - count)) as u32
    }

    #[cold]
    fn last_bytes(&self, start: usize) -> u64 {
        let mut bytes = [0; 8];
        if let Some(rest) = self.data.get(start..) {
            let length = rest.len().min(8);
            bytes[..length].copy_from_slice(&rest[..length]);
        }
        u64::from_be_bytes(bytes)
    }

    #[inline]
    pub fn skip(&mut self, count: u32) {
        self.position += count as usize;
    }

    /// Reads up to 32 bits.
    #[inline]
    pub fn read(&mut self, count: u32) -> u32 {
        if count == 0 {
            return 0;
        }
        let value = self.peek(count);
        self.skip(count);
        value
    }

    #[inline]
    pub fn read_flag(&mut self) -> bool {
        self.read(1) == 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_across_bytes_and_past_the_end() {
        let mut bits = BitReader::new(&[0b1010_0101, 0xff, 0x01]);
        assert_eq!(bits.read(3), 0b101);
        assert_eq!(bits.read(0), 0);
        assert_eq!(bits.read(7), 0b0010111);
        assert!(bits.read_flag());
        assert_eq!(bits.peek(13), 0b1_1111_0000_0001);
        assert_eq!(bits.read(15), 0b111_1100_0000_0100);
        assert_eq!(bits.position(), 26);
        assert_eq!(bits.read(32), 0);
    }
}
