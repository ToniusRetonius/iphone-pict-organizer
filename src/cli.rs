//! Command line interface definition.

use std::path::PathBuf;

use clap::Parser;

/// Reorganizes an iPhone photo/video backup into a clean `Destination/YYYY[/Month]` structure.
#[derive(Debug, Parser, Clone)]
#[command(name = "photo-organizer", version, about, long_about = None)]
pub struct Args {
    /// Root folder of the exported iPhone backup (scanned recursively).
    #[arg(long, short = 's', value_name = "DIR")]
    pub source: PathBuf,

    /// Destination root folder that will contain the year (or year/month) subfolders.
    #[arg(long, short = 'd', value_name = "DIR")]
    pub destination: PathBuf,

    /// Move files instead of copying them. Default is a safe copy that never touches originals.
    #[arg(long)]
    pub r#move: bool,

    /// Show exactly what would happen without creating, copying, moving, or deleting anything.
    #[arg(long)]
    pub dry_run: bool,

    /// After each copy/move, verify integrity by comparing SHA-256 hashes of source and destination.
    #[arg(long)]
    pub verify: bool,

    /// Organize into `Destination/YYYY/Month/` instead of just `Destination/YYYY/`.
    #[arg(long)]
    pub month_folders: bool,

    /// Number of worker threads to use. Defaults to the number of logical CPUs.
    #[arg(long, value_name = "N")]
    pub threads: Option<usize>,

    /// Path to the operation log file.
    #[arg(long, value_name = "FILE", default_value = "organizer.log")]
    pub log_path: PathBuf,
}

impl Args {
    /// Parses CLI arguments from `std::env::args`.
    pub fn parse_args() -> Self {
        Args::parse()
    }
}
