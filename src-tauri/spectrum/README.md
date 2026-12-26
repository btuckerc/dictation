# Experimental visualizer FFT

RustFFT remains the default. The prototype with the resampler linked was
larger and slower (1,443,744 vs 1,367,616 bytes and 7.7 vs 1.7 µs per
1024-sample frame). The resampler still needs RustFFT.

For a native build, put Blood 0.0.23 on PATH and add `--features blood-fft`
to the app's Cargo command. The build uses the local toolchain and writes
the static library into Cargo's output directory. Only the visualizer's
256, 512, 1024 and 2048 sample transforms use Blood. Other sizes and
failed calls use RustFFT. Each call registers and leaves its current thread.

Run from this directory to test the app's visualizer source without Tauri,
a microphone or models. The first command requires only Rust and Cargo.

```sh
cargo test --locked
cargo test --locked --features blood-fft
```
