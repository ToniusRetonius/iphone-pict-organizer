//! Logging setup: a human-readable console (via `tracing`) plus a durable,
//! structured `organizer.log` audit trail of every operation performed.

use std::path::Path;

use tracing::level_filters::LevelFilter;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::fmt;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

use crate::errors::{AppError, AppResult};

/// Target used for every audit-log record so it can be routed to
/// `organizer.log` independently of ordinary console diagnostics.
const AUDIT_TARGET: &str = "audit";

/// Owns the background worker for the non-blocking log file writer. Must be
/// kept alive for the lifetime of the program; dropping it flushes and stops
/// the writer.
pub struct LoggerHandles {
    _audit_guard: WorkerGuard,
}

/// Initializes both the console diagnostics subscriber and the structured
/// `organizer.log` audit trail. Must be called once, at startup.
pub fn init(log_path: &Path) -> AppResult<LoggerHandles> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .map_err(|source| AppError::LogFile {
            path: log_path.to_path_buf(),
            source,
        })?;
    let (non_blocking, guard) = tracing_appender::non_blocking(file);

    let audit_layer = fmt::layer()
        .with_writer(non_blocking)
        .with_ansi(false)
        .with_target(false)
        .with_level(true)
        .with_filter(Targets::new().with_target(AUDIT_TARGET, LevelFilter::INFO));

    let console_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    let console_layer = fmt::layer()
        .with_writer(std::io::stderr)
        .with_target(false)
        .with_filter(console_filter);

    tracing_subscriber::registry()
        .with(audit_layer)
        .with(console_layer)
        .init();

    Ok(LoggerHandles {
        _audit_guard: guard,
    })
}

/// Records a successful copy or move.
pub fn log_operation(operation: &str, source: &Path, destination: &Path) {
    tracing::info!(
        target: AUDIT_TARGET,
        operation,
        source = %source.display(),
        destination = %destination.display(),
    );
}

/// Records that a destination filename collided and was renamed.
pub fn log_duplicate_rename(source: &Path, original_name: &str, final_destination: &Path) {
    tracing::info!(
        target: AUDIT_TARGET,
        operation = "duplicate_rename",
        source = %source.display(),
        original_name,
        final_destination = %final_destination.display(),
    );
}

/// Records a file that was scanned but not processed.
pub fn log_skip(path: &Path, reason: &str) {
    tracing::warn!(
        target: AUDIT_TARGET,
        operation = "skip",
        path = %path.display(),
        reason,
    );
}

/// Records an error encountered while processing a file.
pub fn log_error(path: &Path, message: &str) {
    tracing::error!(
        target: AUDIT_TARGET,
        operation = "error",
        path = %path.display(),
        message,
    );
}

/// Records a `--verify` hash mismatch between source and destination.
pub fn log_verification_mismatch(source: &Path, destination: &Path) {
    tracing::error!(
        target: AUDIT_TARGET,
        operation = "verify_mismatch",
        source = %source.display(),
        destination = %destination.display(),
    );
}

/// Records which metadata source was used to determine a group's capture
/// date (useful for auditing surprising placements).
pub fn log_date_detected(path: &Path, year: i32, month: u32, date_source: &str) {
    tracing::info!(
        target: AUDIT_TARGET,
        operation = "date_detected",
        path = %path.display(),
        year,
        month,
        date_source,
    );
}

/// Records a run-level summary line at the end of processing.
pub fn log_summary(processed: u64, skipped: u64, errors: u64, dry_run: bool) {
    tracing::info!(
        target: AUDIT_TARGET,
        operation = "summary",
        processed,
        skipped,
        errors,
        dry_run,
    );
}
