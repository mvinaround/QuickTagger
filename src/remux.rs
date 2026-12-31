use super::{egui, media, rename, style, vegas, Desk, Event, Path, PathBuf, Sender, FORMATS};
use anyhow::{ensure, Context, Result};

#[derive(Default)]
pub struct Remuxer {
    pub stream_copy: bool,
    folder: Option<PathBuf>,
}

fn is_mp4(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
}

fn destination(source: &Path, folder: Option<&Path>, compatible: bool) -> Result<PathBuf> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .context("Missing file extension")?;
    ensure!(
        FORMATS.iter().any(|f| ext.eq_ignore_ascii_case(f)),
        "Unsupported format"
    );
    let mut filename = source.file_stem().context("Missing filename")?.to_owned();
    filename.push(if compatible && is_mp4(source) {
        " (VEGAS)."
    } else {
        " (remuxed)."
    });
    filename.push(ext);
    Ok(folder
        .unwrap_or(source.parent().context("Missing source folder")?)
        .join(filename))
}

fn streams(path: &Path) -> Result<Vec<String>> {
    let out = media::command("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()?;
    ensure!(
        out.status.success(),
        "FFprobe failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut list: Vec<_> = std::str::from_utf8(&out.stdout)?
        .lines()
        .map(str::to_owned)
        .collect();
    ensure!(!list.is_empty(), "No streams found");
    list.sort();
    Ok(list)
}
fn copy_streams(source: &Path, target: &Path, progress: impl FnMut(u8)) -> Result<()> {
    ensure!(!target.try_exists()?, "Destination already exists");
    let stage = tempfile::tempdir_in(target.parent().context("Missing destination directory")?)?;
    let output = stage
        .path()
        .join(target.file_name().context("Missing filename")?);
    let expected = streams(source)?;
    let mut cmd = media::command("ffmpeg");
    cmd.args([
        "-nostdin", "-v", "error", "-xerror", "-fflags", "+genpts", "-i",
    ])
    .arg(source)
    .args([
        "-map",
        "0",
        "-c",
        "copy",
        "-map_metadata",
        "0",
        "-map_chapters",
        "0",
    ]);
    if is_mp4(source) {
        cmd.args(["-movflags", "+faststart"]);
    }
    let original = media::inspect(source).ok().map(|(_, d)| d);
    crate::encoding::run(
        &mut cmd,
        &output,
        original.unwrap_or_default().as_secs_f64(),
        progress,
    )?;
    ensure!(
        streams(&output)? == expected,
        "Output stream list differs from source"
    );
    let (_, duration) = media::inspect(&output)?;
    if let Some(original) = original {
        ensure!(
            original.is_zero() || duration.abs_diff(original).as_secs_f64() < 0.5,
            "Unexpected output duration"
        );
    }
    rename::move_exclusive(&output, target)?;
    Ok(())
}

fn process(paths: Vec<PathBuf>, folder: Option<PathBuf>, compatible: bool, tx: &Sender<Event>) {
    let total = paths.len();
    let mut saved = 0;
    for (i, path) in paths.into_iter().enumerate() {
        let progress = |label, p| {
            let _ = tx.send(Event::Encoding(label, i, total, path.clone(), p));
        };
        progress("Remuxing", 0);
        let result = destination(&path, folder.as_deref(), compatible).and_then(|target| {
            if compatible && is_mp4(&path) {
                vegas::export(&path, &target, progress)?;
            } else {
                copy_streams(&path, &target, |p| progress("Remuxing", p))?;
            }
            let fields = media::read(&target)?;
            Ok((target, fields))
        });
        match result {
            Ok((target, fields)) => {
                saved += 1;
                let _ = tx.send(Event::Log(format!(
                    "Remuxed {} to {}",
                    path.display(),
                    target.display()
                )));
                let _ = tx.send(Event::Remuxed(target, fields));
                let _ = tx.send(Event::Flag(path, "Done"));
            }
            Err(e) => {
                let _ = tx.send(Event::Log(format!(
                    "Remux failed for {} · {e:#}",
                    path.display()
                )));
                let _ = tx.send(Event::Flag(path, "Error"));
            }
        }
    }
    let _ = tx.send(Event::RemuxSummary(saved, total));
}

impl Desk {
    fn run_remux(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let compatible = !self.remuxer.stream_copy;
        let folder = self.remuxer.folder.clone();
        self.queue(&paths);
        self.remux_summary.clear();
        self.job(ctx, "Remuxing", move |tx| {
            process(paths, folder, compatible, &tx)
        });
    }
    pub fn remux_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("Remux existing files");
        ui.weak("Rebuild downloaded files without replacing the originals.");
        ui.add_space(6.);
        ui.radio_value(&mut self.remuxer.stream_copy, false, "VEGAS compatibility");
        ui.radio_value(&mut self.remuxer.stream_copy, true, "Stream copy");
        ui.weak(if self.remuxer.stream_copy{
            "Copy all streams without re-encoding. This keeps the original codecs."
        }else{
            "MP4 uses the first video and audio tracks. Convert to H.264 and AAC only if needed. Audio files use stream copy."
        });
        ui.separator();
        ui.strong("Output folder");
        if let Some(folder) = &self.remuxer.folder {
            ui.label(folder.display().to_string());
        } else {
            ui.label("Beside each original");
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Choose folder…").clicked() {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    self.remuxer.folder = Some(folder);
                }
            }
            if self.remuxer.folder.is_some() && ui.button("Reset").clicked() {
                self.remuxer.folder = None;
            }
        });
        ui.weak("Copies get a (VEGAS) or (remuxed) suffix. Existing files are skipped.");
        ui.separator();
        if let Some(i) = self.focus {
            let t = &self.files[i];
            ui.add(egui::Label::new(super::name(&t.path)).truncate())
                .on_hover_text(t.path.display().to_string());
            if ui.add(style::primary("Remux this track")).clicked() {
                self.run_remux(ctx, vec![t.path.clone()]);
                return;
            }
        }
        let targets = self.selected();
        if ui
            .add_enabled(
                !targets.is_empty(),
                egui::Button::new(format!("Remux checked ({})", targets.len())),
            )
            .on_hover_text("Use checked tracks in the current search results")
            .clicked()
        {
            self.run_remux(ctx, targets);
            return;
        }
        if ui.button("Choose files to remux…").clicked() {
            if let Some(files) = rfd::FileDialog::new()
                .add_filter("Media", &FORMATS)
                .pick_files()
            {
                self.run_remux(ctx, files);
            }
        }
        if !self.remux_summary.is_empty() {
            ui.label(&self.remux_summary);
            if ui.button("View activity").clicked() {
                self.history_open = true;
            }
        }
    }
}

#[test]
fn batch_preserves_originals_and_continues_after_collision() {
    let dir = tempfile::tempdir().unwrap();
    let mut files = Vec::new();
    for ext in ["mp3", "wav", "flac", "mp4"] {
        let path = dir.path().join(format!("source.{ext}"));
        let mut cmd = media::command("ffmpeg");
        cmd.args(["-v", "error", "-f", "lavfi", "-i", "anullsrc=d=2"]);
        if ext == "mp4" {
            cmd.args([
                "-f",
                "lavfi",
                "-i",
                "color=size=64x64:d=2",
                "-c:v",
                "mpeg4",
                "-c:a",
                "aac",
            ]);
        }
        assert!(cmd.arg(&path).status().unwrap().success());
        files.push(path);
    }
    let originals: Vec<_> = files.iter().map(|p| std::fs::read(p).unwrap()).collect();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut batch = files.clone();
    batch.insert(1, files[0].clone());
    process(batch, None, false, &tx);
    let events: Vec<_> = rx.try_iter().collect();
    assert!(matches!(events.last(), Some(Event::RemuxSummary(4, 5))));
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::Encoding("Remuxing", 4, 5, _, 99))));
    for (path, bytes) in files.iter().zip(originals) {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        assert_eq!(
            streams(path).unwrap(),
            streams(&destination(path, None, false).unwrap()).unwrap()
        );
    }
}
