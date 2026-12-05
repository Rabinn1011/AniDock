//! The dock's files, packed into this exe by build.rs (format described there).
//!
//! Rust notes: `include_bytes!` puts a file's bytes into the program while compiling — here the
//! pack build.rs wrote into Cargo's `OUT_DIR`. `&'static [u8]` = bytes that live as long as the
//! program (they're part of the exe), so nothing is copied until a file is unpacked.

static PACK: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.bin"));

/// One packed file.
pub struct File {
    pub name: &'static str,
    /// Unpacked size in bytes.
    pub size: u32,
    packed: &'static [u8],
}

impl File {
    /// The file's bytes. Fails if they're damaged (the zlib checksum doesn't match).
    pub fn unpack(&self) -> Result<Vec<u8>, String> {
        let data = miniz_oxide::inflate::decompress_to_vec_zlib(self.packed)
            .map_err(|e| format!("{} is damaged inside the installer ({e:?})", self.name))?;
        if data.len() != self.size as usize {
            return Err(format!("{} is damaged inside the installer", self.name));
        }
        Ok(data)
    }
}

/// The packed files. Empty in a development build (no `ANIDOCK_PAYLOAD` when it was built).
pub fn files() -> Result<Vec<File>, String> {
    read(PACK)
}

fn read(pack: &'static [u8]) -> Result<Vec<File>, String> {
    let bad = || "this installer is damaged: download it again".to_string();
    let mut at = Reader { bytes: pack, at: 0 };
    if at.take(4).ok_or_else(bad)? != b"ADPK" {
        return Err(bad());
    }
    let count = at.u32().ok_or_else(bad)?;
    let mut files = Vec::new();
    for _ in 0..count {
        let len = at.u16().ok_or_else(bad)? as usize;
        let name = std::str::from_utf8(at.take(len).ok_or_else(bad)?).map_err(|_| bad())?;
        let size = at.u32().ok_or_else(bad)?;
        let packed_len = at.u32().ok_or_else(bad)? as usize;
        let packed = at.take(packed_len).ok_or_else(bad)?;
        files.push(File { name, size, packed });
    }
    Ok(files)
}

/// Walks through the pack. Every read checks there's enough left (`None` if not).
struct Reader {
    bytes: &'static [u8],
    at: usize,
}

impl Reader {
    fn take(&mut self, n: usize) -> Option<&'static [u8]> {
        let piece = self.bytes.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(piece)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pack as build.rs writes it, made here (leaked, so it's `'static` like the real one).
    fn pack(files: &[(&str, &[u8])]) -> &'static [u8] {
        let mut out = b"ADPK".to_vec();
        out.extend_from_slice(&(files.len() as u32).to_le_bytes());
        for (name, data) in files {
            let packed = miniz_oxide::deflate::compress_to_vec_zlib(data, 6);
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            out.extend_from_slice(&packed);
        }
        Box::leak(out.into_boxed_slice())
    }

    #[test]
    fn files_come_back_as_packed() {
        let files = read(pack(&[("a.exe", b"hello"), ("b.exe", &[7u8; 5000])])).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].name, "a.exe");
        assert_eq!(files[0].unpack().unwrap(), b"hello");
        assert_eq!(files[1].unpack().unwrap(), vec![7u8; 5000]);
    }

    #[test]
    fn damage_is_caught() {
        let good = pack(&[("a.exe", b"hello hello hello")]);
        // Cut short: refused while reading.
        assert!(read(&good[..good.len() - 3]).is_err());
        // A flipped byte in the packed data: the checksum catches it.
        let mut bad = good.to_vec();
        let last = bad.len() - 6;
        bad[last] ^= 0xFF;
        let files = read(Box::leak(bad.into_boxed_slice())).unwrap();
        assert!(files[0].unpack().is_err());
    }

    #[test]
    fn a_development_build_is_empty_not_broken() {
        // Without ANIDOCK_PAYLOAD build.rs writes "ADPK" + 0 files.
        let empty: &'static [u8] = b"ADPK\0\0\0\0";
        assert!(read(empty).unwrap().is_empty());
    }
}
