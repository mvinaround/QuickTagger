# QuickTagger

A Rust desktop library, tag editor and downloader for MP3, FLAC, WAV and MP4.

## Windows

Run `quicktagger.exe` from the Windows build artifact. Downloading needs yt-dlp, ffmpeg and ffprobe on PATH. The player needs ffplay on PATH. Install the tools if needed, then restart QuickTagger.

```powershell
winget install --id yt-dlp.yt-dlp --exact
winget install --id Gyan.FFmpeg --exact
```

## macOS

Extract the macOS zip and move QuickTagger.app to Applications. The bundle is ad-hoc signed. On a Mac with Homebrew, install the media tools with `brew install yt-dlp ffmpeg`. Verify `ffplay -version` if playback is unavailable.

## Using the library

- **Downloader** accepts a single media URL. Choose the output directory and format. The completed file appears in the library. MP3, FLAC and WAV extract audio. MP4 downloads video with available audio. Converting lossy audio to FLAC or WAV preserves the decoded audio quality.
- **Library** imports files individually or from a folder's top level. Click a filename to edit it. Checkboxes select the targets for batch tools. Library membership lasts for the current session.
- **Tag editor** changes the selected file's title, artist, album, genre and track number. Save track writes the edit to disk.
- **Batch tools** can normalize whitespace, fill missing fields from filenames, remove comments, and search the iTunes catalogue for missing album, genre, track number and cover art. Online lookup sends the relevant artist, title or album to Apple. Track lookup requires a matching artist and title, plus album when present. Artwork-only lookup can match by artist and album. Activity history reports missing matches and per-file errors.
- **Remove all tags** removes supported tag blocks and embedded cover art after confirmation. Audio/video stream properties remain. Each edit is staged in a sibling temporary file and checked before replacement.
- **Play** opens the focused track in QuickTagger's FFplay player window. Press Space there to pause or resume, use the arrow keys to seek, or click Stop in QuickTagger.

## Build

Install stable Rust and the platform's native build tools. Run `cargo build --release --locked`. On macOS run `bash packaging/macos.sh` after building. The GitHub Actions workflow tests and packages Windows first, then macOS.

`cargo test --locked` exercises tag repair, comment cleanup, manual edits, tag stripping and media decoding for all four formats using FFmpeg-generated fixtures. For a downloader integration test, set `QUICKTAGGER_TEST_URL` to an HTTP URL serving a short MP4 fixture and run `cargo test download_all_formats -- --ignored`.

For missing artists, check the files in the library and open **Batch tools → Find missing artists by title**. The review lists exact-title catalogue matches with artist and album. Select the intended performer for ambiguous titles and save the reviewed choices together. Existing artists are skipped. If the title tag is empty, the lookup uses the filename stem.
