//! Decodes the frames one after the other.

use crate::bands::LINES;
use crate::bit_reader::BitReader;
use crate::header::Header;
use crate::huffman;
use crate::hybrid::{self, Subbands, SLOTS, SUBBANDS};
use crate::requantize::requantize;
use crate::scale_factors::ScaleFactors;
use crate::side_info::{Granule, SideInfo};
use crate::stereo;
use crate::synthesis::Synthesis;

/// How far the main data of a frame can reach back into the frames before it, in bytes.
pub const MAX_MAIN_DATA_BEGIN: usize = 511;

/// What one channel keeps from one granule to the next.
#[derive(Clone)]
struct Channel {
    overlap: Subbands,
    synthesis: Synthesis,
}

impl Channel {
    fn new() -> Channel {
        Channel {
            overlap: [[0.0; SLOTS]; SUBBANDS],
            synthesis: Synthesis::new(),
        }
    }
}

/// The lines of one channel, ready for the transforms.
struct Spectrum {
    lines: [f32; LINES],
    scales: ScaleFactors,
}

pub struct FrameDecoder {
    /// The end of the main data of the frames before, then the one of this frame.
    main_data: Vec<u8>,
    channels: [Channel; 2],
}

impl FrameDecoder {
    pub fn new() -> FrameDecoder {
        FrameDecoder {
            main_data: Vec::new(),
            channels: [Channel::new(), Channel::new()],
        }
    }

    /// Takes the main data of a frame without decoding it, for the frames that come after.
    pub fn feed(&mut self, header: &Header, frame: &[u8]) {
        let surplus = self.main_data.len().saturating_sub(MAX_MAIN_DATA_BEGIN);
        self.main_data.drain(..surplus);
        let main_data = frame.get(header.main_data_offset()..).unwrap_or(&[]);
        self.main_data.extend_from_slice(main_data);
    }

    /// Forgets the main data of the frames before, because something is missing after them.
    pub fn forget_main_data(&mut self) {
        self.main_data.clear();
    }

    /// Decodes a frame. The samples of `output_channels` channels alternate in `output`, which
    /// has the right length for them. If the frame has only one channel, both get the same.
    /// What can't be decoded becomes silence.
    pub fn decode(
        &mut self,
        header: &Header,
        frame: &[u8],
        output: &mut [f32],
        output_channels: usize,
    ) {
        self.feed(header, frame);
        let new_length = frame.len().saturating_sub(header.main_data_offset());
        let side_info = frame.get(header.side_info_offset()..).unwrap_or(&[]);
        let side_info = SideInfo::parse(side_info, header);
        // The start is missing if this is the first frame, or if one before is damaged.
        let start = (self.main_data.len() - new_length).checked_sub(side_info.main_data_begin);

        let mut position = start.unwrap_or(0) * 8;
        let mut first_scales = [None, None];
        let granules = &side_info.granules[..header.granules()];
        let outputs = output.chunks_exact_mut(LINES * output_channels);
        for (granule, output) in granules.iter().zip(outputs) {
            let mut spectra = [None, None];
            for channel in 0..header.channels {
                let Some(info) = &granule[channel] else {
                    // Without its length, nothing after it can be found.
                    position = self.main_data.len() * 8;
                    continue;
                };
                let end = position + info.bit_length;
                if start.is_some() && end <= self.main_data.len() * 8 {
                    let shared = first_scales[channel]
                        .as_ref()
                        .map(|first| (first, side_info.shared_scales[channel]));
                    let mut bits = BitReader::at(&self.main_data, position);
                    let scales = ScaleFactors::read(&mut bits, header, info, channel, shared);
                    first_scales[channel] = Some(scales.clone());
                    spectra[channel] = Some(read_spectrum(&mut bits, end, info, scales));
                }
                position = end;
            }

            if let ([Some(left), Some(right)], Some(info)) = (&mut spectra, &granule[1]) {
                let joint = header.joint_stereo;
                if joint.mid_side || joint.intensity {
                    let lines = [&mut left.lines, &mut right.lines];
                    stereo::apply(joint, header.version, &info.bands, &right.scales, lines);
                }
            }

            for (channel, state) in self.channels[..header.channels].iter_mut().enumerate() {
                let mut subbands = [[0.0; SLOTS]; SUBBANDS];
                match (&mut spectra[channel], &granule[channel]) {
                    (Some(spectrum), Some(info)) => hybrid::transform(
                        info,
                        &mut spectrum.lines,
                        &mut state.overlap,
                        &mut subbands,
                    ),
                    _ => hybrid::finish(&mut state.overlap, &mut subbands),
                }
                let output = &mut output[channel..];
                state.synthesis.run(&mut subbands, output, output_channels);
            }
            if header.channels == 1 && output_channels == 2 {
                for pair in output.chunks_exact_mut(2) {
                    pair[1] = pair[0];
                }
                // The next frame may have two channels.
                self.channels[1] = self.channels[0].clone();
            }
        }
    }
}

fn read_spectrum(
    bits: &mut BitReader,
    end: usize,
    info: &Granule,
    scales: ScaleFactors,
) -> Spectrum {
    let mut values = [0; LINES];
    let mut lines = [0.0; LINES];
    let count = if bits.position() <= end {
        huffman::read_lines(bits, end, info, &mut values)
    } else {
        0
    };
    requantize(&values, count, info, &scales, &mut lines);
    Spectrum { lines, scales }
}
