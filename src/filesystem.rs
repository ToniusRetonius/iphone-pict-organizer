//! Low-level copy/move primitives that preserve timestamps and permissions.

use std::fs;
use std::path::Path;

use filetime::FileTime;

use crate::errors::{AppError, AppResult};

/// Creates `path` and all missing parent directories.
pub fn ensure_dir(path: &Path) -> AppResult<()> {
    fs::create_dir_all(path).map_err(|source| AppError::CreateDir {
        path: path.to_path_buf(),
        source,
    })
}

/// Returns the size in bytes of `path`, or `0` if it cannot be read.
pub fn file_size(path: &Path) -> u64 {
    fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// Copies `src` to `dest`, creating parent directories as needed and
/// preserving the original's modification and access times. Permission bits
/// are preserved by `fs::copy` itself. Returns the number of bytes copied.
pub fn copy_file(src: &Path, dest: &Path) -> AppResult<u64> {
    if let Some(parent) = dest.parent() {
        ensure_dir(parent)?;
    }
    let bytes = fs::copy(src, dest).map_err(|source| AppError::Copy {
        from: src.to_path_buf(),
        to: dest.to_path_buf(),
        source,
    })?;
    preserve_timestamps(src, dest)?;
    Ok(bytes)
}

/// Moves `src` to `dest`, creating parent directories as needed. Prefers an
/// atomic rename and transparently falls back to copy-then-delete when
/// source and destination live on different filesystems/devices.
pub fn move_file(src: &Path, dest: &Path) -> AppResult<u64> {
    if let Some(parent) = dest.parent() {
        ensure_dir(parent)?;
    }
    let size = file_size(src);

    if fs::rename(src, dest).is_ok() {
        return Ok(size);
    }

    // Cross-device (or otherwise rename-incapable) fallback.
    let bytes = fs::copy(src, dest).map_err(|source| AppError::Move {
        from: src.to_path_buf(),
        to: dest.to_path_buf(),
        source,
    })?;
    preserve_timestamps(src, dest)?;
    fs::remove_file(src).map_err(|source| AppError::Move {
        from: src.to_path_buf(),
        to: dest.to_path_buf(),
        source,
    })?;
    Ok(bytes)
}

fn preserve_timestamps(src: &Path, dest: &Path) -> AppResult<()> {
    let meta = fs::metadata(src).map_err(|source| AppError::Metadata {
        path: src.to_path_buf(),
        source,
    })?;
    let mtime = FileTime::from_last_modification_time(&meta);
    let atime = FileTime::from_last_access_time(&meta);
    filetime::set_file_times(dest, atime, mtime).map_err(|source| AppError::Metadata {
        path: dest.to_path_buf(),
        source,
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};
    use tempfile::tempdir;

    #[test]
    fn copy_preserves_content_and_creates_parent_dirs() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("src.bin");
        fs::write(&src, b"payload").unwrap();
        let dest = dir.path().join("nested/deep/dest.bin");

        let bytes = copy_file(&src, &dest).unwrap();

        assert_eq!(bytes, 7);
        assert_eq!(fs::read(&dest).unwrap(), b"payload");
        assert!(src.exists(), "copy must not delete the source");
    }

    #[test]
    fn copy_preserves_modification_time() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("src.bin");
        fs::write(&src, b"payload").unwrap();

        let old_time = SystemTime::now() - Duration::from_secs(3600);
        let ft = FileTime::from_system_time(old_time);
        filetime::set_file_mtime(&src, ft).unwrap();

        let dest = dir.path().join("dest.bin");
        copy_file(&src, &dest).unwrap();

        let src_meta = fs::metadata(&src).unwrap();
        let dest_meta = fs::metadata(&dest).unwrap();
        assert_eq!(
            FileTime::from_last_modification_time(&src_meta),
            FileTime::from_last_modification_time(&dest_meta)
        );
    }

    #[test]
    fn move_removes_source_and_preserves_content() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("src.bin");
        fs::write(&src, b"payload").unwrap();
        let dest = dir.path().join("moved/dest.bin");

        move_file(&src, &dest).unwrap();

        assert!(!src.exists(), "move must remove the source");
        assert_eq!(fs::read(&dest).unwrap(), b"payload");
    }
}
