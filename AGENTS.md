# QuickTagger contributor guide

These instructions apply throughout the repository.

## Development

QuickTagger is a native Rust desktop app built with eframe and egui. Build and test Windows x64 first, then package macOS. Use the checked-in Cargo.lock. Keep generated executables and app bundles in the ignored target or dist directories.

| File | Responsibility |
| --- | --- |
| src/remux.rs | Remuxer tab, batch stream copy and output validation |
| src/encoding.rs | FFmpeg timestamp progress for remux, conversion and trimming |
| src/checks.rs | Background artist checks and local file revision history |
| src/downloads.rs | Playlist discovery, download rows and per-entry progress |
| src/vegas.rs | Stream inspection, remuxing and H.264/AAC compatibility export |
| packaging/windows.ps1 and packaging/windows.wxs | Per-user MSI and Explorer actions |
| src/main.rs | Library selection, tag editor, download form, player lifecycle and UI events |
| src/media.rs | Tag reads and writes, catalogue lookup, artwork and yt-dlp arguments |
| src/review.rs | Batch artist lookup, candidate selection and reviewed writes |
| src/setup.rs | Startup tool checks, release downloads, verification and activation |
| src/media/tests.rs | Media round trips, downloader integration and artist review tests |
| packaging/macos.sh | Package the compiled binary into an ad-hoc signed Mac app |
| .github/workflows/build.yml | Build, test and upload Windows before starting macOS |

## Editing behavior

- A filename click focuses the single-track editor and player. Checkboxes choose batch targets. Keep those selections independent.
- Stage tag edits in the source directory, validate the result, then replace the original. Report failures per file and continue the batch.
- For missing-artist lookup, use the title tag or the filename fallback. Reuse lookups for repeated titles. Show exact-title candidates with album context and require a choice for ambiguous results. Recheck the current title and missing artist before writing a reviewed match.
- Run downloads, catalogue queries and installation on a worker. Return progress, completion and errors to the UI through events.
- Use the media command resolver so the downloader and player can find verified app-managed binaries. Preserve the single-button startup installation and activate a downloaded toolset only after every checksum and executable check succeeds.

## Verification

Run `cargo fmt --check`, `cargo test --release --locked`, and `cargo build --release --locked`. The media tests need FFmpeg and generate temporary fixtures for MP3, FLAC, WAV and MP4. Launch the built app when changing the UI.

Run the relevant opt-in checks when changing their workflows:

- `cargo test --release --locked vegas_playlist -- --ignored` uses QUICKTAGGER_PLAYLIST_URL with VP9/AAC followed by H.264/AAC.
- `cargo test --release --locked live_tool_updates -- --ignored` checks both release feeds.

- `cargo test --release --locked download_two_entries -- --ignored` uses QUICKTAGGER_PLAYLIST_URL pointing to a locally served HTML page titled Sample Playlist with two video elements. Keep pending downloads separate from batch targets until each file is validated.
- Run `./packaging/windows.ps1` after the Windows release build to create the MSI.

- `cargo test --release --locked review_batch_missing_artists -- --ignored` uses the live catalogue and FFmpeg fixtures.
- `cargo test --release --locked download_all_formats -- --ignored` uses yt-dlp and an HTTP-served video fixture specified by `QUICKTAGGER_TEST_URL`.
- `cargo test --release --locked install_latest_tools -- --ignored` downloads real packages into a temporary directory and verifies the binaries.

On a Mac, run `bash packaging/macos.sh` after the release build to produce `dist/QuickTagger-macOS.zip`. Update README.md when a change affects installation or how users operate the app.

When investigating a reported failure, check the persistent diagnostic log under the platform-specific path in README.md. The artwork pass must read tags from disk after repairs, artist review and catalogue saves.

File renaming runs after the artwork pass, preserves the media extension, and must never replace an existing destination. Keep the library and diagnostic log in sync with a successful rename.
