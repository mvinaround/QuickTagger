use crate::{media, rename};
use anyhow::{ensure, Context, Result};
use lofty::{config::WriteOptions, file::TaggedFileExt, prelude::TagExt};
use std::path::Path;

#[cfg(test)]
fn export(source: &Path, target: &Path, start: f64, end: f64) -> Result<()> {
    export_with_progress(source, target, start, end, |_| {})
}
pub fn export_with_progress(
    source: &Path,
    target: &Path,
    start: f64,
    end: f64,
    progress: impl FnMut(u8),
) -> Result<()> {
    let ext = source
        .extension()
        .and_then(|s| s.to_str())
        .context("Missing source extension")?
        .to_lowercase();
    ensure!(
        target
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case(&ext)),
        "Choose a .{ext} destination"
    );
    ensure!(
        !target.try_exists()?,
        "Choose a new filename. The destination already exists."
    );
    let duration = media::inspect(source)?.1.as_secs_f64();
    ensure!(
        start >= 0. && end > start && end <= duration + 0.01,
        "Invalid trim range"
    );
    let folder = target.parent().context("Missing destination folder")?;
    let stage = tempfile::tempdir_in(folder)?;
    let output = stage.path().join(format!("clip.{ext}"));
    let mut cmd = media::command("ffmpeg");
    cmd.args([
        "-nostdin",
        "-loglevel",
        "error",
        "-ss",
        &format!("{start:.6}"),
        "-i",
    ])
    .arg(source)
    .args([
        "-t",
        &format!("{:.6}", end - start),
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
    ]);
    match ext.as_str() {
        "mp3" => cmd.args(["-map", "0:a:0", "-c:a", "libmp3lame", "-q:a", "0"]),
        "flac" => cmd.args(["-map", "0:a:0", "-c:a", "flac"]),
        "wav" => cmd.args(["-map", "0:a:0", "-c:a", "pcm_s24le"]),
        "mp4" => cmd.args([
            "-map",
            "0:V:0?",
            "-map",
            "0:a:0?",
            "-c:v",
            "libx264",
            "-crf",
            "18",
            "-preset",
            "fast",
            "-c:a",
            "aac",
            "-b:a",
            "256k",
            "-movflags",
            "+faststart",
        ]),
        _ => anyhow::bail!("Unsupported trim format"),
    };
    crate::encoding::run(&mut cmd, &output, end - start, progress)?;
    let original = lofty::read_from_path(source)?;
    for tag in original.tags() {
        if tag.tag_type() != lofty::tag::TagType::Id3v1 {
            let mut copy = tag.clone();
            copy.remove_key(&lofty::tag::ItemKey::Length);
            copy.save_to_path(&output, WriteOptions::default())?;
        }
    }
    let actual = media::inspect(&output)?.1.as_secs_f64();
    ensure!(
        actual > 0. && (actual - (end - start)).abs() < 0.5,
        "Unexpected output duration ({actual:.2}s)"
    );
    rename::move_exclusive(&output, target).context("Could not save trimmed copy")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exports_selected_interval_without_overwriting() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for fmt in media::FORMATS {
            let source = dir.path().join(format!("original.{fmt}"));
            let target = dir.path().join(format!("cut.{fmt}"));
            let mut cmd = media::command("ffmpeg");
            cmd.args(["-loglevel", "error", "-f", "lavfi", "-i", "anullsrc=d=3"]);
            if fmt == "mp4" {
                cmd.args(["-f", "lavfi", "-i", "color=size=64x64:duration=3"]);
            }
            ensure!(
                cmd.args(["-metadata", "title=Original"])
                    .arg(&source)
                    .status()?
                    .success(),
                "fixture"
            );
            let before = std::fs::read(&source)?;
            export(&source, &target, 0.625, 1.875)?;
            assert_eq!(std::fs::read(&source)?, before);
            assert!(export(&source, &target, 0., 1.).is_err());
            assert!(export(&source, &source, 0., 1.).is_err());
            let (values, time) = media::inspect(&target)?;
            assert!((time.as_secs_f64() - 1.25).abs() < 0.15, "{fmt} {time:?}");
            assert_eq!(values[0], "Original", "{fmt}");
        }
        Ok(())
    }
}
