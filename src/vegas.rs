use super::{egui, media, rename, Desk, Event, Path, PathBuf};
use anyhow::{ensure, Context, Result};
use serde_json::Value;

#[derive(Debug, PartialEq)]
struct Streams {
    video_copy: bool,
    audio_copy: bool,
    audio: bool,
    duration: f64,
}
fn inspect(path: &Path) -> Result<Streams> {
    let output = media::command("ffprobe")
        .args([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ])
        .arg(path)
        .output()?;
    ensure!(
        output.status.success(),
        "FFprobe failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: Value = serde_json::from_slice(&output.stdout)?;
    let streams = data["streams"].as_array().context("No media streams")?;
    let video = streams
        .iter()
        .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1)
        .context("No video stream")?;
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");
    let duration = data["format"]["duration"]
        .as_str()
        .context("Unknown video duration")?
        .parse::<f64>()?;
    ensure!(duration > 0., "Empty video");
    Ok(Streams {
        video_copy: video["codec_name"] == "h264" && video["pix_fmt"] == "yuv420p",
        audio_copy: audio.is_none_or(|a| a["codec_name"] == "aac" && a["profile"] == "LC"),
        audio: audio.is_some(),
        duration,
    })
}

// Rebuild the MP4 container. Copy streams independently to avoid generation loss.
pub fn export(
    source: &Path,
    target: &Path,
    stage_changed: impl FnOnce(&'static str),
) -> Result<()> {
    ensure!(
        target
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mp4")),
        "Choose an MP4 filename"
    );
    ensure!(!target.try_exists()?, "Destination already exists");
    let input = inspect(source)?;
    let stage = tempfile::tempdir_in(target.parent().context("Missing output folder")?)?;
    let output = stage.path().join("video.mp4");
    let mut cmd = media::command("ffmpeg");
    cmd.args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(source)
        .args(["-map", "0:V:0", "-map", "0:a:0?", "-map_metadata", "0"]);
    if input.video_copy {
        cmd.args(["-c:v", "copy"]);
    } else {
        cmd.args([
            "-c:v",
            "libx264",
            "-preset",
            "fast",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
            "-vf",
            "pad=ceil(iw/2)*2:ceil(ih/2)*2",
        ]);
    }
    if input.audio_copy {
        cmd.args(["-c:a", "copy"]);
    } else {
        cmd.args([
            "-c:a",
            "aac",
            "-profile:a",
            "aac_low",
            "-b:a",
            "256k",
            "-ar",
            "48000",
            "-ac",
            "2",
        ]);
    }
    let action = if input.video_copy && input.audio_copy {
        "Remuxing"
    } else {
        "Converting"
    };
    stage_changed(action);
    let _ = crate::diagnostics::write(&format!(
        "VEGAS {action} · video copy={} · audio copy={}",
        input.video_copy, input.audio_copy
    ));
    let result = cmd
        .args(["-tag:v", "avc1", "-movflags", "+faststart"])
        .arg(&output)
        .output()?;
    ensure!(
        result.status.success(),
        "FFmpeg failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let check = inspect(&output)?;
    ensure!(
        check.video_copy
            && check.audio_copy
            && check.audio == input.audio
            && (check.duration - input.duration).abs() < 0.5,
        "Unexpected VEGAS output streams or duration"
    );
    media::read(&output)?;
    rename::move_exclusive(&output, target)?;
    Ok(())
}
impl Desk {
    pub fn vegas_copy(&mut self, ctx: &egui::Context, source: PathBuf) {
        let stem = source.file_stem().unwrap_or_default().to_string_lossy();
        let Some(target) = rfd::FileDialog::new()
            .set_directory(source.parent().unwrap_or(Path::new(".")))
            .set_file_name(format!("{stem} (VEGAS).mp4"))
            .add_filter("MP4", &["mp4"])
            .save_file()
        else {
            return;
        };
        self.queue(std::slice::from_ref(&source));
        self.job(ctx, "Preparing VEGAS copy", move |tx| {
            let result = export(&source, &target, |label| {
                let _ = tx.send(Event::Progress(label, 0, 0, Some(source.clone())));
            })
            .and_then(|_| media::read(&target));
            match result {
                Ok(fields) => {
                    let _ = tx.send(Event::Imported(target, fields));
                    let _ = tx.send(Event::Flag(source, "Done"));
                }
                Err(e) => {
                    let _ = tx.send(Event::Flag(source.clone(), "Error"));
                    let _ = tx.send(Event::Log(format!(
                        "VEGAS export failed for {}: {e:#}",
                        source.display()
                    )));
                }
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compatible_copy_and_vp9_conversion() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let encoders = media::command("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .output()?;
        let available = String::from_utf8_lossy(&encoders.stdout);
        for (video, audio) in [
            ("libx264", "aac"),
            (
                if available.contains("libvpx-vp9") {
                    "libvpx-vp9"
                } else {
                    "mpeg4"
                },
                "aac",
            ),
            (
                "libx264",
                if available.contains("libopus") {
                    "libopus"
                } else {
                    "mp3"
                },
            ),
        ] {
            let source = dir.path().join(format!("{video}-{audio}.mp4"));
            let target = source.with_extension("copy.mp4");
            let result = media::command("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=size=64x64:duration=1:rate=24000/1001",
                    "-f",
                    "lavfi",
                    "-i",
                    "anullsrc=d=1",
                    "-c:v",
                    video,
                    "-c:a",
                    audio,
                    "-metadata",
                    "title=Example",
                ])
                .arg(&source)
                .output()?;
            ensure!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let original = std::fs::read(&source)?;
            export(&source, &target, |s| {
                assert_eq!(
                    s,
                    if video == "libx264" && audio == "aac" {
                        "Remuxing"
                    } else {
                        "Converting"
                    }
                )
            })?;
            assert_eq!(media::read(&target)?[0], "Example");
            assert!(export(&source, &target, |_| {}).is_err());
            assert_eq!(original, std::fs::read(source)?);
        }
        Ok(())
    }
}
