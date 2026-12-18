use super::{egui, review, Desk, Event, Path, PathBuf, Receiver};
use sha2::{Digest, Sha256};
use std::collections::{HashSet, VecDeque};

// A check belongs to one on-disk revision, never to the audio tags.
fn key(path: &Path) -> anyhow::Result<PathBuf> {
    let meta = path.metadata()?;
    let mut hash = Sha256::new();
    hash.update(path.as_os_str().as_encoded_bytes());
    hash.update(meta.len().to_le_bytes());
    hash.update(
        meta.modified()?
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
            .to_le_bytes(),
    );
    Ok(super::setup::app_dir()?
        .join("checks-v1")
        .join(format!("{:x}", hash.finalize())))
}
pub fn previous(path: &Path) -> Option<&'static str> {
    match std::fs::read_to_string(key(path).ok()?).ok()?.as_str() {
        "Checked" => Some("Checked"),
        "No match" => Some("No match"),
        _ => None,
    }
}
pub fn remember(path: &Path, status: &str) {
    let result = (|| -> anyhow::Result<()> {
        let file = key(path)?;
        std::fs::create_dir_all(file.parent().unwrap())?;
        std::fs::write(file, status)?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = super::diagnostics::write(&format!("Check history: {e}"));
    }
}

#[derive(Default)]
pub struct Checks {
    waiting: VecDeque<(PathBuf, bool)>,
    active: HashSet<PathBuf>,
    queued: HashSet<PathBuf>,
    rx: Option<Receiver<Event>>,
    pub results: Vec<review::Row>,
    pub total: usize,
}
impl Checks {
    pub fn left(&self) -> usize {
        self.waiting.len() + self.active.len()
    }
    pub fn contains(&self, p: &Path) -> bool {
        self.active.contains(p)
            || self.queued.contains(p)
            || self.results.iter().any(|r| r.path == p)
    }
}
impl Desk {
    pub fn enqueue(&mut self, paths: Vec<PathBuf>, force: bool) {
        if self.checks.left() == 0 {
            self.checks.total = 0;
        }
        let mut added = HashSet::new();
        for path in paths {
            if self.busy.contains(&path) || self.checks.contains(&path) {
                continue;
            }
            self.checks.queued.insert(path.clone());
            added.insert(path.clone());
            self.checks.waiting.push_back((path, force));
            self.checks.total += 1;
        }
        for t in &mut self.files {
            if added.contains(&t.path) {
                t.status = "Queued";
            }
        }
    }
    pub fn poll_checks(&mut self, ctx: &egui::Context) {
        let events: Vec<_> = self.checks.rx.iter().flat_map(|r| r.try_iter()).collect();
        for e in events {
            match e {
                Event::Progress(label, _, _, Some(p)) => self.flag(&p, label),
                Event::Flag(p, status) => {
                    if status != "Review" {
                        self.checks.active.remove(&p);
                    }
                    self.flag(&p, status);
                }
                Event::Review(rows) => {
                    for row in rows {
                        self.checks.active.remove(&row.path);
                        self.flag(&row.path, "Review");
                        self.checks.results.push(row);
                    }
                }
                Event::Log(s) | Event::RecheckNotice(s) => self.record(s),
                Event::Done => {
                    self.checks.rx = None;
                    for p in std::mem::take(&mut self.checks.active) {
                        self.flag(&p, "Error");
                    }
                }
                _ => unreachable!("unexpected check event"),
            }
        }
        if self.checks.rx.is_none() && self.worker.is_none() && !self.setup_open {
            if let Some((first, force)) = self.checks.waiting.pop_front() {
                let mut paths = vec![first];
                if !force {
                    while self.checks.waiting.front().is_some_and(|(_, f)| !*f) {
                        paths.push(self.checks.waiting.pop_front().unwrap().0);
                    }
                }
                for path in &paths {
                    self.checks.queued.remove(path);
                }
                self.checks.active.extend(paths.iter().cloned());
                let library = if force { vec![] } else { self.library_paths() };
                let (tx, rx) = std::sync::mpsc::channel();
                self.checks.rx = Some(rx);
                let repaint = ctx.clone();
                std::thread::spawn(move || {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        if force {
                            review::recheck(paths.remove(0), tx.clone());
                        } else {
                            review::queued_find(paths, library, &tx);
                        }
                    }));
                    if result.is_err() {
                        let _ = tx.send(Event::Log("Check failed unexpectedly".into()));
                    }
                    let _ = tx.send(Event::Done);
                    repaint.request_repaint();
                });
            }
        }
        if self.checks.rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{media, Track};
    use std::time::{Duration, Instant};

    #[test]
    fn queue_accepts_more_work_and_keeps_review_in_background() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = Desk::default();
        let ctx = egui::Context::default();
        let a = dir.path().join("Singer - First.wav");
        let b = dir.path().join("Second.wav");
        for p in [&a, &b] {
            let mut cmd = media::command("ffmpeg");
            cmd.args(["-v", "error", "-f", "lavfi", "-i", "anullsrc=d=1"]);
            if p == &b {
                cmd.args(["-metadata", "title=Second", "-metadata", "artist=Singer"]);
            }
            assert!(cmd.arg(p).status()?.success());
            app.files.push(Track {
                path: p.clone(),
                checked: false,
                status: "Ready",
                fields: media::read(p)?,
            });
        }
        app.enqueue(vec![a.clone(), a.clone()], false);
        app.poll_checks(&ctx);
        assert!(app.worker.is_none() && app.checks.rx.is_some());
        app.focus(1);
        app.enqueue(vec![a.clone(), b.clone()], false);
        assert_eq!(app.checks.left(), 2);
        let start = Instant::now();
        while app.checks.left() > 0 || app.checks.rx.is_some() {
            app.poll_checks(&ctx);
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.focus, Some(1));
        assert_eq!(app.player.path, b);
        assert!(app.review.is_empty());
        assert_eq!(app.checks.results.len(), 1);
        assert_eq!(app.files[0].status, "Review");
        assert_eq!(app.files[1].status, "Checked");
        assert_eq!(previous(&a), None);
        assert_eq!(previous(&b), Some("Checked"));
        let (tx, rx) = std::sync::mpsc::channel();
        review::queued_find(vec![b.clone()], vec![], &tx);
        assert!(matches!(rx.try_recv(), Ok(Event::Flag(_, "Checked"))));
        assert!(rx.try_recv().is_err());
        let old = key(&b)?;
        std::fs::write(&b, b"new contents")?;
        assert_eq!(previous(&b), None);
        std::fs::remove_file(old)?;
        Ok(())
    }
}
