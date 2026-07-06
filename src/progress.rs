//! Progress reporting for the scanning and processing phases.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use indicatif::{ProgressBar, ProgressStyle};

/// Lightweight progress reporter used while recursively walking the source
/// tree, before the total amount of work is known.
#[derive(Clone)]
pub struct ScanProgress {
    bar: ProgressBar,
    files_found: Arc<AtomicU64>,
}

impl ScanProgress {
    pub fn new() -> Self {
        let bar = ProgressBar::new_spinner();
        bar.set_style(
            ProgressStyle::with_template("{spinner:.green} scanning… folders: {msg}")
                .unwrap_or_else(|_| ProgressStyle::default_spinner()),
        );
        bar.enable_steady_tick(Duration::from_millis(120));
        Self {
            bar,
            files_found: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn set_dirs_scanned(&self, dirs: usize) {
        self.bar.set_message(format!(
            "{dirs} scanned, {files} media files found",
            files = self.files_found.load(Ordering::Relaxed)
        ));
    }

    pub fn inc_files_found(&self) {
        self.files_found.fetch_add(1, Ordering::Relaxed);
    }

    pub fn finish(&self, dirs_scanned: usize, files_found: u64) {
        self.bar.finish_with_message(format!(
            "done: {dirs_scanned} folders scanned, {files_found} media files found"
        ));
    }
}

impl Default for ScanProgress {
    fn default() -> Self {
        Self::new()
    }
}

/// Progress reporter for the copy/move phase. Tracks bytes transferred so
/// that percentage, ETA, and throughput are based on actual data volume
/// rather than a naive file count.
#[derive(Clone)]
pub struct WorkProgress {
    bar: ProgressBar,
    files_processed: Arc<AtomicU64>,
    total_files: u64,
}

impl WorkProgress {
    pub fn new(total_files: u64, total_bytes: u64) -> Self {
        let bar = ProgressBar::new(total_bytes.max(1));
        bar.set_style(
            ProgressStyle::with_template(
                "{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {percent}% \
                 {bytes}/{total_bytes} ({bytes_per_sec}, ETA {eta}) {msg}",
            )
            .unwrap_or_else(|_| ProgressStyle::default_bar())
            .progress_chars("#>-"),
        );
        bar.enable_steady_tick(Duration::from_millis(120));
        Self {
            bar,
            files_processed: Arc::new(AtomicU64::new(0)),
            total_files,
        }
    }

    /// Call once a file has been fully processed (copied/moved/skipped).
    pub fn record_file(&self, current_file_name: &str, bytes_added: u64) {
        let processed = self.files_processed.fetch_add(1, Ordering::Relaxed) + 1;
        self.bar.set_message(format!(
            "files {processed}/{total} — {current_file_name}",
            total = self.total_files
        ));
        self.bar.inc(bytes_added);
    }

    pub fn finish(&self) {
        self.bar.finish_with_message("complete");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_progress_tracks_files_found() {
        let p = ScanProgress::new();
        p.inc_files_found();
        p.inc_files_found();
        assert_eq!(p.files_found.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn work_progress_tracks_files_processed() {
        let p = WorkProgress::new(3, 300);
        p.record_file("a.jpg", 100);
        p.record_file("b.jpg", 100);
        assert_eq!(p.files_processed.load(Ordering::Relaxed), 2);
    }
}
