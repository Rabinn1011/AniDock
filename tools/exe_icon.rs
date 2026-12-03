//! Build time (both build scripts): the exe's icon and version info, written as a compiled
//! resource file (`.res`) that the linker puts into the exe (8.5). No resource compiler: the
//! format is simple, and the MSVC linker takes a `.res` file as it is.
//!
//! The icon is drawn from the logo's data (src/ui/logo.rs, the same as the Start button and the
//! tray), so it can't drift from them. Explorer, Task Manager, Alt+Tab, the settings window's
//! title bar and the dock itself (for the settings window) all read it from the exe. The version
//! info's description is the name Task Manager shows ("AniDock" instead of "anidock.exe").
//!
//! Resource file layout: a list of entries, each a header (type, name, language) then its data,
//! 4-byte aligned. Icons are one `RT_ICON` entry per size and an `RT_GROUP_ICON` listing them —
//! the same pieces an .ico file has, split up.

use std::path::{Path, PathBuf};

/// The icon's look (user's pick from the design canvas, 8.5).
struct Look {
    /// The mark's colour (0xRRGGBB).
    mark: u32,
    /// How much of the icon's width the mark fills.
    fill: f32,
    /// A rounded square behind the mark: colour and corner radius (share of the width).
    plate: Option<(u32, f32)>,
}

/// "Navy plate" (user's pick of three: bare mark, navy plate, blue plate): the dock's accent on
/// a deep navy rounded square — reads on light and dark, the white highlight stays.
const LOOK: Look = Look {
    mark: 0x8AB4FF,
    fill: 0.72,
    plate: Some((0x1C2541, 0.22)),
};

/// The sizes Windows asks for: title bars and lists 16–24 (at 100–150%), Explorer and
/// Alt+Tab 32–64, Explorer's large views and the Start menu 256.
const SIZES: [usize; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

/// Resource types (winuser.h).
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;

/// Write the `.res` for an exe called `exe` ("anidock.exe") that people know as `description`,
/// and tell Cargo to link it into the crate's programs.
pub fn embed(exe: &str, description: &str) {
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let res = out.join("app.res");
    std::fs::write(&res, resources(exe, description)).expect("writing app.res");
    link(&res);
}

fn link(res: &Path) {
    // Only programs get it (not the test runner): the icon is the exe's.
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

/// The whole `.res` file.
fn resources(exe: &str, description: &str) -> Vec<u8> {
    let mut res = Vec::new();
    // A `.res` file starts with an empty entry (it marks the file as 32-bit).
    entry(&mut res, 0, 0, 0, &[]);
    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes()); // reserved
    group.extend_from_slice(&1u16.to_le_bytes()); // 1 = icon (2 would be a cursor)
    group.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
    for (i, &size) in SIZES.iter().enumerate() {
        let id = i as u16 + 1;
        let pixels = icon_pixels(size);
        // Big images as PNG (Windows reads PNG icons since Vista; a 256 px bitmap would be
        // 260 KB), small ones as bitmaps, which every reader understands.
        let image = if size >= 256 {
            png(size, &pixels)
        } else {
            bitmap(size, &pixels)
        };
        // Its line in the group: width, height (0 = 256), colours (0 = more than 256),
        // reserved, planes, bits per pixel, data size, the RT_ICON entry's ID.
        let side = if size >= 256 { 0 } else { size as u8 };
        group.extend_from_slice(&[side, side, 0, 0]);
        group.extend_from_slice(&1u16.to_le_bytes());
        group.extend_from_slice(&32u16.to_le_bytes());
        group.extend_from_slice(&(image.len() as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
        entry(&mut res, RT_ICON, id, 0x1010, &image);
    }
    // ID 1: the icon Explorer shows (the first group) and the programs load by number.
    entry(&mut res, RT_GROUP_ICON, 1, 0x1030, &group);
    entry(
        &mut res,
        RT_VERSION,
        1,
        0x0030,
        &version_info(exe, description),
    );
    res
}

/// One resource entry: header (type and name as numbers, language neutral), data, padding.
fn entry(res: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    res.extend_from_slice(&(data.len() as u32).to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes()); // header size
    res.extend_from_slice(&[0xFF, 0xFF]); // type: a number follows
    res.extend_from_slice(&kind.to_le_bytes());
    res.extend_from_slice(&[0xFF, 0xFF]); // name: a number follows
    res.extend_from_slice(&id.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes()); // data version
    res.extend_from_slice(&flags.to_le_bytes()); // memory flags (historical)
    res.extend_from_slice(&0u16.to_le_bytes()); // language: neutral
    res.extend_from_slice(&0u32.to_le_bytes()); // version
    res.extend_from_slice(&0u32.to_le_bytes()); // characteristics
    res.extend_from_slice(data);
    pad4(res);
}

fn pad4(v: &mut Vec<u8>) {
    while !v.len().is_multiple_of(4) {
        v.push(0);
    }
}

/// The icon at `size`×`size`: 0xAARRGGBB, top row first, plain (not premultiplied) colour.
fn icon_pixels(size: usize) -> Vec<u32> {
    let mark = crate::logo::pixels(size, LOOK.mark, LOOK.fill);
    let Some((colour, radius)) = LOOK.plate else {
        return mark;
    };
    // The mark over the plate (its holes show the plate).
    plate(size, colour, radius)
        .into_iter()
        .zip(mark)
        .map(|(under, over)| over_pixel(over, under))
        .collect()
}

/// A rounded square filling the icon, edges smoothed with 4×4 samples per pixel.
fn plate(size: usize, colour: u32, radius: f32) -> Vec<u32> {
    const N: usize = 4;
    let s = size as f32;
    let r = radius * s;
    let inside = |x: f32, y: f32| {
        let cx = x.clamp(r, s - r);
        let cy = y.clamp(r, s - r);
        (x - cx).powi(2) + (y - cy).powi(2) <= r * r
    };
    (0..size * size)
        .map(|i| {
            let (px, py) = ((i % size) as f32, (i / size) as f32);
            let hits = (0..N * N)
                .filter(|k| {
                    let x = px + ((k % N) as f32 + 0.5) / N as f32;
                    let y = py + ((k / N) as f32 + 0.5) / N as f32;
                    inside(x, y)
                })
                .count();
            let a = (hits * 255 / (N * N)) as u32;
            a << 24 | colour
        })
        .collect()
}

/// `over` drawn on `under` (both plain 0xAARRGGBB).
fn over_pixel(over: u32, under: u32) -> u32 {
    let a = |p: u32| (p >> 24) as f32 / 255.0;
    let c = |p: u32, shift: u32| ((p >> shift) & 0xFF) as f32 / 255.0;
    let (ao, au) = (a(over), a(under));
    let out = ao + au * (1.0 - ao);
    if out <= 0.0 {
        return 0;
    }
    let mix = |shift: u32| (c(over, shift) * ao + c(under, shift) * au * (1.0 - ao)) / out;
    let byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u32;
    byte(out) << 24 | byte(mix(16)) << 16 | byte(mix(8)) << 8 | byte(mix(0))
}

/// An icon image in bitmap form: a header, the colour rows bottom-up (B, G, R, A), then a
/// one-bit "AND mask" (1 = see-through), also bottom-up, rows padded to 4 bytes. The header
/// says twice the height: colour + mask.
fn bitmap(size: usize, pixels: &[u32]) -> Vec<u8> {
    let mask_row = size.div_ceil(32) * 4;
    let mut v = Vec::new();
    v.extend_from_slice(&40u32.to_le_bytes()); // header size
    v.extend_from_slice(&(size as i32).to_le_bytes());
    v.extend_from_slice(&(2 * size as i32).to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // planes
    v.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    v.extend_from_slice(&0u32.to_le_bytes()); // no compression
    v.extend_from_slice(&((size * size * 4 + mask_row * size) as u32).to_le_bytes());
    v.extend_from_slice(&[0; 16]); // resolution, palette: unused
    for row in pixels.chunks(size).rev() {
        for p in row {
            v.extend_from_slice(&p.to_le_bytes()); // 0xAARRGGBB → B, G, R, A
        }
    }
    for row in pixels.chunks(size).rev() {
        let mut bits = vec![0u8; mask_row];
        for (x, p) in row.iter().enumerate() {
            if p >> 24 == 0 {
                bits[x / 8] |= 0x80 >> (x % 8);
            }
        }
        v.extend_from_slice(&bits);
    }
    v
}

/// An icon image as a PNG file: 8-bit RGBA, rows top-down, each with filter 0 (none),
/// compressed (zlib).
fn png(size: usize, pixels: &[u32]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(size * (size * 4 + 1));
    for row in pixels.chunks(size) {
        raw.push(0);
        for p in row {
            let [b, g, r, a] = p.to_le_bytes();
            raw.extend_from_slice(&[r, g, b, a]);
        }
    }
    let mut header = Vec::new();
    header.extend_from_slice(&(size as u32).to_be_bytes());
    header.extend_from_slice(&(size as u32).to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bits, RGBA, deflate, no filter set, no interlace
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut v, b"IHDR", &header);
    chunk(
        &mut v,
        b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 10),
    );
    chunk(&mut v, b"IEND", &[]);
    v
}

/// A PNG chunk: length, type, data, CRC of type + data.
fn chunk(v: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    v.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = v.len();
    v.extend_from_slice(kind);
    v.extend_from_slice(data);
    let crc = crc32(&v[start..]);
    v.extend_from_slice(&crc.to_be_bytes());
}

/// CRC-32 as PNG uses it (bit by bit: only run at build time, on a few KB).
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// The version resource: the fixed numbers (from Cargo.toml's version) and the text Explorer's
/// Properties → Details and Task Manager show. A tree of nodes, each: length, value length,
/// type (0 binary, 1 text), a UTF-16 key, padding, its value, padding, its children.
fn version_info(exe: &str, description: &str) -> Vec<u8> {
    let version = std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let mut parts = version
        .split(['.', '-', '+'])
        .map(|p| p.parse::<u16>().unwrap_or(0));
    let (major, minor, patch) = (
        parts.next().unwrap_or(0) as u32,
        parts.next().unwrap_or(0) as u32,
        parts.next().unwrap_or(0) as u32,
    );
    let mut fixed = Vec::new();
    for word in [
        0xFEEF_04BD,         // signature
        0x0001_0000,         // structure version
        major << 16 | minor, // file version
        patch << 16,
        major << 16 | minor, // product version
        patch << 16,
        0x3F,        // flags mask
        0,           // flags
        0x0004_0004, // for Windows NT
        1,           // an app
        0,           // subtype
        0,           // date
        0,
    ] {
        fixed.extend_from_slice(&u32::to_le_bytes(word));
    }
    let text = |key: &str, value: &str| {
        let words: Vec<u16> = value.encode_utf16().chain([0]).collect();
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        node(key, &bytes, words.len() as u16, 1, &[])
    };
    let strings = [
        text("FileDescription", description),
        text("FileVersion", &version),
        text("InternalName", exe.trim_end_matches(".exe")),
        text("OriginalFilename", exe),
        text("ProductName", crate::brand::NAME),
        text("ProductVersion", &version),
    ];
    // "040904b0": US English, Unicode — matches the translation below.
    let table = node("040904b0", &[], 0, 1, &strings);
    let string_info = node("StringFileInfo", &[], 0, 1, &[table]);
    let translation = node("Translation", &[0x09, 0x04, 0xB0, 0x04], 4, 0, &[]);
    let var_info = node("VarFileInfo", &[], 0, 1, &[translation]);
    node(
        "VS_VERSION_INFO",
        &fixed,
        fixed.len() as u16,
        0,
        &[string_info, var_info],
    )
}

/// One version-info node. `value_len` counts bytes for binary values, UTF-16 units for text.
fn node(key: &str, value: &[u8], value_len: u16, kind: u16, children: &[Vec<u8>]) -> Vec<u8> {
    let mut v = vec![0, 0]; // length: filled in at the end
    v.extend_from_slice(&value_len.to_le_bytes());
    v.extend_from_slice(&kind.to_le_bytes());
    for w in key.encode_utf16().chain([0]) {
        v.extend_from_slice(&w.to_le_bytes());
    }
    pad4(&mut v);
    v.extend_from_slice(value);
    for child in children {
        pad4(&mut v);
        v.extend_from_slice(child);
    }
    let len = v.len() as u16;
    v[..2].copy_from_slice(&len.to_le_bytes());
    v
}
