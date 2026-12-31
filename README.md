# QuickTagger

A Rust desktop library, tag editor and downloader for MP3, FLAC, WAV and MP4.

![QuickTagger details view, tag editor and player](docs/screenshots/library.png)

| Batch tagging | Artist review |
| --- | --- |
| [![Batch tools](docs/screenshots/batch.png)](docs/screenshots/batch.png) | [![Review choices with playback](docs/screenshots/review.png)](docs/screenshots/review.png) |

Windows screenshots use sample data. Colours follow the [DJ TechSane palette](https://techsane.co.uk/).

## Windows

Download **QuickTagger-Windows-x64.msi** from [Releases](https://github.com/mvinaround/QuickTagger/releases/latest) to install for your Windows account. Close running copies before upgrading. Open the MSI, choose **Next → Install**, then leave **Launch QuickTagger** checked and click **Finish**. Open QuickTagger from the Start menu for later sessions. Running the same MSI again opens maintenance options.

The installer adds a Start menu shortcut and **Open with QuickTagger** for MP3, FLAC, WAV and MP4 files without changing your default player. On Windows 11, look under **Show more options** or **Open with**. Uninstall from Windows Settings → Apps → Installed apps.

Right-click a folder or its empty background and select **Open in QuickTagger**. On Windows 11 use **Show more options** or **Shift+F10** for the classic menu. Only supported files directly inside the folder are imported. Install the updated MSI to register these actions.

The standalone EXE runs without installing and also accepts files and folders on the command line. The Windows builds are unsigned.

## macOS

Extract the macOS zip and move QuickTagger.app to Applications. The bundle is ad-hoc signed.

## First launch

QuickTagger checks yt-dlp, FFmpeg, FFprobe and FFplay on startup. If a tool is missing or cannot run, click **Install latest tools**. The app downloads the latest release packages, checks their SHA-256 digests, and runs each executable before activating them. The tools are available immediately. Close the setup window to work on local tags without installing.

Open **Settings > Media tools…** to reinstall or update later. QuickTagger stores its own tools under `%LOCALAPPDATA%\QuickTagger\tools` on Windows and `~/Library/Application Support/QuickTagger/tools` on macOS. Downloads come from the yt-dlp GitHub releases, Gyan's Windows FFmpeg release builds, and Martin Riedl's macOS FFmpeg release builds.

Each launch checks the installed yt-dlp and FFmpeg versions against the stable releases in the background. Open **Settings → Media tools** to see the results. **Tool updates** appears in the header when a newer release is available. Click **Update tools** to install the verified toolset. Going offline leaves local editing and the installed tools available.

## Remux existing files

Right-click a library track and choose **Open in folder** to select it in Explorer or Finder. Choose **Remux…** to open the **Remuxer** tab. Process the focused track, checked search results or files selected from disk.

**Stream copy** rebuilds the container without changing codecs. **VEGAS compatibility** uses the first video and audio streams in MP4 files and converts incompatible streams as needed. MP3, WAV and FLAC use stream copy in either mode. Copies go beside the originals or in your chosen folder. Existing destinations are never overwritten.

Watch the status column for file progress and the header for batch progress. FFmpeg progress uses media timestamps and stops at 99% while QuickTagger verifies the output. Files with unknown duration may jump straight to verification. See Activity for errors.

## MP4 for VEGAS

Under **Download**, select **MP4** and enable **Auto-remux for VEGAS** before queuing a video or playlist. The option starts off and is remembered on this computer. Each queued URL keeps the setting it had when added.

For a file already on disk, right-click its library row and choose **Export VEGAS copy…**. Choose a new MP4 filename. QuickTagger preserves the original and refuses to overwrite an existing destination.

The export rebuilds the MP4 container with the first video and first audio stream, if present. It copies H.264 8-bit 4:2:0 video and AAC-LC audio. Other video, including VP9 and AV1, is encoded to H.264. Other audio is converted to stereo AAC. Conversion can take time and can reduce quality. Extra tracks and subtitles are omitted. QuickTagger checks the resulting codecs and duration before saving.

## Background checks

Select tracks and click **Queue checks** to find missing artists. You can add more tracks, browse, play, import and edit other files while the queue runs. **Force recheck** always requests a fresh search, even for an existing artist. Checks run in order. Duplicate pending requests are ignored.

Open **Review (N)** when ready. **Back to library** keeps your selections while you work. New results wait for the next review. Pending checks and unsaved choices last for the current session.

**Checked** means an artist was already present or a reviewed match was saved. **No match** means the lookup completed without a match. QuickTagger remembers both locally in the app data folder under `checks-v1`, keyed by a hash of path, size and modification time. The history adds no tags to media files. A file change or external move triggers a fresh check next time. Explicit batch edits still run when requested.

## Using the library

- **Download** accepts media and playlist URLs. Choose a destination and format, then click **Queue download**. You can queue another URL while the current one runs. Playlist files go into a subfolder named after the playlist. Pending entries appear below local files with progress percentages. Completed entries load their tags from disk. If one entry fails, check **Activity** for the reason. Remaining entries continue and existing files are never overwritten. Use only media you have permission to download.
- **Library** imports files individually or from a folder's top level. Click any cell in a track row to focus it in the editor and player. Checkboxes select the targets for batch tools. Library membership lasts for the current session.
- **Tag editor** changes the selected file's title, artist, album, genre and track number. Save track writes the edit to disk.
- **Batch** can normalize whitespace, fill missing fields from filenames, remove comments, and search the iTunes catalogue for missing album, genre, track number and cover art. Online lookup sends the relevant artist, title or album to Apple. Track lookup requires a matching artist and title, plus album when present. Artwork-only lookup can match by artist and album. Activity history reports missing matches and per-file errors.
- **Remove all tags** removes supported tag blocks and embedded cover art after confirmation. Audio/video stream properties remain. Each edit is staged in a sibling temporary file and checked before replacement.
- Click a details heading to sort or drag its divider to resize. You can scroll, search and sort during a job without changing its targets. Status shows each track's task or outcome. The top right estimates progress for the current stage. Open **Activity** for details.
- Right-click a track and choose **Force recheck** to search the catalogue again by title even when the file already has an artist. Choose a candidate and save, or cancel to keep the file unchanged. The current rename setting applies on save.
- **Clear list** unloads the entire library and resets the search. **Remove checked** unloads only visible checked tracks. Neither deletes files. Save pending edits first.
- Double-click a track to play it. The bottom player shows embedded artwork and has previous/next, ten-second skips, a seek bar, loop, mute and volume. Space toggles playback outside text fields. Use **Video** for MP4.
- **Trim** lets you set start and end times in seconds or use the playhead. Preview the selection and export a new file in the original format. FFmpeg re-encodes the selection. Existing files are never overwritten.

## Build

Install stable Rust and the platform's native build tools. Run `cargo build --release --locked`. On macOS run `bash packaging/macos.sh` after building. The GitHub Actions workflow tests and packages Windows first, then macOS.

`cargo test --locked` exercises tag repair, comment cleanup, manual edits, tag stripping and media decoding for all four formats using FFmpeg-generated fixtures. For a downloader integration test, set `QUICKTAGGER_TEST_URL` to an HTTP URL serving a short MP4 fixture and run `cargo test download_all_formats -- --ignored`.

## Search and display

Use the header's **Settings** menu to change the whole interface from 75% to 200%. QuickTagger starts at 150% and remembers the selected scale on this computer.

Search the library or artist review by title, album or artist. Library search also checks filenames. Turn on **Regex** for case-insensitive patterns such as `^Last Christmas$` or `snow|winter`. **Clear** restores the full list.

In the library, **All**, **None** and batch operations apply to visible results. Hidden tracks keep their checkboxes. In review, filtering preserves choices and **Save all** includes choices hidden by the search. A matching candidate album or performer narrows the choices in the dropdown.

## Repair downloaded and numbered tracks

Open an artist dropdown and type to search its candidates by artist or album. Enter selects the first match for your query. Escape keeps the previous choice.

Use **Play** beside a review title to hear the local file while choosing an artist. Selecting another track switches playback and keeps your choices. Pause from the row or use the shared bottom player to seek and stop. Saving or cancelling also stops playback.

Use **Batch → Apply checked options** to repair existing files. QuickTagger reads numbered filenames such as `02 - Wham! - Last Christmas (Official Video).mp3` as track 2, artist Wham!, title Last Christmas. It retains meaningful version and remix labels.

**Clean yt-dlp tags and remove web metadata** targets older downloads with a bracketed YouTube ID. It uses the performer credited in the video title, removes video labels, generic Music genres, web descriptions, upload dates, URLs and comments, and preserves album artwork. New downloads use selected music fields and readable filenames. A destination collision is reported in the activity log.

To use a second folder as a reference, add it to the library, click **None**, then add the folder to repair. Only checked files are targets. QuickTagger looks for the same normalized title and a duration within half a second. Review the suggested performers before saving. **Find missing artists and titles** also offers online candidates when a local match is unavailable. Multiple candidates require a choice.

Batch processing saves local repairs first, reviews missing artists, and writes catalogue fields before the artwork pass reads the saved tags. Activity history shows each stage.

Open **Settings → Open diagnostic log** for the timestamped local log. On Windows it lives at %LOCALAPPDATA%\QuickTagger\logs\quicktagger.log. On macOS it lives at ~/Library/Logs/QuickTagger/logs/quicktagger.log. It records local media paths, operations and errors, omits URLs, and retains the previous log after rotation.

**Rename last** is enabled by default in Batch tools. It uses the saved artist and title to create Artist - Title.ext in the same folder after the artwork pass. Missing tags and filename collisions are reported in the activity log. The single-track editor also offers **Save and rename**.

## Icons

QuickTagger embeds a subset of [Bootstrap Icons 1.13.1](https://github.com/twbs/icons/tree/v1.13.1) under the [MIT licence](assets/bootstrap-icons/LICENSE). No system icon font is required.
