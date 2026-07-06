//! Centralized error types for the photo organizer.

use std::path::PathBuf;
use thiserror::Error;

/// Top level error type returned by fallible operations across the crate.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("source directory does not exist or is not a directory: {0}")]
    InvalidSource(PathBuf),

    #[error("destination path exists but is not a directory: {0}")]
    InvalidDestination(PathBuf),

    #[error("failed to create directory {path}: {source}")]
    CreateDir {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to copy {from} -> {to}: {source}")]
    Copy {
        from: PathBuf,
        to: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to move {from} -> {to}: {source}")]
    Move {
        from: PathBuf,
        to: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to read metadata for {path}: {source}")]
    Metadata {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to hash file {path}: {source}")]
    Hashing {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to open log file {path}: {source}")]
    LogFile {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Convenience result alias used throughout the crate.
pub type AppResult<T> = Result<T, AppError>;
