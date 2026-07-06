//! Capture-date detection.
//!
//! Determines the best available "date taken" for a media file, following
//! this priority order:
//!
//! 1. EXIF `DateTimeOriginal`
//! 2. Other EXIF capture dates (`DateTimeDigitized`, `DateTime`)
//! 3. Embedded media container metadata (MP4/MOV `mvhd` creation time)
//! 4. Filesystem creation time
//! 5. Filesystem last-modification time

use std::fmt;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::SystemTime;

use chrono::{DateTime, Datelike, Local, NaiveDateTime, TimeZone, Utc};
use exif::{In, Reader, Tag, Value};

use crate::scanner::MediaKind;

/// Where a [`CaptureDate`] was ultimately sourced from. Used for logging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateSource {
    ExifDateTimeOriginal,
    ExifOtherCaptureDate,
    EmbeddedMediaMetadata,
    FilesystemCreated,
    FilesystemModified,
}

impl fmt::Display for DateSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            DateSource::ExifDateTimeOriginal => "exif:DateTimeOriginal",
            DateSource::ExifOtherCaptureDate => "exif:other",
            DateSource::EmbeddedMediaMetadata => "media:embedded",
            DateSource::FilesystemCreated => "fs:created",
            DateSource::FilesystemModified => "fs:modified",
        };
        f.write_str(s)
    }
}

/// The resolved capture date used to pick a destination folder.
#[derive(Debug, Clone, Copy)]
pub struct CaptureDate {
    pub year: i32,
    pub month: u32,
    pub source: DateSource,
}

/// Runs the full priority chain and returns the best available capture date.
///
/// This function never fails: if every metadata source is unavailable it
/// falls back to the current local date so the file always lands somewhere
/// sensible rather than aborting the whole run.
pub fn determine_capture_date(path: &Path, kind: MediaKind) -> CaptureDate {
    exif_date_time_original(path)
        .or_else(|| exif_other_capture_date(path))
        .or_else(|| {
            if kind == MediaKind::Video {
                embedded_video_date(path)
            } else {
                None
            }
        })
        .or_else(|| filesystem_created(path))
        .or_else(|| filesystem_modified(path))
        .unwrap_or_else(fallback_now)
}

fn parse_exif_datetime(value: &str) -> Option<NaiveDateTime> {
    let trimmed = value.trim();
    NaiveDateTime::parse_from_str(trimmed, "%Y:%m:%d %H:%M:%S").ok()
}

fn read_exif(path: &Path) -> Option<exif::Exif> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    Reader::new().read_from_container(&mut reader).ok()
}

fn field_ascii_string(field: &exif::Field) -> Option<String> {
    match &field.value {
        Value::Ascii(vecs) => {
            let first = vecs.first()?;
            Some(
                String::from_utf8_lossy(first)
                    .trim_end_matches('\0')
                    .to_string(),
            )
        }
        _ => None,
    }
}

fn exif_field_date(exif: &exif::Exif, tag: Tag) -> Option<NaiveDateTime> {
    let field = exif.get_field(tag, In::PRIMARY)?;
    let text = field_ascii_string(field)?;
    parse_exif_datetime(&text)
}

fn exif_date_time_original(path: &Path) -> Option<CaptureDate> {
    let exif = read_exif(path)?;
    let dt = exif_field_date(&exif, Tag::DateTimeOriginal)?;
    Some(CaptureDate {
        year: dt.year(),
        month: dt.month(),
        source: DateSource::ExifDateTimeOriginal,
    })
}

fn exif_other_capture_date(path: &Path) -> Option<CaptureDate> {
    let exif = read_exif(path)?;
    for tag in [Tag::DateTimeDigitized, Tag::DateTime] {
        if let Some(dt) = exif_field_date(&exif, tag) {
            return Some(CaptureDate {
                year: dt.year(),
                month: dt.month(),
                source: DateSource::ExifOtherCaptureDate,
            });
        }
    }
    None
}

/// Number of seconds between the QuickTime/MP4 epoch (1904-01-01) and the
/// Unix epoch (1970-01-01).
const QUICKTIME_EPOCH_OFFSET: i64 = 2_082_844_800;

/// Finds a top-level box named `target` within `[start, end)` in an ISO base
/// media / QuickTime container and returns the `(payload_start, payload_len)`
/// of its content.
fn find_box<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
    target: &[u8; 4],
) -> Option<(u64, u64)> {
    let mut pos = start;
    while pos + 8 <= end {
        reader.seek(SeekFrom::Start(pos)).ok()?;
        let mut header = [0u8; 8];
        reader.read_exact(&mut header).ok()?;
        let mut size = u32::from_be_bytes(header[0..4].try_into().ok()?) as u64;
        let box_type: [u8; 4] = header[4..8].try_into().ok()?;
        let mut header_len = 8u64;

        if size == 1 {
            let mut ext = [0u8; 8];
            reader.read_exact(&mut ext).ok()?;
            size = u64::from_be_bytes(ext);
            header_len = 16;
        } else if size == 0 {
            size = end.checked_sub(pos)?;
        }

        if size < header_len || pos.checked_add(size)? > end {
            break;
        }

        if box_type == *target {
            return Some((pos + header_len, size - header_len));
        }

        pos += size;
    }
    None
}

fn read_mvhd_creation_time<R: Read + Seek>(reader: &mut R, start: u64) -> Option<u64> {
    reader.seek(SeekFrom::Start(start)).ok()?;
    let mut version_flags = [0u8; 4];
    reader.read_exact(&mut version_flags).ok()?;
    if version_flags[0] == 1 {
        let mut buf = [0u8; 8];
        reader.read_exact(&mut buf).ok()?;
        Some(u64::from_be_bytes(buf))
    } else {
        let mut buf = [0u8; 4];
        reader.read_exact(&mut buf).ok()?;
        Some(u32::from_be_bytes(buf) as u64)
    }
}

/// Extracts the `moov/mvhd` creation time from an MP4/MOV/M4V container.
fn mvhd_creation_time<R: Read + Seek>(reader: &mut R) -> Option<u64> {
    let len = reader.seek(SeekFrom::End(0)).ok()?;
    let (moov_start, moov_len) = find_box(reader, 0, len, b"moov")?;
    let (mvhd_start, _) = find_box(reader, moov_start, moov_start + moov_len, b"mvhd")?;
    read_mvhd_creation_time(reader, mvhd_start)
}

fn embedded_video_date(path: &Path) -> Option<CaptureDate> {
    let mut file = File::open(path).ok()?;
    let raw = mvhd_creation_time(&mut file)?;
    let unix_seconds = raw as i64 - QUICKTIME_EPOCH_OFFSET;
    if unix_seconds <= 0 {
        return None;
    }
    let dt: DateTime<Utc> = Utc.timestamp_opt(unix_seconds, 0).single()?;
    Some(CaptureDate {
        year: dt.year(),
        month: dt.month(),
        source: DateSource::EmbeddedMediaMetadata,
    })
}

fn system_time_to_capture_date(time: SystemTime, source: DateSource) -> Option<CaptureDate> {
    let dt: DateTime<Local> = time.into();
    Some(CaptureDate {
        year: dt.year(),
        month: dt.month(),
        source,
    })
}

fn filesystem_created(path: &Path) -> Option<CaptureDate> {
    let meta = std::fs::metadata(path).ok()?;
    let time = meta.created().ok()?;
    system_time_to_capture_date(time, DateSource::FilesystemCreated)
}

fn filesystem_modified(path: &Path) -> Option<CaptureDate> {
    let meta = std::fs::metadata(path).ok()?;
    let time = meta.modified().ok()?;
    system_time_to_capture_date(time, DateSource::FilesystemModified)
}

fn fallback_now() -> CaptureDate {
    let now = Local::now();
    CaptureDate {
        year: now.year(),
        month: now.month(),
        source: DateSource::FilesystemModified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn parses_standard_exif_datetime() {
        let dt = parse_exif_datetime("2022:07:04 15:23:11").unwrap();
        assert_eq!(dt.year(), 2022);
        assert_eq!(dt.month(), 7);
    }

    #[test]
    fn rejects_garbage_datetime() {
        assert!(parse_exif_datetime("not a date").is_none());
    }

    /// Builds a minimal in-memory MP4-like container with a `moov/mvhd` box
    /// (version 0) to exercise the box-walking parser without touching disk.
    fn build_fake_mp4(creation_time: u32) -> Vec<u8> {
        let mut mvhd = Vec::new();
        mvhd.extend_from_slice(&[0, 0, 0, 0]); // version + flags
        mvhd.extend_from_slice(&creation_time.to_be_bytes()); // creation_time
        mvhd.extend_from_slice(&0u32.to_be_bytes()); // modification_time
        mvhd.extend_from_slice(&[0u8; 8]); // padding, not read by parser

        let mvhd_box_len = (8 + mvhd.len()) as u32;
        let mut mvhd_box = Vec::new();
        mvhd_box.extend_from_slice(&mvhd_box_len.to_be_bytes());
        mvhd_box.extend_from_slice(b"mvhd");
        mvhd_box.extend_from_slice(&mvhd);

        let moov_box_len = (8 + mvhd_box.len()) as u32;
        let mut moov_box = Vec::new();
        moov_box.extend_from_slice(&moov_box_len.to_be_bytes());
        moov_box.extend_from_slice(b"moov");
        moov_box.extend_from_slice(&mvhd_box);

        let mut ftyp = Vec::new();
        let ftyp_len = 16u32;
        ftyp.extend_from_slice(&ftyp_len.to_be_bytes());
        ftyp.extend_from_slice(b"ftyp");
        ftyp.extend_from_slice(b"isom");
        ftyp.extend_from_slice(&[0u8; 4]);

        let mut out = Vec::new();
        out.extend_from_slice(&ftyp);
        out.extend_from_slice(&moov_box);
        out
    }

    #[test]
    fn finds_mvhd_creation_time_in_fake_mp4() {
        // 2022-01-01T00:00:00Z in Unix time is 1640995200; QuickTime epoch
        // predates Unix epoch by QUICKTIME_EPOCH_OFFSET seconds.
        let unix_time: i64 = 1_640_995_200;
        let quicktime_time = (unix_time + QUICKTIME_EPOCH_OFFSET) as u32;
        let data = build_fake_mp4(quicktime_time);
        let mut cursor = Cursor::new(data);
        let found = mvhd_creation_time(&mut cursor).unwrap();
        assert_eq!(found, quicktime_time as u64);
    }

    #[test]
    fn returns_none_when_no_moov_box_present() {
        let data = vec![0u8; 32];
        let mut cursor = Cursor::new(data);
        assert!(mvhd_creation_time(&mut cursor).is_none());
    }
}
