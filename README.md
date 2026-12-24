<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/mp3-tracer-logo-dark.svg">
    <img src="assets/mp3-tracer-logo-light.svg" alt="mp3-tracer" width="480">
  </picture>
</p>

# mp3-tracer

An MP3 decoder in pure Rust, with no dependencies and no `unsafe` code.

```rust
let audio = mp3_tracer::decode(&mp3)?;
println!("{} Hz, {} channels", audio.sample_rate, audio.channels);
play(&audio.samples); // f32, left and right alternate
```

`Decoder` gives the samples in small parts and can jump to any place. A jump is exact: what follows
is the same as without it.

```rust
let mut decoder = mp3_tracer::Decoder::new(mp3)?;
println!("{:?}", decoder.info().duration());
decoder.seek(30 * decoder.info().sample_rate as u64); // skip 30 seconds
while let Some(samples) = decoder.next_chunk() {
    play(samples);
}
```

- It reads MPEG-1, MPEG-2 and MPEG-2.5 Layer III, from 8 to 48 kHz, with constant, variable or "free"
  bitrates. Layers I and II (`.mp1` and `.mp2`) are not supported.
- The whole file must be in memory, as `&[u8]`, `Vec<u8>` or `Arc<[u8]>` for example. The duration
  is exact, because the decoder looks at the start of every frame.
- The silence that encoders add at the start and at the end is left out if the file tells how long it
  is, so albums play without gaps.
- Damaged parts become silence or are left out. The only error is a file without any MP3 frames.
- ID3 and APE tags are skipped, not read.

`to_i16` converts the samples to 16-bit integers.

To try it on a file:

```
cargo run --release --example mp32wav -- input.mp3 output.wav
```

## Compared with other decoders

The output was compared with FFmpeg, mpg123, madplay and minimp3 on files from LAME and Shine at all
nine sample rates. The largest difference was 0.2 steps of 16-bit audio.

The Layer III test files that come with minimp3 give the same 16-bit samples as their reference
output, except for rounding (at most 1), unless they are damaged on purpose. Where a file changes from
one channel to two, one frame differs, because this decoder joins them without a click.

With MPEG-2 files that use intensity stereo, which are rare, all of these decoders give different
results. This one follows the reference output of the test files.

Decoding a stereo file of 5 minutes took 0.3 s with one thread of a cloud machine. minimp3 took 0.22 s.

## Tests

`cargo test` compares decoded files with the signals that they were made from. To check with FFmpeg
as well, install its command line tool and run `cargo test -- --ignored`.

## License

MIT or Apache 2.0, at your option. The code is original. The constant tables are the ones that the
standard (ISO/IEC 11172-3 and 13818-3) defines. The values of the Huffman codes were taken from
minimp3 and the ones of the synthesis window from puremp3, which are both available under CC0.
