# Experimental visualizer FFT

RustFFT remains the default. The prototype with the resampler linked was
larger and slower (1,443,744 vs 1,367,616 bytes and 7.7 vs 1.7 µs per
1024-sample frame). The resampler still needs RustFFT.

For a native build, put Blood 0.0.23 on PATH and add `--features blood-fft`
to the app's Cargo command. The build uses the local toolchain and writes
the static library into Cargo's output directory. Only the visualizer's
256, 512, 1024 and 2048 sample transforms use Blood. Other sizes and
failed calls use RustFFT. Each call registers and leaves its current thread.

Both backends use the latest complete window in a drain. Partial samples
share the RustFFT scratch buffer between transforms. An all-zero window
skips the transform but still updates the reference levels and room noise
estimate. Quiet nonzero input follows the normal signal path.

Run from this directory to test the app's visualizer source without Tauri,
a microphone or models. The first command requires only Rust and Cargo.

```sh
cargo test --locked
cargo test --locked --features blood-fft
```

For a one-off run with Python 3, use these commands from the repository root.
The second command also requires Blood 0.0.23 on PATH.

```sh
bun run test:spectrum:temp --offline
bun run test:spectrum:temp --offline --features blood-fft
```

You can also run `python3 scripts/test_spectrum.py` with the same arguments.
Omit `--offline` if Cargo needs to fetch dependencies. The script runs
`cargo test --locked --lib` and forwards test filters and options. It reserves
the manifest, output directories and Cargo configuration for isolation.

Each run disables test debug info and incremental compilation and removes
its temporary build and target directories on success or failure. Cargo's
registry and Git caches remain available. Use the direct Cargo commands
above for debugging or repeated runs that reuse compiled dependencies.
