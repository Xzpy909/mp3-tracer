//! Decodes a file in parts.

use crate::frame::{FrameDecoder, MAX_MAIN_DATA_BEGIN};
use crate::header::Header;
use crate::stream::Stream;
use crate::{DecodeError, Info};

/// How many frames before the first one to play must be decoded, so that the result is the same as
/// without a jump. In MPEG-2, a frame has just one granule, and two are needed.
const WARM_UP_FRAMES: usize = 2;

/// Decodes a file step by step.
///
/// The decoder takes the whole file as bytes, for example as `&[u8]`, `Vec<u8>` or `Arc<[u8]>`.
///
/// The samples that encoders add at the start and at the end are left out if the file tells how many
/// there are, so that albums play without gaps. Damaged parts become silence. Frames with another
/// sample rate than the first one are left out. If only some frames have two channels, the others
/// repeat their one channel.
///
/// ```no_run
/// let mut decoder = mp3_tracer::Decoder::new(std::fs::read("song.mp3")?)?;
/// decoder.seek(30 * decoder.info().sample_rate as u64); // Skip 30 seconds.
/// while let Some(samples) = decoder.next_chunk() {
///     // Play the samples.
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Decoder<D> {
    data: D,
    stream: Stream,
    info: Info,
    frames: FrameDecoder,
    /// The number of samples per channel before the next chunk.
    position: u64,
    /// The next frame, if the decoder has already seen the ones before it.
    ready_frame: Option<usize>,
    output: Vec<f32>,
}

impl<D: AsRef<[u8]>> Decoder<D> {
    /// Finds all frames in the data. This is quick, as it only looks at the start of each.
    pub fn new(data: D) -> Result<Self, DecodeError> {
        let stream = Stream::find(data.as_ref()).ok_or(DecodeError::NotMp3)?;
        let sample_rate = stream.header.sample_rate();
        let samples_per_frame = stream.header.samples_per_frame();
        let bytes: u64 = stream.frames.iter().map(|frame| frame.length as u64).sum();
        let all_samples = (stream.frames.len() * samples_per_frame).max(1) as u64;
        let info = Info {
            sample_rate,
            channels: stream.channels as u16,
            samples: stream.samples,
            bitrate: (bytes * 8 * sample_rate as u64 / all_samples) as u32,
        };
        Ok(Decoder {
            data,
            info,
            frames: FrameDecoder::new(),
            position: 0,
            ready_frame: None,
            output: vec![0.0; samples_per_frame * stream.channels],
            stream,
        })
    }

    /// The properties of the file.
    pub fn info(&self) -> Info {
        self.info
    }

    /// The place of the next sample, counted for one channel from the start of the audio.
    pub fn position(&self) -> u64 {
        self.position
    }

    /// Jumps to a sample, counted for one channel from the start of the audio. What follows is
    /// exactly what would have come there without the jump. Beyond the end, there are no samples.
    pub fn seek(&mut self, sample: u64) {
        self.position = sample.min(self.info.samples);
    }

    /// Decodes the next samples, or returns `None` at the end. A chunk has 1 to 1152 samples per
    /// channel. 1.0 is the full volume, and loud files can go a little beyond that. If there are two
    /// channels, left and right alternate.
    pub fn next_chunk(&mut self) -> Option<&[f32]> {
        if self.position >= self.info.samples {
            return None;
        }
        let samples_per_frame = self.stream.header.samples_per_frame() as u64;
        let position = self.stream.skip + self.position;
        let frame = (position / samples_per_frame) as usize;
        if self.ready_frame != Some(frame) {
            self.prepare(frame);
        }
        self.decode_frame(frame);
        self.ready_frame = Some(frame + 1);

        let start = position % samples_per_frame;
        let count = (samples_per_frame - start).min(self.info.samples - self.position);
        self.position += count;
        let channels = self.info.channels as usize;
        let start = start as usize * channels;
        Some(&self.output[start..start + count as usize * channels])
    }

    /// Brings the decoder into the state that it has before the given frame.
    fn prepare(&mut self, frame: usize) {
        self.frames = FrameDecoder::new();
        let first_decoded = frame.saturating_sub(WARM_UP_FRAMES);
        // The first frame to decode can need data from several frames before it.
        let mut first_fed = first_decoded;
        let mut available = 0;
        while first_fed > 0 && available < MAX_MAIN_DATA_BEGIN {
            first_fed -= 1;
            if let Some((header, data)) = self.frame(first_fed) {
                available += data.len().saturating_sub(header.main_data_offset());
            }
        }
        for index in first_fed..first_decoded {
            self.check_gap(index);
            let data = self.stream.frames[index].of(self.data.as_ref());
            if let Some(header) = Header::parse(data) {
                self.frames.feed(&header, data);
            }
        }
        for index in first_decoded..frame {
            self.decode_frame(index);
        }
    }

    fn frame(&self, index: usize) -> Option<(Header, &[u8])> {
        let data = self.stream.frames[index].of(self.data.as_ref());
        Some((Header::parse(data)?, data))
    }

    fn decode_frame(&mut self, index: usize) {
        self.check_gap(index);
        let data = self.stream.frames[index].of(self.data.as_ref());
        // The header was valid before. It only differs if the data has changed since then.
        if let Some(header) = Header::parse(data) {
            let channels = self.info.channels as usize;
            self.frames
                .decode(&header, data, &mut self.output, channels);
        }
    }

    /// If a frame doesn't come right after the one before, a damaged one is probably missing. What
    /// the next frames need from it must not be taken from older ones.
    fn check_gap(&mut self, index: usize) {
        let frames = &self.stream.frames;
        if index > 0 && frames[index - 1].end() != frames[index].start {
            self.frames.forget_main_data();
        }
    }
}
