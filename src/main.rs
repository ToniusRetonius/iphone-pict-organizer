//! Entry point: parses CLI arguments, initializes logging, and runs the
//! organizer.

mod cli;
mod duplicate;
mod errors;
mod filesystem;
mod hashing;
mod logger;
mod metadata;
mod organizer;
mod progress;
mod scanner;

use std::process::ExitCode;

use cli::Args;

fn main() -> ExitCode {
    let args = Args::parse_args();

    let _logger_handles = match logger::init(&args.log_path) {
        Ok(handles) => handles,
        Err(e) => {
            eprintln!("failed to initialize logging: {e}");
            return ExitCode::FAILURE;
        }
    };

    if args.dry_run {
        println!("DRY RUN: no files will be created, copied, moved, or deleted.");
    }
    println!(
        "Organizing \"{}\" -> \"{}\" ({})",
        args.source.display(),
        args.destination.display(),
        if args.r#move { "move" } else { "copy" }
    );

    match organizer::run(&args) {
        Ok(summary) => {
            println!();
            println!(
                "Scan:      {} folders scanned, {} media files found ({} skipped as unsupported)",
                summary.dirs_scanned, summary.files_found, summary.files_skipped_unsupported
            );
            println!("Processed: {}", summary.processed);
            println!("Errors:    {}", summary.errors);
            if args.verify {
                println!("Verification failures: {}", summary.verification_failures);
            }
            println!("Log written to {}", args.log_path.display());

            if summary.errors > 0 || summary.verification_failures > 0 {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            eprintln!("fatal error: {e}");
            ExitCode::FAILURE
        }
    }
}
