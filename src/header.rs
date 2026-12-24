//! The four bytes that every frame starts with.

/// The number of bytes in a header.
pub const HEADER_LENGTH: usize = 4;

/// The generations of the format. They differ in sample rates and in the length of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    /// ISO/IEC 11172-3: 32 to 48 kHz.
    Mpeg1,
    /// ISO/IEC 13818-3: 16 to 24 kHz.
    Mpeg2,
    /// An unofficial extension of MPEG-2 for 8 to 12 kHz.
    Mpeg25,
}

/// How the two channels of a frame depend on each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JointStereo {
    /// The channels hold the sum and the difference of left and right.
    pub mid_side: bool,
    /// High frequencies hold one signal and its direction.
    pub intensity: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub version: Version,
    has_checksum: bool,
    /// In kbit/s, or `None` for the "free format" with a rate that the header doesn't tell.
    pub bitrate: Option<u32>,
    /// 0 to 8, from 44.1 kHz of MPEG-1 to 8 kHz of MPEG-2.5. Selects the scale factor bands.
    pub rate_index: usize,
    padding: bool,
    pub channels: usize,
    pub joint_stereo: JointStereo,
}

const SAMPLE_RATES: [u32; 9] = [44100, 48000, 32000, 22050, 24000, 16000, 11025, 12000, 8000];

const BITRATES_MPEG1: [u32; 14] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
];
const BITRATES_MPEG2: [u32; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

impl Header {
    /// Reads the header at the start of `data`, or returns `None` if there is no valid one of
    /// Layer III.
    pub fn parse(data: &[u8]) -> Option<Header> {
        let bytes: [u8; HEADER_LENGTH] = data.get(..HEADER_LENGTH)?.try_into().unwrap();
        if bytes[0] != 0xff || bytes[1] & 0xe0 != 0xe0 {
            return None;
        }
        let version = match (bytes[1] >> 3) & 3 {
            0 => Version::Mpeg25,
            2 => Version::Mpeg2,
            3 => Version::Mpeg1,
            _ => return None,
        };
        let layer = (bytes[1] >> 1) & 3;
        if layer != 1 {
            return None;
        }
        let bitrates = match version {
            Version::Mpeg1 => &BITRATES_MPEG1,
            _ => &BITRATES_MPEG2,
        };
        let bitrate = match bytes[2] >> 4 {
            0 => None,
            index => Some(*bitrates.get(index as usize - 1)?),
        };
        let rate = (bytes[2] >> 2) & 3;
        if rate == 3 {
            return None;
        }
        let first_rate = match version {
            Version::Mpeg1 => 0,
            Version::Mpeg2 => 3,
            Version::Mpeg25 => 6,
        };
        let mode = bytes[3] >> 6;
        let is_joint = mode == 1;
        Some(Header {
            version,
            has_checksum: bytes[1] & 1 == 0,
            bitrate,
            rate_index: first_rate + rate as usize,
            padding: bytes[2] & 2 != 0,
            channels: if mode == 3 { 1 } else { 2 },
            joint_stereo: JointStereo {
                mid_side: is_joint && bytes[3] & 0x20 != 0,
                intensity: is_joint && bytes[3] & 0x10 != 0,
            },
        })
    }

    pub fn sample_rate(&self) -> u32 {
        SAMPLE_RATES[self.rate_index]
    }

    /// A frame holds one or two granules of 576 samples per channel.
    pub fn granules(&self) -> usize {
        match self.version {
            Version::Mpeg1 => 2,
            _ => 1,
        }
    }

    pub fn samples_per_frame(&self) -> usize {
        576 * self.granules()
    }

    pub fn padding_length(&self) -> usize {
        self.padding as usize
    }

    /// The length of the whole frame in bytes, or `None` for the free format.
    pub fn frame_length(&self) -> Option<usize> {
        let bits_per_sample_rate = self.samples_per_frame() as u32 / 8 * 1000 * self.bitrate?;
        Some((bits_per_sample_rate / self.sample_rate()) as usize + self.padding_length())
    }

    /// The length of the header and the checksum, if there is one.
    pub fn side_info_offset(&self) -> usize {
        HEADER_LENGTH + if self.has_checksum { 2 } else { 0 }
    }

    pub fn side_info_length(&self) -> usize {
        match (self.version, self.channels) {
            (Version::Mpeg1, 1) => 17,
            (Version::Mpeg1, _) => 32,
            (_, 1) => 9,
            _ => 17,
        }
    }

    /// Where the main data starts in the frame.
    pub fn main_data_offset(&self) -> usize {
        self.side_info_offset() + self.side_info_length()
    }

    /// Whether frames with these headers can follow each other in a file. The number of channels
    /// and the bitrate may change.
    pub fn is_same_stream(&self, other: &Header) -> bool {
        self.rate_index == other.rate_index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_headers() {
        let header = Header::parse(&[0xff, 0xfb, 0x92, 0x64]).unwrap();
        assert_eq!(header.version, Version::Mpeg1);
        assert_eq!(header.bitrate, Some(128));
        assert_eq!(header.sample_rate(), 44100);
        assert_eq!(header.frame_length(), Some(418));
        assert_eq!(header.channels, 2);
        assert!(header.joint_stereo.mid_side && !header.joint_stereo.intensity);
        assert_eq!(header.main_data_offset(), 36);

        let header = Header::parse(&[0xff, 0xf2, 0x40, 0xc0]).unwrap();
        assert_eq!(header.version, Version::Mpeg2);
        assert_eq!((header.sample_rate(), header.channels), (22050, 1));
        assert_eq!(header.frame_length(), Some(104));
        assert_eq!(header.main_data_offset(), 15);
    }

    #[test]
    fn rejects_other_data() {
        assert!(Header::parse(&[0xff, 0xfb, 0x92]).is_none());
        assert!(Header::parse(&[0xff, 0x1b, 0x92, 0x64]).is_none()); // no sync
        assert!(Header::parse(&[0xff, 0xeb, 0x92, 0x64]).is_none()); // reserved version
        assert!(Header::parse(&[0xff, 0xfd, 0x92, 0x64]).is_none()); // Layer II
        assert!(Header::parse(&[0xff, 0xfb, 0xf2, 0x64]).is_none()); // invalid bitrate
        assert!(Header::parse(&[0xff, 0xfb, 0x9e, 0x64]).is_none()); // invalid sample rate
    }
}
