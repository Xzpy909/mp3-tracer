//! The part of a frame that tells how to read its main data.

use crate::bands::{Bands, Blocks, LINES};
use crate::bit_reader::BitReader;
use crate::header::{Header, Version};

/// The shape of the long transforms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Normal,
    /// Comes before short blocks.
    Start,
    /// Comes after short blocks.
    Stop,
}

/// What the side information tells about one channel of one granule.
#[derive(Clone, Debug)]
pub struct Granule {
    /// The number of bits that the scale factors and the frequencies take.
    pub bit_length: usize,
    /// The number of lines that are coded in pairs. The ones above are coded in fours.
    pub paired_lines: usize,
    pub global_gain: u8,
    pub scale_compress: u16,
    pub blocks: Blocks,
    pub window: Window,
    /// Whether the lowest subbands use the normal window, whatever the others use.
    pub mixed: bool,
    pub bands: Bands,
    /// Where the second and the third region of the paired lines start.
    pub region_starts: [usize; 2],
    /// The Huffman table of each region.
    pub tables: [u8; 3],
    /// Lowers the volume of each short window.
    pub window_gains: [u8; 3],
    /// Adds a fixed curve to the scale factors.
    pub preemphasis: bool,
    /// Doubles the effect of the scale factors.
    pub coarse_scale: bool,
    /// The Huffman table of the lines that are coded in fours.
    pub quad_table: u8,
}

pub struct SideInfo {
    /// How many bytes before this frame its main data starts. Headers and side information don't
    /// count.
    pub main_data_begin: usize,
    /// For each channel, which groups of scale factors the second granule takes from the first.
    pub shared_scales: [[bool; 4]; 2],
    /// For each granule and channel. `None` if the values make no sense.
    pub granules: [[Option<Granule>; 2]; 2],
}

impl SideInfo {
    pub fn parse(data: &[u8], header: &Header) -> SideInfo {
        let mut bits = BitReader::new(data);
        let mut shared_scales = [[false; 4]; 2];
        let main_data_begin;
        if header.version == Version::Mpeg1 {
            main_data_begin = bits.read(9) as usize;
            bits.skip(if header.channels == 1 { 5 } else { 3 }); // private bits
            for groups in &mut shared_scales[..header.channels] {
                *groups = std::array::from_fn(|_| bits.read_flag());
            }
        } else {
            main_data_begin = bits.read(8) as usize;
            bits.skip(if header.channels == 1 { 1 } else { 2 }); // private bits
        }

        let mut granules = [[None, None], [None, None]];
        for granule in &mut granules[..header.granules()] {
            for channel in &mut granule[..header.channels] {
                *channel = Granule::parse(&mut bits, header);
            }
        }
        SideInfo {
            main_data_begin,
            shared_scales,
            granules,
        }
    }
}

impl Granule {
    /// Always reads the whole entry, so that the next one can be read even if this one is invalid.
    fn parse(bits: &mut BitReader, header: &Header) -> Option<Granule> {
        let is_mpeg1 = header.version == Version::Mpeg1;
        let bit_length = bits.read(12) as usize;
        let paired_lines = bits.read(9) as usize * 2;
        let global_gain = bits.read(8) as u8;
        let scale_compress = bits.read(if is_mpeg1 { 4 } else { 9 }) as u16;

        let mut blocks = Blocks::Long;
        let mut window = Window::Normal;
        let mut mixed = false;
        let mut tables = [0; 3];
        let mut window_gains = [0; 3];
        let mut is_valid = paired_lines <= LINES;
        let bands;
        let region_starts;
        if bits.read_flag() {
            let block_type = bits.read(2);
            mixed = bits.read_flag();
            for table in &mut tables[..2] {
                *table = bits.read(5) as u8;
            }
            for gain in &mut window_gains {
                *gain = bits.read(3) as u8;
            }
            match block_type {
                0 => is_valid = false,
                1 => window = Window::Start,
                2 if mixed => blocks = Blocks::Mixed,
                2 => blocks = Blocks::Short,
                _ => window = Window::Stop,
            }
            bands = Bands::new(header.rate_index, blocks);
            // There are only two regions, and the first one has a fixed size.
            let first_region = if blocks == Blocks::Short { 9 } else { 8 };
            region_starts = [bands.start(first_region), LINES];
        } else {
            for table in &mut tables {
                *table = bits.read(5) as u8;
            }
            let first_region = bits.read(4) as usize + 1;
            let second_region = bits.read(3) as usize + 1;
            bands = Bands::new(header.rate_index, blocks);
            region_starts = [
                bands.start(first_region),
                bands.start(first_region + second_region),
            ];
        }

        // In MPEG-2, the scale factors tell about the pre-emphasis.
        let preemphasis = is_mpeg1 && bits.read_flag();
        let coarse_scale = bits.read_flag();
        let quad_table = bits.read(1) as u8;
        is_valid.then_some(Granule {
            bit_length,
            paired_lines,
            global_gain,
            scale_compress,
            blocks,
            window,
            mixed,
            bands,
            region_starts,
            tables,
            window_gains,
            preemphasis,
            coarse_scale,
            quad_table,
        })
    }
}
