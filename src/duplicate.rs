//! Thread-safe destination filename collision resolution.
//!
//! Guarantees that an existing file is never overwritten: if the desired
//! destination name is already taken (on disk, or already claimed by another
//! file processed earlier in this run) a `" (n)"` suffix is inserted before
//! the extension, e.g. `IMG_0001.JPG` -> `IMG_0001 (1).JPG`.

use std::path::{Path, PathBuf};

use dashmap::DashSet;

/// Tracks destination paths that have been claimed during this run so that
/// concurrent workers never pick the same output filename twice, even before
/// the file has actually been written to disk.
#[derive(Default)]
pub struct DuplicateResolver {
    reserved: DashSet<PathBuf>,
}

impl DuplicateResolver {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reserves a destination path for `dest_dir/file_name`, appending a
    /// `" (n)"` suffix until a free, unclaimed name is found. The returned
    /// path is guaranteed not to exist on disk and not to have been returned
    /// by a previous call to this method (across all threads).
    pub fn reserve(&self, dest_dir: &Path, file_name: &str) -> PathBuf {
        let (stem, ext) = split_stem_ext(file_name);
        let mut n = 0u64;
        loop {
            let candidate_name = if n == 0 {
                file_name.to_string()
            } else if ext.is_empty() {
                format!("{stem} ({n})")
            } else {
                format!("{stem} ({n}).{ext}")
            };
            let candidate = dest_dir.join(&candidate_name);
            if !candidate.exists() && self.reserved.insert(candidate.clone()) {
                return candidate;
            }
            n += 1;
        }
    }
}

/// Splits a filename into `(stem, extension)`, mirroring `Path::file_stem`
/// and `Path::extension` but operating on a plain string.
fn split_stem_ext(file_name: &str) -> (&str, &str) {
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    (stem, ext)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn first_reservation_keeps_original_name() {
        let dir = tempdir().unwrap();
        let resolver = DuplicateResolver::new();
        let path = resolver.reserve(dir.path(), "IMG_0001.JPG");
        assert_eq!(path.file_name().unwrap().to_str().unwrap(), "IMG_0001.JPG");
    }

    #[test]
    fn subsequent_reservations_get_suffixes() {
        let dir = tempdir().unwrap();
        let resolver = DuplicateResolver::new();
        let a = resolver.reserve(dir.path(), "IMG_0001.JPG");
        let b = resolver.reserve(dir.path(), "IMG_0001.JPG");
        let c = resolver.reserve(dir.path(), "IMG_0001.JPG");
        assert_eq!(a.file_name().unwrap().to_str().unwrap(), "IMG_0001.JPG");
        assert_eq!(b.file_name().unwrap().to_str().unwrap(), "IMG_0001 (1).JPG");
        assert_eq!(c.file_name().unwrap().to_str().unwrap(), "IMG_0001 (2).JPG");
    }

    #[test]
    fn respects_files_already_present_on_disk() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("IMG_0001.JPG"), b"existing").unwrap();
        let resolver = DuplicateResolver::new();
        let path = resolver.reserve(dir.path(), "IMG_0001.JPG");
        assert_eq!(
            path.file_name().unwrap().to_str().unwrap(),
            "IMG_0001 (1).JPG"
        );
    }

    #[test]
    fn handles_extensionless_files() {
        let dir = tempdir().unwrap();
        let resolver = DuplicateResolver::new();
        let a = resolver.reserve(dir.path(), "README");
        let b = resolver.reserve(dir.path(), "README");
        assert_eq!(a.file_name().unwrap().to_str().unwrap(), "README");
        assert_eq!(b.file_name().unwrap().to_str().unwrap(), "README (1)");
    }

    #[test]
    fn concurrent_reservations_never_collide() {
        use std::sync::Arc;
        use std::thread;

        let dir = tempdir().unwrap();
        let resolver = Arc::new(DuplicateResolver::new());
        let mut handles = Vec::new();
        for _ in 0..50 {
            let resolver = Arc::clone(&resolver);
            let dir_path = dir.path().to_path_buf();
            handles.push(thread::spawn(move || {
                resolver.reserve(&dir_path, "IMG_0001.JPG")
            }));
        }
        let mut paths: Vec<PathBuf> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let before = paths.len();
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), before, "all reserved paths must be unique");
    }
}
