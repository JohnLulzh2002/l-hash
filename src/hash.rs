use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::Digest;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Algorithm {
    Md5,
    Sha1,
    Sha256,
    Sha512,
    Crc32,
}

impl Algorithm {
    pub const ALL: [Algorithm; 5] = [
        Algorithm::Md5,
        Algorithm::Sha1,
        Algorithm::Sha256,
        Algorithm::Sha512,
        Algorithm::Crc32,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Algorithm::Md5 => "MD5",
            Algorithm::Sha1 => "SHA1",
            Algorithm::Sha256 => "SHA256",
            Algorithm::Sha512 => "SHA512",
            Algorithm::Crc32 => "CRC32",
        }
    }
}

enum AnyHasher {
    Md5(md5::Md5),
    Sha1(sha1::Sha1),
    Sha256(sha2::Sha256),
    Sha512(sha2::Sha512),
    Crc32(crc32fast::Hasher),
}

impl AnyHasher {
    fn new(alg: Algorithm) -> Self {
        match alg {
            Algorithm::Md5 => Self::Md5(md5::Md5::new()),
            Algorithm::Sha1 => Self::Sha1(sha1::Sha1::new()),
            Algorithm::Sha256 => Self::Sha256(sha2::Sha256::new()),
            Algorithm::Sha512 => Self::Sha512(sha2::Sha512::new()),
            Algorithm::Crc32 => Self::Crc32(crc32fast::Hasher::new()),
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Md5(h) => h.update(data),
            Self::Sha1(h) => h.update(data),
            Self::Sha256(h) => h.update(data),
            Self::Sha512(h) => h.update(data),
            Self::Crc32(h) => h.update(data),
        }
    }

    fn finalize_hex(self) -> String {
        match self {
            Self::Md5(h) => to_hex(&h.finalize()),
            Self::Sha1(h) => to_hex(&h.finalize()),
            Self::Sha256(h) => to_hex(&h.finalize()),
            Self::Sha512(h) => to_hex(&h.finalize()),
            Self::Crc32(h) => format!("{:08x}", h.finalize()),
        }
    }
}

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub enum ComputeError {
    Cancelled,
    Io(String),
}

/// Streams the file in 1 MiB chunks and feeds every hasher from the same buffer.
pub fn compute_file(
    path: &Path,
    algs: &[Algorithm],
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(u64),
) -> Result<BTreeMap<Algorithm, String>, ComputeError> {
    let mut file = File::open(path).map_err(|e| ComputeError::Io(e.to_string()))?;
    let mut hashers: Vec<(Algorithm, AnyHasher)> = algs
        .iter()
        .map(|&alg| (alg, AnyHasher::new(alg)))
        .collect();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut total: u64 = 0;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(ComputeError::Cancelled);
        }
        let n = match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(ComputeError::Io(e.to_string())),
        };
        for (_, hasher) in &mut hashers {
            hasher.update(&buf[..n]);
        }
        total += n as u64;
        on_progress(total);
    }
    let mut out = BTreeMap::new();
    for (alg, hasher) in hashers {
        out.insert(alg, hasher.finalize_hex());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn hashes_hello_world() {
        let path = std::env::temp_dir().join("lhash-unit-hello.txt");
        fs::write(&path, b"hello world").unwrap();
        let cancel = AtomicBool::new(false);
        let out = compute_file(&path, &Algorithm::ALL, &cancel, |_| {})
            .ok()
            .unwrap();
        assert_eq!(out[&Algorithm::Md5], "5eb63bbbe01eeed093cb22bb8f5acdc3");
        assert_eq!(
            out[&Algorithm::Sha1],
            "2aae6c35c94fcfb415dbe95f408b9ce91ee846ed"
        );
        assert_eq!(
            out[&Algorithm::Sha256],
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
        assert_eq!(
            out[&Algorithm::Sha512],
            "309ecc489c12d6eb4cc40f50c902f2b4d0ed77ee511a7c7a9bcd3ca86d4cd86f989dd35bc5ff499670da34255b45b0cfd830e81f605dcf7dc5542e93ae9cd76f"
        );
        assert_eq!(out[&Algorithm::Crc32], "0d4a1185");
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn cancels_when_flagged() {
        let path = std::env::temp_dir().join("lhash-unit-cancel.bin");
        fs::write(&path, vec![0u8; 4096]).unwrap();
        let cancel = AtomicBool::new(true);
        let res = compute_file(&path, &[Algorithm::Md5], &cancel, |_| {});
        assert!(matches!(res, Err(ComputeError::Cancelled)));
        let _ = fs::remove_file(&path);
    }
}
