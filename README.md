# photo-organizer

A fast, safe command-line tool (written in Rust) that reorganizes an iPhone
photo/video backup — exported to a local folder as a scattered pile of
`100APPLE/`, `101APPLE/`, `DCIM/`, etc. — into a clean

```
Destination/
    2017/
    2018/
    2019/
    ...
```

structure, one folder per year the media was actually taken (or, optionally,
per year **and** month).

## Features

- Recursively scans the entire source tree.
- Supports images (`jpg`, `jpeg`, `heic`, `png`, `gif`, `tiff`, `raw`, `dng`)
  and videos (`mov`, `mp4`, `m4v`, `avi`).
- Determines the capture year from, in priority order: EXIF
  `DateTimeOriginal` → other EXIF capture dates → embedded MP4/MOV metadata →
  filesystem creation time → filesystem modification time.
- Detects Apple Live Photos (`IMG_1234.HEIC` + `IMG_1234.MOV`) and keeps both
  halves of the pair together in the same destination folder.
- Never overwrites a file. Name collisions get an automatic
  `IMG_0001 (1).JPG`, `IMG_0001 (2).JPG`, ... suffix.
- Copies by default; `--move` is opt-in and explicit.
- Preserves modification/access timestamps on every copied/moved file.
- Parallelized with [rayon](https://docs.rs/rayon) to comfortably handle
  100,000+ files.
- Streams file I/O — never loads a whole file into memory, even for hashing.
- Live progress bar: folders scanned, files processed, current file,
  percentage, elapsed time, ETA, and throughput.
- Structured `organizer.log` audit trail of every copy, move, rename, skip,
  and error.
- `--dry-run` to preview exactly what would happen.
- `--verify` to SHA-256-check every copy/move against its source.

## Installation

Requires a stable Rust toolchain (1.74+). Install one via
[rustup](https://rustup.rs/) if you don't have it:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Then build the project:

```sh
git clone <this-repo>
cd command-line-iphone-pictures-organizer
cargo build --release
```

The compiled binary will be at `target/release/photo-organizer` (or
`target\release\photo-organizer.exe` on Windows). Copy it anywhere on your
`PATH`, or invoke it directly by path.

## Usage

```sh
photo-organizer --source "/Users/me/iPhoneBackup" --destination "/Users/me/SortedPhotos"
```

Move instead of copy:

```sh
photo-organizer --source "D:\iPhone" --destination "D:\Photos" --move
```

Preview without changing anything:

```sh
photo-organizer --source ./backup --destination ./sorted --dry-run
```

Organize into year **and** month folders, with integrity verification:

```sh
photo-organizer --source ./backup --destination ./sorted --month-folders --verify
```

### CLI flags

| Flag | Default | Description |
|---|---|---|
| `--source <DIR>` / `-s` | *(required)* | Root folder of the exported iPhone backup. Scanned recursively. |
| `--destination <DIR>` / `-d` | *(required)* | Root folder that will contain the `YYYY[/Month]` output structure. Created if it doesn't exist. |
| `--move` | off (copy) | Move files instead of copying. Copy is always the safe default — originals are never touched unless this flag is passed. |
| `--dry-run` | off | Print exactly what would happen — no directories created, no files copied/moved/deleted. |
| `--verify` | off | After each copy/move, SHA-256-hash the source (captured before the operation) and the destination, and report any mismatch. |
| `--month-folders` | off | Organize as `Destination/YYYY/Month/` instead of just `Destination/YYYY/`. |
| `--threads <N>` | number of logical CPUs | Number of worker threads used for the parallel copy/move phase. |
| `--log-path <FILE>` | `organizer.log` | Path to the structured operation log. |

Run `photo-organizer --help` for the full, generated reference.

## How the destination is chosen

For every file, the tool tries these sources in order and uses the first one
that yields a valid date:

1. **EXIF `DateTimeOriginal`** — the gold standard for photos.
2. **Other EXIF capture dates** (`DateTimeDigitized`, `DateTime`).
3. **Embedded video metadata** — the `moov/mvhd` box's `creation_time` for
   `mp4`/`mov`/`m4v` containers.
4. **Filesystem creation time.**
5. **Filesystem last-modification time.**

Live Photo pairs (an image and a video sharing the same base filename in the
same folder, e.g. `IMG_1234.HEIC` + `IMG_1234.MOV`) are detected up front and
always placed together, using the **image's** date as the authority for the
whole pair — Live Photo companion videos frequently lack reliable capture
metadata of their own.

## Duplicate handling

Destination filenames are never overwritten. If `IMG_0001.JPG` already
exists at the destination (either from a previous run or from another file
processed in this run), the incoming file becomes `IMG_0001 (1).JPG`, then
`IMG_0001 (2).JPG`, and so on. This resolution is thread-safe: concurrent
workers racing to write the same filename will never collide.

## Logging

Every run appends structured entries to `organizer.log` (path configurable
via `--log-path`), including:

- the detected capture date and which metadata tier produced it,
- every copy/move (source → destination),
- every duplicate-name rename,
- every skipped (unsupported) file,
- every error,
- a final run summary.

Console output stays terse (progress bar + warnings/errors); the full audit
trail always goes to the log file, even during a `--dry-run`.

## Performance considerations

- The whole tree is scanned once up front to build the list of files (and
  group Live Photo pairs), then processed in parallel with
  [rayon](https://docs.rs/rayon), scaling with `--threads` or the number of
  logical CPUs by default.
- All file I/O — hashing and copying — streams through fixed-size buffers
  (64 KiB), so memory use stays flat regardless of file size or library
  size (tested conceptually against 100,000+ file runs).
- `--verify` roughly doubles I/O per file (source + destination hash) and
  will slow down large runs; only enable it when you need the guarantee.
- Moving within the same filesystem is an atomic rename; moving across
  filesystems/devices automatically falls back to copy-then-delete.

## Limitations

- **Filesystem creation time ranks above modification time** in the date
  priority chain (as specified). In practice, when a backup is freshly
  copied onto a new disk, the *creation* (birth) time of every file is
  "now" — the moment of copying — while the *modification* time is often
  the one preserved from the original device. This means files with **no**
  EXIF/embedded-video date at all (the bottom of the priority chain) can be
  sorted by "today" instead of their true capture date. This only affects
  files lacking any usable metadata; anything with EXIF or MP4/MOV metadata
  is unaffected.
- EXIF parsing relies on [kamadak-exif](https://docs.rs/kamadak-exif); some
  exotic/proprietary RAW variants may not expose a parseable EXIF block, in
  which case the tool falls through the remaining priority tiers.
- Embedded video metadata parsing supports the ISO base media / QuickTime
  `moov/mvhd` atom (used by `mp4`, `mov`, `m4v`). Legacy `avi` (RIFF)
  containers are not parsed for embedded dates and fall back to filesystem
  timestamps.
- Filesystem *creation* time is not available on every OS/filesystem
  combination (notably some older Linux filesystems); when unavailable, the
  tool transparently falls back to modification time.
- Cross-platform: builds and runs on Linux, macOS, and Windows. Path
  handling uses Rust's standard `Path`/`PathBuf`, which is
  platform-appropriate (forward slashes on Unix, `\` on Windows).

## Testing

```sh
cargo test
```

Runs unit tests (per-module logic: duplicate resolution, date-priority
parsing, extension classification, Live Photo grouping, timestamp
preservation, hashing) and integration tests (builds a fake backup tree with
synthetic EXIF/MP4 metadata, invokes the compiled binary, and asserts on the
resulting output structure — covering copy, move, dry-run, verify, duplicate
suffixes, Live Photo pairing, month-folders, and unsupported-file skipping).

## Project layout

```
src/
    main.rs        entry point: CLI parsing, logger init, run, summary
    cli.rs          clap-based argument definitions
    scanner.rs      recursive walk, extension classification, Live Photo grouping
    metadata.rs     capture-date priority chain (EXIF, MP4/MOV, filesystem)
    duplicate.rs    thread-safe destination filename collision resolution
    filesystem.rs   copy/move primitives, timestamp preservation
    hashing.rs      streaming SHA-256 for --verify
    logger.rs       organizer.log audit trail + console diagnostics
    progress.rs     indicatif-based progress reporting
    organizer.rs    orchestration: ties every module together, rayon parallelism
    errors.rs       centralized error types
tests/
    integration_test.rs
```
