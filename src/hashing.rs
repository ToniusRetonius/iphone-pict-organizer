//! Streaming SHA-256 hashing used by `--verify` to confirm copies are exact.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::errors::{AppError, AppResult};

/// 64 KiB read buffer: large enough to amortize syscall overhead, small
/// enough to keep memory flat regardless of file size.
const BUFFER_SIZE: usize = 64 * 1024;

/// Computes the SHA-256 digest of `path` without loading the whole file into
/// memory.
pub fn hash_file(path: &Path) -> AppResult<String> {
    let file = File::open(path).map_err(|source| AppError::Hashing {
        path: path.to_path_buf(),
        source,
    })?;
    let mut reader = BufReader::with_capacity(BUFFER_SIZE, file);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; BUFFER_SIZE];

    loop {
        let read = reader.read(&mut buf).map_err(|source| AppError::Hashing {
            path: path.to_path_buf(),
            source,
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }

    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn identical_content_produces_identical_hash() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.bin");
        let b = dir.path().join("b.bin");
        std::fs::write(&a, b"hello world").unwrap();
        std::fs::write(&b, b"hello world").unwrap();
        assert_eq!(hash_file(&a).unwrap(), hash_file(&b).unwrap());
    }

    #[test]
    fn differing_content_produces_different_hash() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.bin");
        let b = dir.path().join("b.bin");
        std::fs::write(&a, b"hello world").unwrap();
        std::fs::write(&b, b"goodbye world").unwrap();
        assert_ne!(hash_file(&a).unwrap(), hash_file(&b).unwrap());
    }

    #[test]
    fn empty_file_hashes_to_known_sha256() {
        let dir = tempdir().unwrap();
        let f = dir.path().join("empty.bin");
        std::fs::write(&f, b"").unwrap();
        assert_eq!(
            hash_file(&f).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
