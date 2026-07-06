//! End-to-end tests that build a fake iPhone-style backup tree, run the
//! compiled binary against it, and assert on the resulting output structure.
//!
//! Test files carry real embedded EXIF (images) or MP4 `mvhd` (videos) date
//! metadata so results are deterministic regardless of the host filesystem's
//! creation-time support, rather than relying on modification times, which
//! sit lower in the priority chain than embedded metadata.

use std::fs;
use std::path::Path;

use assert_cmd::Command;
use chrono::{Datelike, Local, NaiveDate, TimeZone, Utc};
use tempfile::tempdir;

/// Seconds between the QuickTime/MP4 epoch (1904-01-01) and the Unix epoch.
const QUICKTIME_EPOCH_OFFSET: i64 = 2_082_844_800;

fn organizer_bin() -> Command {
    Command::cargo_bin("photo-organizer").expect("binary should build")
}

fn write_file(path: &Path, contents: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

/// Builds a minimal, valid, standalone TIFF/EXIF byte stream (detectable by
/// `kamadak-exif` regardless of the file's extension) containing a single
/// `DateTimeOriginal` tag set to noon on the given date.
fn exif_bytes_with_date(year: i32, month: u32, day: u32) -> Vec<u8> {
    let datetime_str = format!("{year:04}:{month:02}:{day:02} 12:00:00\0");
    assert_eq!(
        datetime_str.len(),
        20,
        "EXIF ASCII datetime must be 20 bytes incl. NUL"
    );

    let mut buf = Vec::new();
    buf.extend_from_slice(b"II"); // little-endian byte order
    buf.extend_from_slice(&42u16.to_le_bytes());
    buf.extend_from_slice(&8u32.to_le_bytes()); // offset to IFD0

    // IFD0 @ offset 8: one entry pointing to the Exif SubIFD.
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&0x8769u16.to_le_bytes()); // ExifIFD pointer tag
    buf.extend_from_slice(&4u16.to_le_bytes()); // type LONG
    buf.extend_from_slice(&1u32.to_le_bytes()); // count
    buf.extend_from_slice(&26u32.to_le_bytes()); // value: offset to Exif SubIFD
    buf.extend_from_slice(&0u32.to_le_bytes()); // next IFD offset

    // Exif SubIFD @ offset 26: one entry, DateTimeOriginal.
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&0x9003u16.to_le_bytes()); // DateTimeOriginal tag
    buf.extend_from_slice(&2u16.to_le_bytes()); // type ASCII
    buf.extend_from_slice(&20u32.to_le_bytes()); // count (incl. NUL)
    buf.extend_from_slice(&44u32.to_le_bytes()); // value: offset to string data
    buf.extend_from_slice(&0u32.to_le_bytes()); // next IFD offset

    // String data @ offset 44.
    buf.extend_from_slice(datetime_str.as_bytes());
    buf
}

/// Builds a minimal MP4/MOV-like container with a `moov/mvhd` box whose
/// `creation_time` (version 0) corresponds to noon UTC on the given date.
fn mp4_bytes_with_date(year: i32, month: u32, day: u32) -> Vec<u8> {
    let naive = NaiveDate::from_ymd_opt(year, month, day)
        .unwrap()
        .and_hms_opt(12, 0, 0)
        .unwrap();
    let unix_seconds = Utc.from_utc_datetime(&naive).timestamp();
    let creation_time = (unix_seconds + QUICKTIME_EPOCH_OFFSET) as u32;

    let mut mvhd = Vec::new();
    mvhd.extend_from_slice(&[0, 0, 0, 0]); // version + flags
    mvhd.extend_from_slice(&creation_time.to_be_bytes());
    mvhd.extend_from_slice(&0u32.to_be_bytes()); // modification_time
    mvhd.extend_from_slice(&[0u8; 8]); // padding, unread by our parser

    let mut mvhd_box = Vec::new();
    mvhd_box.extend_from_slice(&((8 + mvhd.len()) as u32).to_be_bytes());
    mvhd_box.extend_from_slice(b"mvhd");
    mvhd_box.extend_from_slice(&mvhd);

    let mut moov_box = Vec::new();
    moov_box.extend_from_slice(&((8 + mvhd_box.len()) as u32).to_be_bytes());
    moov_box.extend_from_slice(b"moov");
    moov_box.extend_from_slice(&mvhd_box);

    let mut ftyp = Vec::new();
    ftyp.extend_from_slice(&16u32.to_be_bytes());
    ftyp.extend_from_slice(b"ftyp");
    ftyp.extend_from_slice(b"isom");
    ftyp.extend_from_slice(&[0u8; 4]);

    let mut out = Vec::new();
    out.extend_from_slice(&ftyp);
    out.extend_from_slice(&moov_box);
    out
}

#[test]
fn copies_files_into_year_folders_based_on_embedded_metadata() {
    let src = tempdir().unwrap();
    let dest = tempdir().unwrap();

    write_file(
        &src.path().join("100APPLE/IMG_0001.JPG"),
        &exif_bytes_with_date(2019, 6, 15),
    );
    write_file(
        &src.path().join("DCIM/101APPLE/VID_0002.MOV"),
        &mp4_bytes_with_date(2021, 3, 2),
    );

    organizer_bin()
        .args([
            "--source",
            src.path().to_str().unwrap(),
            "--destination",
            dest.path().to_str().unwrap(),
        ])
        .assert()
        .success();

    assert!(dest.path().join("2019/IMG_0001.JPG").exists());
    assert!(dest.path().join("2021/VID_0002.MOV").exists());
    // Copy mode must never touch the originals.
    assert!(src.path().join("100APPLE/IMG_0001.JPG").exists());
    assert!(src.path().join("DCIM/101APPLE/VID_0002.MOV").exists());
}

#[test]
fn dry_run_does_not_modify_filesystem() {
    let src = tempdir().unwrap();
    let dest = tempdir().unwrap();
    write_file(
        &src.path().join("100APPLE/IMG_0001.JPG"),
        &exif_bytes_with_date(2020, 1, 1),
    );

    organizer_bin()
        .args([
            "--source",
            src.path().to_str().unwrap(),
            "--destination",
            dest.path().to_str().unwrap(),
            "--dry-run",
        ])
        .assert()
        .success();

    assert!(
        !dest.path().join("2020").exists(),
        "dry-run must not create output"
    );
    assert!(src.path().join("100APPLE/IMG_0001.JPG").exists());
}

#[test]
fn move_flag_removes_originals() {
    let src = tempdir().unwrap();
    let dest = tempdir().unwrap();
    let photo = src.path().join("100APPLE/IMG_0001.JPG");
    write_file(&photo, &exif_bytes_with_date(2018, 8, 20));

    organizer_bin()
        .args([
            "--source",
            src.path().to_str().unwrap(),
            "--destination",
            dest.path().to_str().unwrap(),
            "--move",
        ])
        .assert()
        .success();

    assert!(dest.path().join("2018/IMG_0001.JPG").exists());
    assert!(!photo.exists(), "move must remove the original");
}

#[test]
fn duplicate_filenames_get_suffixed_and_never_overwritten() {
    let src = tempdir().unwrap();
    let dest = tempdir().unwrap();

    write_file(&src.path().join("100APPLE/IMG_0001.JPG"), &{
        let mut bytes = exif_bytes_with_date(2022, 5, 1);
        bytes.extend_from_slice(b"first-marker");
        bytes
    });
    write_file(&src.path().join("DCIM/102APPLE/IMG_0001.JPG"), &{
        let mut bytes = exif_bytes_with_date(2022, 5, 2);
        bytes.extend_from_slice(b"second-marker");
        bytes
    });

    organizer_bin()
        .args([
            "--source",
            src.path().to_str().unwrap(),
            "--destination",
            dest.path().to_str().unwrap(),
        ])
        .assert()
        .success();

    let year_dir = dest.path().join("2022");
    let mut names: Vec<String> = fs::read_dir(&year_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["IMG_0001 (1).JPG", "IMG_0001.JPG"]);

    let contents: Vec<Vec<u8>> = names
        .iter()
        .map(|n| fs::read(year_dir.join(n)).unwrap())
        .collect();
    assert!(contents.iter().any(|c| c.ends_with(b"first-marker")));
    assert!(contents.iter().any(|c| c.ends_with(b"second-marker")));
}

#[test]
fn live_photo_pair_lands_in_same_year_folder_as_the_image() {
    let src = tempdir().unwrap();
    let dest = tempdir().unwrap();

    write_file(
        &src.path().join("100APPLE/IMG_0100.HEIC"),
        &exif_bytes_with_date(2020, 4, 10),
    );
    // Deliberately different embedded date than the photo: the pair must
    // still be grouped together and use the photo's year.
    write_file(
        &src.path().join("100APPLE/IMG_0100.MOV"),
        &mp4_bytes_with_date(2023, 11, 5),
    );

    organizer_bin()
        .args([
            "--source",
            src.path().to_str().unwrap(),
            "--destination",
            dest.path().to_str().unwrap(),
        ])
        .assert()
        .success();

    assert!(dest.path().join("2020/IMG_0100.HEIC").exists());
    assert!(
        dest.path().join("2020/IMG_0100.MOV").exists(),
        "Live Photo companion video must follow the photo's year"
    );
    assert!(!dest.path().join("2023").exists());
}

#[test]
fn month_folders_flag_creates_year_month_structure() {
    let src = tempdir().unwrap();
    let dest = tempdir().unwrap();
    write_file(
        &src.path().join("100APPLE/IMG_0001.JPG"),
        &exif_bytes_with_date(2024, 9, 12),
    );

    organizer_bin()
        .args([
            "--source",
            src.path().to_str().unwrap(),
            "--destination",
            dest.path().to_str().unwrap(),
            "--month-folders",
        ])
        .assert()
        .success();

    assert!(dest.path().join("2024/September/IMG_0001.JPG").exists());
}

#[test]
fn unsupported_files_are_skipped_not_copied() {
    let src = tempdir().unwrap();
    let dest = tempdir().unwrap();
    write_file(
        &src.path().join("100APPLE/IMG_0001.JPG"),
        &exif_bytes_with_date(2021, 2, 2),
    );
    write_file(&src.path().join("100APPLE/notes.txt"), b"not media");

    organizer_bin()
        .args([
            "--source",
            src.path().to_str().unwrap(),
            "--destination",
            dest.path().to_str().unwrap(),
        ])
        .assert()
        .success();

    assert!(dest.path().join("2021/IMG_0001.JPG").exists());
    for entry in walkdir::WalkDir::new(dest.path()) {
        let entry = entry.unwrap();
        assert_ne!(entry.file_name().to_str().unwrap(), "notes.txt");
    }
}

#[test]
fn creates_organizer_log_with_operations() {
    let src = tempdir().unwrap();
    let dest = tempdir().unwrap();
    let log_path = src.path().join("organizer.log");
    write_file(
        &src.path().join("100APPLE/IMG_0001.JPG"),
        &exif_bytes_with_date(2021, 2, 2),
    );

    organizer_bin()
        .args([
            "--source",
            src.path().to_str().unwrap(),
            "--destination",
            dest.path().to_str().unwrap(),
            "--log-path",
            log_path.to_str().unwrap(),
        ])
        .assert()
        .success();

    assert!(log_path.exists());
    let contents = fs::read_to_string(&log_path).unwrap();
    assert!(contents.contains("copy"));
    assert!(contents.contains("IMG_0001.JPG"));
}

#[test]
fn verify_flag_succeeds_on_healthy_copy() {
    let src = tempdir().unwrap();
    let dest = tempdir().unwrap();
    let mut bytes = exif_bytes_with_date(2021, 2, 2);
    bytes.extend_from_slice(b"payload-for-verification");
    write_file(&src.path().join("100APPLE/IMG_0001.JPG"), &bytes);

    organizer_bin()
        .args([
            "--source",
            src.path().to_str().unwrap(),
            "--destination",
            dest.path().to_str().unwrap(),
            "--verify",
        ])
        .assert()
        .success();

    let dest_file = dest.path().join("2021/IMG_0001.JPG");
    assert_eq!(fs::read(dest_file).unwrap(), bytes);
}

#[test]
fn falls_back_to_filesystem_time_when_no_metadata_available() {
    let src = tempdir().unwrap();
    let dest = tempdir().unwrap();
    // Garbage bytes: no valid EXIF/TIFF signature, so detection must fall
    // through to filesystem timestamps, which for a freshly written file is
    // simply "now".
    write_file(
        &src.path().join("100APPLE/IMG_9999.JPG"),
        b"not a real image, no exif here",
    );

    organizer_bin()
        .args([
            "--source",
            src.path().to_str().unwrap(),
            "--destination",
            dest.path().to_str().unwrap(),
        ])
        .assert()
        .success();

    let expected_year = Local::now().year();
    assert!(dest
        .path()
        .join(expected_year.to_string())
        .join("IMG_9999.JPG")
        .exists());
}

#[test]
fn rejects_missing_source_directory() {
    let dest = tempdir().unwrap();
    organizer_bin()
        .args([
            "--source",
            "/this/path/does/not/exist/hopefully",
            "--destination",
            dest.path().to_str().unwrap(),
        ])
        .assert()
        .failure();
}
