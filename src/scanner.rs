//! Recursive directory scanning and Live Photo grouping.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::errors::{AppError, AppResult};
use crate::logger;
use crate::progress::ScanProgress;

/// Image extensions considered supported media (lower-case, no leading dot).
pub const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "heic", "png", "gif", "tiff", "raw", "dng"];

/// Video extensions considered supported media (lower-case, no leading dot).
pub const VIDEO_EXTENSIONS: &[&str] = &["mov", "mp4", "m4v", "avi"];

/// The broad kind of a supported media file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Video,
}

/// A single supported media file discovered while scanning.
#[derive(Debug, Clone)]
pub struct MediaFile {
    pub path: PathBuf,
    pub kind: MediaKind,
}

/// A group of related media files that must be organized together.
///
/// Most groups contain a single file. Apple "Live Photos" produce a group of
/// an image plus a companion video that share the same base filename (e.g.
/// `IMG_1234.HEIC` + `IMG_1234.MOV`) and must land in the same destination
/// folder, using the same reference date.
#[derive(Debug, Clone)]
pub struct MediaGroup {
    pub files: Vec<MediaFile>,
}

impl MediaGroup {
    /// The file used to determine the authoritative capture date for the
    /// whole group. Images are preferred over videos because Live Photo
    /// companion videos frequently lack a reliable `DateTimeOriginal` tag.
    pub fn reference_file(&self) -> &MediaFile {
        self.files
            .iter()
            .find(|f| f.kind == MediaKind::Image)
            .unwrap_or(&self.files[0])
    }
}

/// Result of a full recursive scan of the source tree.
pub struct ScanResult {
    pub groups: Vec<MediaGroup>,
    pub dirs_scanned: usize,
    pub files_skipped: usize,
}

/// Returns the lower-cased extension of `path`, if any.
fn extension_lower(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
}

/// Classifies a path as image, video, or unsupported based on its extension.
pub fn classify(path: &Path) -> Option<MediaKind> {
    let ext = extension_lower(path)?;
    if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        Some(MediaKind::Image)
    } else if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        Some(MediaKind::Video)
    } else {
        None
    }
}

/// Key used to group files that share a directory and base filename
/// (case-insensitively), which is how Apple pairs Live Photo components.
fn group_key(path: &Path) -> (PathBuf, String) {
    let parent = path.parent().unwrap_or_else(|| Path::new("")).to_path_buf();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    (parent, stem)
}

/// Recursively scans `source`, returning every supported media file grouped
/// by Live Photo association.
///
/// Directories that cannot be read (permission errors, dangling symlinks,
/// etc.) are skipped and reported via `files_skipped`; the scan otherwise
/// continues so a single bad entry never aborts the whole run.
pub fn scan(source: &Path, progress: &ScanProgress) -> AppResult<ScanResult> {
    if !source.is_dir() {
        return Err(AppError::InvalidSource(source.to_path_buf()));
    }

    let mut by_key: HashMap<(PathBuf, String), Vec<MediaFile>> = HashMap::new();
    let mut dirs_scanned = 0usize;
    let mut files_skipped = 0usize;

    for entry in WalkDir::new(source).follow_links(false).into_iter() {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => {
                files_skipped += 1;
                continue;
            }
        };

        if entry.file_type().is_dir() {
            dirs_scanned += 1;
            progress.set_dirs_scanned(dirs_scanned);
            continue;
        }

        if !entry.file_type().is_file() {
            continue;
        }

        let path = entry.path();
        match classify(path) {
            Some(kind) => {
                let key = group_key(path);
                by_key.entry(key).or_default().push(MediaFile {
                    path: path.to_path_buf(),
                    kind,
                });
                progress.inc_files_found();
            }
            None => {
                logger::log_skip(path, "unsupported file type");
                files_skipped += 1;
            }
        }
    }

    let groups = by_key
        .into_values()
        .map(|files| MediaGroup { files })
        .collect();

    Ok(ScanResult {
        groups,
        dirs_scanned,
        files_skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_images_and_videos_case_insensitively() {
        assert_eq!(classify(Path::new("IMG_1.JPG")), Some(MediaKind::Image));
        assert_eq!(classify(Path::new("img_1.heic")), Some(MediaKind::Image));
        assert_eq!(classify(Path::new("VID_1.MOV")), Some(MediaKind::Video));
        assert_eq!(classify(Path::new("clip.mp4")), Some(MediaKind::Video));
        assert_eq!(classify(Path::new("notes.txt")), None);
        assert_eq!(classify(Path::new("no_extension")), None);
    }

    #[test]
    fn group_key_is_case_insensitive_on_stem() {
        let a = group_key(Path::new("/a/b/IMG_1234.HEIC"));
        let b = group_key(Path::new("/a/b/img_1234.mov"));
        assert_eq!(a, b);
    }

    #[test]
    fn reference_file_prefers_image_over_video() {
        let group = MediaGroup {
            files: vec![
                MediaFile {
                    path: PathBuf::from("IMG_1.MOV"),
                    kind: MediaKind::Video,
                },
                MediaFile {
                    path: PathBuf::from("IMG_1.HEIC"),
                    kind: MediaKind::Image,
                },
            ],
        };
        assert_eq!(group.reference_file().path, PathBuf::from("IMG_1.HEIC"));
    }
}
