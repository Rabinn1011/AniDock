//! Build script: packs the dock's two release exes into the installer, and puts the icon and
//! version info into anidock-setup.exe (the dock's tools/exe_icon.rs, shared).
//!
//! The exes come from the folder in the `ANIDOCK_PAYLOAD` environment variable, which
//! tools/package.ps1 sets after building them. Without it (a plain `cargo build` or
//! `cargo test`), the installer is built with nothing inside and says so when run: that keeps
//! the workspace buildable before any release exe exists.
//!
//! Pack format (`payload.bin`, read by src/payload.rs): "ADPK", the file count (u32), then per
//! file: name length (u16), name (UTF-8), size (u32), packed size (u32), the packed bytes
//! (zlib, which carries a checksum: a damaged download is caught, not installed).

#[path = "../src/brand.rs"]
mod brand;
#[path = "../tools/exe_icon.rs"]
mod exe_icon;
// Shared with the dock; the build uses only part of it.
#[allow(dead_code)]
#[path = "../src/ui/logo.rs"]
mod logo;

use std::path::PathBuf;

fn main() {
    for file in [
        "build.rs",
        "../src/brand.rs",
        "../src/ui/logo.rs",
        "../tools/exe_icon.rs",
        "../Cargo.toml",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    println!("cargo:rerun-if-env-changed=ANIDOCK_PAYLOAD");

    let description = format!("{} Setup", brand::NAME);
    exe_icon::embed(&format!("{}.exe", brand::SETUP_EXE), &description);
    same_version_as_the_dock();

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(out.join("payload.bin"), payload()).expect("writing payload.bin");
}

/// The installer installs the dock of its own version (it's shown, and written into Apps &
/// features): the two Cargo.toml versions have to move together.
fn same_version_as_the_dock() {
    let dock = std::fs::read_to_string("../Cargo.toml").expect("reading ../Cargo.toml");
    let version = dock
        .lines()
        .find_map(|l| l.trim().strip_prefix("version = \""))
        .and_then(|rest| rest.split('"').next())
        .expect("no version in ../Cargo.toml");
    let ours = std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    assert_eq!(
        version, ours,
        "setup/Cargo.toml's version must be the dock's (Cargo.toml): change both"
    );
}

fn payload() -> Vec<u8> {
    let mut out = b"ADPK".to_vec();
    let Some(dir) = std::env::var_os("ANIDOCK_PAYLOAD") else {
        out.extend_from_slice(&0u32.to_le_bytes());
        return out;
    };
    let dir = PathBuf::from(dir);
    let names = [
        format!("{}.exe", brand::EXE),
        format!("{}.exe", brand::SETTINGS_EXE),
    ];
    out.extend_from_slice(&(names.len() as u32).to_le_bytes());
    for name in &names {
        let path = dir.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        let data = std::fs::read(&path)
            .unwrap_or_else(|e| panic!("ANIDOCK_PAYLOAD: can't read {}: {e}", path.display()));
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(&data, 10);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        out.extend_from_slice(&packed);
    }
    out
}
