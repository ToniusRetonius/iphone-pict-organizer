//! Ties scanning, date detection, duplicate resolution, filesystem
//! operations, hashing, logging, and progress reporting together into the
//! end-to-end run.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rayon::prelude::*;

use crate::cli::Args;
use crate::duplicate::DuplicateResolver;
use crate::errors::{AppError, AppResult};
use crate::filesystem;
use crate::hashing;
use crate::logger;
use crate::metadata::{self, CaptureDate};
use crate::progress::{ScanProgress, WorkProgress};
use crate::scanner::{self, MediaFile, MediaGroup};

/// Aggregate counts for the whole run, printed as a final summary.
#[derive(Debug, Default)]
pub struct RunSummary {
    pub dirs_scanned: usize,
    pub files_found: u64,
    pub files_skipped_unsupported: usize,
    pub processed: u64,
    pub errors: u64,
    pub verification_failures: u64,
}

#[derive(Default)]
struct Counters {
    processed: AtomicU64,
    errors: AtomicU64,
    verification_failures: AtomicU64,
}

/// Runs a full organize pass according to `args`.
pub fn run(args: &Args) -> AppResult<RunSummary> {
    validate_paths(args)?;

    if let Some(threads) = args.threads {
        let _ = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build_global();
    }

    let scan_progress = ScanProgress::new();
    let scan_result = scanner::scan(&args.source, &scan_progress)?;
    let files_found: u64 = scan_result
        .groups
        .iter()
        .map(|g| g.files.len() as u64)
        .sum();
    scan_progress.finish(scan_result.dirs_scanned, files_found);

    let total_bytes: u64 = scan_result
        .groups
        .iter()
        .flat_map(|g| g.files.iter())
        .map(|f| filesystem::file_size(&f.path))
        .sum();

    let work_progress = WorkProgress::new(files_found, total_bytes);
    let resolver = DuplicateResolver::new();
    let counters = Counters::default();

    if !args.dry_run {
        filesystem::ensure_dir(&args.destination)?;
    }

    scan_result.groups.par_iter().for_each(|group| {
        process_group(group, args, &resolver, &work_progress, &counters);
    });

    work_progress.finish();

    let summary = RunSummary {
        dirs_scanned: scan_result.dirs_scanned,
        files_found,
        files_skipped_unsupported: scan_result.files_skipped,
        processed: counters.processed.load(Ordering::Relaxed),
        errors: counters.errors.load(Ordering::Relaxed),
        verification_failures: counters.verification_failures.load(Ordering::Relaxed),
    };

    logger::log_summary(
        summary.processed,
        scan_result.files_skipped as u64,
        summary.errors,
        args.dry_run,
    );

    Ok(summary)
}

fn validate_paths(args: &Args) -> AppResult<()> {
    if !args.source.is_dir() {
        return Err(AppError::InvalidSource(args.source.clone()));
    }
    if args.destination.exists() && !args.destination.is_dir() {
        return Err(AppError::InvalidDestination(args.destination.clone()));
    }
    Ok(())
}

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn month_name(month: u32) -> &'static str {
    if month == 0 || month > 12 {
        return "Unknown";
    }
    MONTH_NAMES[(month - 1) as usize]
}

fn destination_dir_for(destination: &Path, date: CaptureDate, month_folders: bool) -> PathBuf {
    let mut dir = destination.join(date.year.to_string());
    if month_folders {
        dir = dir.join(month_name(date.month));
    }
    dir
}

fn process_group(
    group: &MediaGroup,
    args: &Args,
    resolver: &DuplicateResolver,
    progress: &WorkProgress,
    counters: &Counters,
) {
    let reference = group.reference_file();
    let capture_date = metadata::determine_capture_date(&reference.path, reference.kind);
    logger::log_date_detected(
        &reference.path,
        capture_date.year,
        capture_date.month,
        &capture_date.source.to_string(),
    );
    let dest_dir = destination_dir_for(&args.destination, capture_date, args.month_folders);

    for file in &group.files {
        process_single_file(file, &dest_dir, args, resolver, progress, counters);
    }
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "unknown".to_string())
}

fn process_single_file(
    file: &MediaFile,
    dest_dir: &Path,
    args: &Args,
    resolver: &DuplicateResolver,
    progress: &WorkProgress,
    counters: &Counters,
) {
    let file_name = file_name_of(&file.path);
    let size = filesystem::file_size(&file.path);

    if args.dry_run {
        let dest_path = resolver.reserve(dest_dir, &file_name);
        if file_name_of(&dest_path) != file_name {
            logger::log_duplicate_rename(&file.path, &file_name, &dest_path);
        }
        let op = if args.r#move {
            "dry_run_move"
        } else {
            "dry_run_copy"
        };
        logger::log_operation(op, &file.path, &dest_path);
        counters.processed.fetch_add(1, Ordering::Relaxed);
        progress.record_file(&file_name, size);
        return;
    }

    if let Err(e) = filesystem::ensure_dir(dest_dir) {
        logger::log_error(&file.path, &e.to_string());
        counters.errors.fetch_add(1, Ordering::Relaxed);
        progress.record_file(&file_name, size);
        return;
    }

    let dest_path = resolver.reserve(dest_dir, &file_name);
    if file_name_of(&dest_path) != file_name {
        logger::log_duplicate_rename(&file.path, &file_name, &dest_path);
    }

    let expected_hash = if args.verify {
        match hashing::hash_file(&file.path) {
            Ok(hash) => Some(hash),
            Err(e) => {
                logger::log_error(&file.path, &e.to_string());
                None
            }
        }
    } else {
        None
    };

    let op_name = if args.r#move { "move" } else { "copy" };
    let result = if args.r#move {
        filesystem::move_file(&file.path, &dest_path)
    } else {
        filesystem::copy_file(&file.path, &dest_path)
    };

    match result {
        Ok(_) => {
            logger::log_operation(op_name, &file.path, &dest_path);
            if let Some(expected) = expected_hash {
                verify_and_record(&file.path, &dest_path, &expected, counters);
            }
            counters.processed.fetch_add(1, Ordering::Relaxed);
        }
        Err(e) => {
            logger::log_error(&file.path, &e.to_string());
            counters.errors.fetch_add(1, Ordering::Relaxed);
        }
    }

    progress.record_file(&file_name, size);
}

fn verify_and_record(source: &Path, dest: &Path, expected_hash: &str, counters: &Counters) {
    match hashing::hash_file(dest) {
        Ok(actual) if actual == expected_hash => {}
        Ok(_) => {
            logger::log_verification_mismatch(source, dest);
            counters
                .verification_failures
                .fetch_add(1, Ordering::Relaxed);
        }
        Err(e) => {
            logger::log_error(dest, &e.to_string());
            counters
                .verification_failures
                .fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::DateSource;

    #[test]
    fn month_name_maps_correctly() {
        assert_eq!(month_name(1), "January");
        assert_eq!(month_name(12), "December");
        assert_eq!(month_name(0), "Unknown");
        assert_eq!(month_name(13), "Unknown");
    }

    #[test]
    fn destination_dir_without_month_folders() {
        let date = CaptureDate {
            year: 2023,
            month: 7,
            source: DateSource::FilesystemModified,
        };
        let dir = destination_dir_for(Path::new("/out"), date, false);
        assert_eq!(dir, PathBuf::from("/out/2023"));
    }

    #[test]
    fn destination_dir_with_month_folders() {
        let date = CaptureDate {
            year: 2023,
            month: 7,
            source: DateSource::FilesystemModified,
        };
        let dir = destination_dir_for(Path::new("/out"), date, true);
        assert_eq!(dir, PathBuf::from("/out/2023/July"));
    }
}
