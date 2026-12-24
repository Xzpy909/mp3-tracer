//! Finds the frames in a file, and the notes that encoders leave about them.

use crate::header::{Header, HEADER_LENGTH};

/// Where a frame is in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameSpan {
    pub start: usize,
    pub length: usize,
}

impl FrameSpan {
    pub fn of<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        &data[self.start..self.end()]
    }

    pub fn end(&self) -> usize {
        self.start + self.length
    }
}

/// All frames of a file.
#[derive(Clone, Debug)]
pub struct Stream {
    /// The first header. The others have the same sample rate.
    pub header: Header,
    /// The most channels that a frame has.
    pub channels: usize,
    pub frames: Vec<FrameSpan>,
    /// The samples per channel to drop at the start, which the encoder added.
    pub skip: u64,
    /// The samples per channel that are left between the ones added at the start and the end.
    pub samples: u64,
}

/// The samples that every decoder adds at the start: 528 of the filters, and one more.
const DECODER_DELAY: u64 = 529;

/// The longest frame to look for in the free format. The highest rate that the standard allows
/// needs 2881 bytes.
const MAX_FREE_LENGTH: usize = 4096;

impl Stream {
    pub fn find(data: &[u8]) -> Option<Stream> {
        let data = &data[..end_of_audio(data)];
        let mut scanner = Scanner {
            data,
            stream_header: None,
            free_length: None,
        };
        let mut frames = Vec::new();
        let mut channels = 1;
        let mut position = 0;
        while let Some((span, header)) = scanner.next_frame(position) {
            position = span.end();
            channels = channels.max(header.channels);
            frames.push(span);
        }
        let header = scanner.stream_header?;

        let samples_per_frame = header.samples_per_frame() as u64;
        let notes = Notes::parse(&header, frames[0].of(data));
        if notes.is_some() {
            // This frame has no sound.
            frames.remove(0);
        }
        let mut samples = frames.len() as u64 * samples_per_frame;
        let mut skip = 0;
        if let Some(Notes {
            frame_count,
            added: Some((at_start, at_end)),
        }) = notes
        {
            let at_start = at_start + DECODER_DELAY;
            // If the end of the file is missing, so are the samples that were added there.
            let is_complete = frame_count.map_or(true, |count| count == frames.len() as u64);
            let at_end = if is_complete {
                at_end.saturating_sub(DECODER_DELAY)
            } else {
                0
            };
            if at_start + at_end <= samples {
                skip = at_start;
                samples -= at_start + at_end;
            }
        }
        Some(Stream {
            header,
            channels,
            frames,
            skip,
            samples,
        })
    }
}

struct Scanner<'a> {
    data: &'a [u8],
    /// The header of the first frame.
    stream_header: Option<Header>,
    /// The length of frames in the free format, without padding.
    free_length: Option<usize>,
}

impl Scanner<'_> {
    /// Finds the first frame from `position` on, which is where the frame before it ended.
    fn next_frame(&mut self, position: usize) -> Option<(FrameSpan, Header)> {
        let mut start = position;
        while start + HEADER_LENGTH <= self.data.len() {
            if let Some(length) = id3_length(&self.data[start..]) {
                start = start.saturating_add(length);
                continue;
            }
            // Other data can look like a header by chance. A frame is only sure if it comes right
            // after another one, or if others follow it.
            let followers = match self.stream_header {
                None => 2,
                Some(_) if start == position => 0,
                Some(_) => 1,
            };
            if let Some((length, header)) = self.frame_at(start, followers) {
                self.stream_header.get_or_insert(header);
                return Some((FrameSpan { start, length }, header));
            }
            start += 1;
            start += self.data[start..]
                .iter()
                .position(|&byte| byte == 0xff || byte == b'I')?;
        }
        None
    }

    /// Checks for a complete frame, with a number of others after it unless the file ends.
    fn frame_at(&mut self, start: usize, followers: usize) -> Option<(usize, Header)> {
        let first = Header::parse(self.data.get(start..)?)?;
        if self
            .stream_header
            .is_some_and(|header| !header.is_same_stream(&first))
        {
            return None;
        }
        let free_length = match first.bitrate {
            None => Some(
                self.free_length
                    .or_else(|| self.measure_free(start, &first))?,
            ),
            Some(_) => self.free_length,
        };
        let length_of = |header: &Header| match header.frame_length() {
            Some(length) => Some(length),
            None => Some(free_length? + header.padding_length()),
        };

        let first_length = length_of(&first)?;
        let mut position = start + first_length;
        for _ in 0..followers {
            if position >= self.data.len() {
                break;
            }
            let next = Header::parse(&self.data[position..])?;
            if !next.is_same_stream(&first) {
                return None;
            }
            position += length_of(&next)?;
        }
        if start + first_length > self.data.len() {
            return None;
        }
        if first.bitrate.is_none() {
            self.free_length = free_length;
        }
        Some((first_length, first))
    }

    /// Finds the length of a frame in the free format from where the next two start.
    fn measure_free(&self, start: usize, first: &Header) -> Option<usize> {
        let is_next = |position: usize| {
            let next = self.data.get(position..).and_then(Header::parse);
            next.filter(|next| next.is_same_stream(first) && next.bitrate.is_none())
        };
        (first.main_data_offset()..MAX_FREE_LENGTH).find(|length| {
            let second = start + length + first.padding_length();
            is_next(second).is_some_and(|next| {
                let third = second + length + next.padding_length();
                third >= self.data.len() || is_next(third).is_some()
            })
        })
    }
}

/// The length of the ID3v2 tag at the start of the data, if there is one.
fn id3_length(data: &[u8]) -> Option<usize> {
    let header = data.get(..10)?;
    if !header.starts_with(b"ID3") || header[6..].iter().any(|&byte| byte >= 0x80) {
        return None;
    }
    let length = header[6..]
        .iter()
        .fold(0, |sum, &byte| sum << 7 | byte as usize);
    let footer = if header[5] & 0x10 != 0 { 10 } else { 0 };
    Some(10 + length + footer)
}

/// Where the ID3v1 and APE tags at the end start.
fn end_of_audio(data: &[u8]) -> usize {
    let mut end = data.len();
    if end >= 128 && data[end - 128..].starts_with(b"TAG") {
        end -= 128;
    }
    if end >= 32 && data[end - 32..].starts_with(b"APETAGEX") {
        let field = |at: usize| u32::from_le_bytes(data[end - 32 + at..][..4].try_into().unwrap());
        let header = if field(20) & 1 << 31 != 0 { 32 } else { 0 };
        end = end.saturating_sub(field(12) as usize + header);
    }
    end
}

/// What encoders write into the first frame.
#[derive(Debug, PartialEq, Eq)]
struct Notes {
    /// The number of frames after this one.
    frame_count: Option<u64>,
    /// The samples per channel that the encoder added at the start and at the end.
    added: Option<(u64, u64)>,
}

impl Notes {
    fn parse(header: &Header, frame: &[u8]) -> Option<Notes> {
        // The notes take the place of the main data. They ignore the checksum.
        let start = HEADER_LENGTH + header.side_info_length();
        let notes = frame.get(start..)?;
        if !notes.starts_with(b"Xing") && !notes.starts_with(b"Info") {
            // The notes of another encoder always start here.
            let is_vbri = frame.get(HEADER_LENGTH + 32..)?.starts_with(b"VBRI");
            return is_vbri.then_some(Notes {
                frame_count: None,
                added: None,
            });
        }

        let field = |at: usize| {
            let bytes = notes.get(at..at + 4)?.try_into().unwrap();
            Some(u32::from_be_bytes(bytes))
        };
        let flags = field(4).unwrap_or(0);
        let mut position = 8;
        let mut frame_count = None;
        if flags & 1 != 0 {
            frame_count = field(position).map(u64::from);
            position += 4;
        }
        // The number of bytes, a table for seeking, and the quality.
        for (flag, length) in [(2, 4), (4, 100), (8, 4)] {
            if flags & flag != 0 {
                position += length;
            }
        }
        // LAME and FFmpeg add their name and more. The numbers have 12 bits each.
        let added = notes.get(position..position + 24).and_then(|extra| {
            let bytes = [0, extra[21], extra[22], extra[23]];
            let added = u32::from_be_bytes(bytes) as u64;
            // Some encoders write zeros because they don't know the numbers.
            let is_known = extra[0].is_ascii_alphabetic() && added != 0;
            is_known.then_some((added >> 12, added & 0xfff))
        });
        Some(Notes { frame_count, added })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_id3_tags() {
        assert_eq!(id3_length(b"ID3\x04\0\0\0\0\x02\x01rest"), Some(10 + 257));
        assert_eq!(id3_length(b"ID3\x04\0\x10\0\0\0\x01rest"), Some(21));
        assert_eq!(id3_length(b"ID3\x04\0\0\0\0\0\xff"), None);
        assert_eq!(id3_length(b"ID3"), None);
    }

    #[test]
    fn finds_the_end_before_tags() {
        let mut data = vec![1; 100];
        assert_eq!(end_of_audio(&data), 100);
        let mut footer = *b"APETAGEX\xd0\x07\0\0\x28\0\0\0\x01\0\0\0\0\0\0\x80\0\0\0\0\0\0\0\0";
        data.extend([0; 32 + 8]); // the header and one item
        data.extend(footer);
        assert_eq!(end_of_audio(&data), 100);
        data.extend(b"TAG");
        data.extend([0; 125]);
        assert_eq!(end_of_audio(&data), 100);
        footer[15] = 0xff; // longer than the file
        assert_eq!(end_of_audio(&footer), 0);
    }
}
