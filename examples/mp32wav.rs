//! Converts an MP3 file to a WAV file with 16 bits per sample.

use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [input, output] = &args[..] else {
        return Err("usage: mp32wav <input.mp3> <output.wav>".into());
    };
    let audio = mp3_tracer::decode(&std::fs::read(input)?)?;

    let block = audio.channels * 2;
    let length = u32::try_from(audio.samples.len() * 2 + 36)? - 36;
    let mut wav = Vec::with_capacity(44 + length as usize);
    wav.extend(b"RIFF");
    wav.extend((length + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes()); // integer samples
    wav.extend(audio.channels.to_le_bytes());
    wav.extend(audio.sample_rate.to_le_bytes());
    wav.extend((audio.sample_rate * block as u32).to_le_bytes());
    wav.extend(block.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(length.to_le_bytes());
    for sample in mp3_tracer::to_i16(&audio.samples) {
        wav.extend(sample.to_le_bytes());
    }
    std::fs::write(output, wav)?;
    Ok(())
}
