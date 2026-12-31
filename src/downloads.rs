use super::{egui, media, Desk, Event, Fields, PathBuf, Receiver, Sender};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::collections::VecDeque;

pub struct Request {
    pub vegas: bool,
    pub url: String,
    pub fmt: &'static str,
    pub dir: PathBuf,
}
pub struct Pending {
    pub title: String,
    pub album: String,
    pub fmt: &'static str,
    pub status: String,
}
struct Item {
    url: String,
    index: Option<usize>,
    title: String,
}
enum Update {
    Listed(Vec<Pending>),
    Progress(u8),
    Stage(&'static str, u8),
    Saved(PathBuf, Fields),
    Failed(String),
}
#[derive(Default)]
pub struct Downloads {
    pub requests: VecDeque<Request>,
    pub rows: VecDeque<Pending>,
    pub failed: Vec<Pending>,
    rx: Option<Receiver<Update>>,
    total: usize,
}
impl Downloads {
    pub fn running(&self) -> bool {
        self.rx.is_some() || !self.requests.is_empty()
    }
    pub fn progress(&self) -> (String, f32) {
        if self.total == 0 {
            return ("Reading playlist".into(), 0.04);
        }
        let done = self.total - self.rows.len();
        let action = self
            .rows
            .front()
            .and_then(|r| r.status.split_once(' '))
            .map(|(label, _)| label)
            .unwrap_or("Downloading");
        let fraction = self
            .rows
            .front()
            .and_then(|r| r.status.split_whitespace().last()?.strip_suffix('%'))
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or_default()
            / 100.;
        (
            format!("{action}   {} / {}", (done + 1).min(self.total), self.total),
            (done as f32 + fraction) / self.total as f32,
        )
    }
}

fn plan(req: &Request, data: &Value) -> Result<(PathBuf, String, Vec<Item>)> {
    let title = data["title"].as_str().unwrap_or("Playlist");
    let Some(entries) = data["entries"].as_array() else {
        return Ok((
            req.dir.clone(),
            String::new(),
            vec![Item {
                url: req.url.clone(),
                index: None,
                title: title.into(),
            }],
        ));
    };
    ensure!(!entries.is_empty(), "Playlist is empty or unavailable");
    let mut fields = Fields::default();
    fields[0] = title.chars().take(96).collect();
    let name =
        crate::rename::filename(&fields, "tmp", true).unwrap_or_else(|_| "Playlist.tmp".into());
    let dir = req.dir.join(name.strip_suffix(".tmp").unwrap());
    ensure!(
        dir.parent() == Some(req.dir.as_path()),
        "Invalid playlist folder"
    );
    std::fs::create_dir_all(&dir)?;
    ensure!(
        dir.canonicalize()?.parent() == Some(req.dir.canonicalize()?.as_path()),
        "Playlist folder points outside the destination"
    );
    let items = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let n = entry["playlist_index"]
                .as_u64()
                .filter(|n| *n > 0)
                .unwrap_or(i as u64 + 1) as usize;
            let direct = entry["url"].as_str().filter(|u| {
                entry["_type"] == "url"
                    && *u != req.url
                    && (u.starts_with("https://") || u.starts_with("http://"))
            });
            Item {
                url: direct.unwrap_or(&req.url).to_owned(),
                index: direct.is_none().then_some(n),
                title: entry["title"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("Track {n}")),
            }
        })
        .collect();
    Ok((dir, title.to_owned(), items))
}
fn run(req: Request, tx: &Sender<Update>) -> Result<()> {
    ensure!(
        matches!(url::Url::parse(&req.url)?.scheme(), "http" | "https"),
        "Enter an HTTP or HTTPS URL"
    );
    let info = media::command("yt-dlp")
        .args([
            "--ignore-config",
            "--yes-playlist",
            "--flat-playlist",
            "--dump-single-json",
            "--encoding",
            "utf-8",
            "--",
            &req.url,
        ])
        .output()
        .context("Cannot run yt-dlp")?;
    ensure!(
        info.status.success(),
        "{}",
        String::from_utf8_lossy(&info.stderr).trim()
    );
    let (dir, album, items) = plan(&req, &serde_json::from_slice(&info.stdout)?)?;
    let rows = items
        .iter()
        .map(|item| Pending {
            title: item.title.clone(),
            album: album.clone(),
            fmt: req.fmt,
            status: "Queued".into(),
        })
        .collect();
    if tx.send(Update::Listed(rows)).is_err() {
        return Ok(());
    }
    for item in items {
        if tx.send(Update::Progress(0)).is_err() {
            break;
        }
        let result = media::download_item(
            &item.url,
            req.fmt,
            &dir,
            item.index,
            req.vegas,
            |p| {
                let _ = tx.send(Update::Progress(p));
            },
            |label, p| {
                let _ = tx.send(Update::Stage(label, p));
            },
        )
        .and_then(|path| Ok(Update::Saved(path.clone(), media::read(&path)?)));
        if tx
            .send(result.unwrap_or_else(|e| Update::Failed(format!("{} · {e:#}", item.title))))
            .is_err()
        {
            break;
        }
    }
    Ok(())
}
impl Desk {
    pub fn poll_downloads(&mut self, ctx: &egui::Context) -> Vec<Event> {
        let mut imported = Vec::new();
        let d = &mut self.downloads;
        if d.rx.is_none() && !self.setup_open {
            if let Some(req) = d.requests.pop_front() {
                let (tx, rx) = std::sync::mpsc::channel();
                d.rx = Some(rx);
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    if let Err(e) = run(req, &tx) {
                        let _ = tx.send(Update::Failed(format!("{e:#}")));
                    }
                    drop(tx);
                    ctx.request_repaint();
                });
            }
        }
        while let Some(rx) = &d.rx {
            match rx.try_recv() {
                Ok(Update::Listed(rows)) => {
                    d.total = rows.len();
                    d.rows = rows.into();
                }
                Ok(Update::Stage(label, p)) => {
                    if let Some(row) = d.rows.front_mut() {
                        row.status = format!("{label} {p}%");
                    }
                }
                Ok(Update::Progress(p)) => {
                    if let Some(r) = d.rows.front_mut() {
                        r.status = format!("{p}%");
                    }
                }
                Ok(Update::Saved(path, fields)) => {
                    d.rows.pop_front();
                    imported.push(Event::Imported(path.clone(), fields));
                    imported.push(Event::Flag(path, "100%"));
                }
                Ok(Update::Failed(msg)) => {
                    if let Some(mut row) = d.rows.pop_front() {
                        row.status = "Error".into();
                        d.failed.push(row);
                    } else {
                        self.history_open = true;
                    }
                    imported.push(Event::Log(format!("Download failed · {msg}")));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if !d.rows.is_empty() {
                        imported.push(Event::Log("Download worker stopped early".into()));
                        d.rows.clear();
                    }
                    d.rx = None;
                    d.total = 0;
                }
            }
        }
        if d.running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        imported
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playlist_folder_and_entry_selection() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let req = Request {
            dir: dir.path().to_owned(),
            url: "https://example.org/list".into(),
            fmt: "mp3",
            vegas: false,
        };
        let (folder, _, items) = plan(
            &req,
            &serde_json::json!({"title":"Winter: 2026","entries":[{"title":"A","url":"https://example.org/a","_type":"url"},{"title":"B","playlist_index":3}]}),
        )?;
        assert_eq!(folder, dir.path().join("Winter_ 2026"));
        assert_eq!(items[0].index, None);
        assert_eq!(items[1].index, Some(3));
        assert_eq!(items[1].url, req.url);
        Ok(())
    }
    #[test]
    #[ignore = "requires QUICKTAGGER_PLAYLIST_URL with VP9/AAC followed by H.264/AAC"]
    fn vegas_playlist() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (tx, rx) = std::sync::mpsc::channel();
        run(
            Request {
                dir: dir.path().into(),
                fmt: "mp4",
                vegas: true,
                url: std::env::var("QUICKTAGGER_PLAYLIST_URL")?,
            },
            &tx,
        )?;
        drop(tx);
        let mut stages = Vec::new();
        let mut count = 0;
        for e in rx {
            match e {
                Update::Stage(stage, _) => {
                    if stages.last() != Some(&stage) {
                        stages.push(stage)
                    }
                }
                Update::Saved(path, fields) => {
                    assert!(!fields[0].is_empty());
                    let decoded = media::command("ffmpeg")
                        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
                        .arg(&path)
                        .args(["-map", "0:v:0", "-map", "0:a:0", "-f", "null", "-"])
                        .status()?;
                    ensure!(decoded.success(), "Could not decode converted file");
                    count += 1;
                }
                Update::Failed(e) => panic!("{e}"),
                _ => {}
            }
        }
        assert_eq!(count, 2);
        assert_eq!(stages, ["Converting", "Remuxing"]);
        Ok(())
    }
    #[test]
    #[ignore = "requires QUICKTAGGER_PLAYLIST_URL pointing to the Sample Playlist test page"]
    fn download_two_entries() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (tx, rx) = std::sync::mpsc::channel();
        run(
            Request {
                dir: dir.path().into(),
                fmt: "mp3",
                vegas: false,
                url: std::env::var("QUICKTAGGER_PLAYLIST_URL")?,
            },
            &tx,
        )?;
        drop(tx);
        let mut paths = Vec::new();
        let mut progress = 0;
        for event in rx {
            match event {
                Update::Listed(rows) => assert_eq!(rows.len(), 2),
                Update::Stage(_, _) => panic!("Unexpected video conversion"),
                Update::Progress(p) => {
                    if p > 0 && p < 100 {
                        progress += 1
                    }
                }
                Update::Failed(e) => panic!("{e}"),
                Update::Saved(p, fields) => {
                    assert_eq!(p.parent().unwrap(), dir.path().join("Sample Playlist"));
                    assert!(!fields[0].is_empty());
                    assert!(p.is_file());
                    paths.push(p);
                }
            }
        }
        assert_eq!(paths.len(), 2);
        assert_ne!(paths[0], paths[1]);
        assert!(progress >= 2);
        Ok(())
    }
}
