use std::{env, path::PathBuf, process::Command};

pub fn compile(package: &str) {
    assert_eq!(
        env::var("HOST"),
        env::var("TARGET"),
        "blood-fft requires a native build"
    );
    println!("cargo:rerun-if-changed={package}/main.blood");
    println!("cargo:rerun-if-changed={package}/package.blood");
    println!("cargo:rerun-if-changed={package}/build_fft.rs");
    println!("cargo:rerun-if-env-changed=BLOOD_CACHE_DIR");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    let status = Command::new("blood")
        .current_dir(package)
        .env("BLOOD_TOOLCHAIN", "local")
        .args([
            "build",
            "spectrum",
            "--emit",
            "staticlib",
            "--release",
            "--opt",
            "3",
            "-o",
        ])
        .arg(out.join("libspectrum.a"))
        .status()
        .expect("blood-fft requires Blood 0.0.24 on PATH");
    assert!(status.success(), "Blood FFT build failed");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=spectrum");
}
