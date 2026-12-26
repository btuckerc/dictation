#[cfg(feature = "blood-fft")]
mod build_fft;

fn main() {
    #[cfg(feature = "blood-fft")]
    build_fft::compile(".");
}
