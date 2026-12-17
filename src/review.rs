use super::{egui, media, name, Change, Desk, Event, PathBuf, Sender};
use std::collections::HashMap;
pub struct Row {
    path: PathBuf,
    title: String,
    artists: Vec<(String, String)>,
    choice: Option<usize>,
}
pub fn find(paths: Vec<PathBuf>, tx: Sender<Event>) {
    let rows = candidates(paths, &tx);
    let _ = tx.send(Event::Review(rows));
}
fn candidates(paths: Vec<PathBuf>, tx: &Sender<Event>) -> Vec<Row> {
    let mut cache = HashMap::new();
    let mut rows = Vec::new();
    let mut filled = 0;
    for path in paths {
        let result = media::read(&path).and_then(|fields| {
            if !fields[1].trim().is_empty() {
                filled += 1;
                return Ok(());
            }
            let title = media::search_title(&path, &fields);
            let key = title.to_lowercase();
            if !cache.contains_key(&key) {
                cache.insert(key.clone(), media::artists_by_title(&title)?);
            }
            let artists = cache[&key].clone();
            if artists.is_empty() {
                let _ = tx.send(Event::Log(format!(
                    "{} · no exact title match for {title}",
                    name(&path)
                )));
            } else {
                let choice = (artists.len() == 1).then_some(0);
                rows.push(Row {
                    path: path.clone(),
                    title,
                    artists,
                    choice,
                });
            }
            Ok(())
        });
        if let Err(e) = result {
            let _ = tx.send(Event::Log(format!("{} · {e:#}", name(&path))));
        }
    }
    let _ = tx.send(Event::Log(format!(
        "{} tracks with artist matches. {filled} already had an artist.",
        rows.len()
    )));
    rows
}
pub fn rename_one(path: PathBuf, tx: &Sender<Event>) {
    let message = match crate::rename::from_tags(&path) {
        Ok(new) if path.as_os_str() == new.as_os_str() => {
            format!("Filename already correct: {}", path.display())
        }
        Ok(new) => {
            let message = format!("Renamed {} → {}", path.display(), new.display());
            let _ = tx.send(Event::Renamed(path, new));
            message
        }
        Err(e) => format!("Rename skipped: {} · {e:#}", path.display()),
    };
    let _ = tx.send(Event::Log(message));
}
pub struct Online {
    pub rename: bool,
    pub paths: Vec<PathBuf>,
    pub lookup: bool,
    pub artwork: bool,
}
fn phase(paths: Vec<PathBuf>, change: Change, label: &str, tx: &Sender<Event>) -> Vec<PathBuf> {
    let _ = tx.send(Event::Log(format!("{label} · {} tracks", paths.len())));
    paths
        .into_iter()
        .filter(|p| match media::apply(p, &change) {
            Ok(note) => {
                let _ = tx.send(Event::Saved(p.clone()));
                let _ = tx.send(Event::Log(format!(
                    "{label} · {} · saved {note}",
                    p.display()
                )));
                true
            }
            Err(e) => {
                let _ = tx.send(Event::Log(format!(
                    "{label} · {} · skipped: {e:#}",
                    p.display()
                )));
                false
            }
        })
        .collect()
}
impl Online {
    fn finish(self, tx: &Sender<Event>) {
        let mut paths = self.paths;
        if self.lookup {
            paths = phase(
                paths,
                Change::Fix(media::Rules {
                    lookup: true,
                    ..Default::default()
                }),
                "Catalogue tags",
                tx,
            );
        }
        if self.artwork {
            phase(paths.clone(), Change::Artwork, "Artwork", tx);
        }
        if self.rename {
            for path in paths {
                rename_one(path, tx);
            }
        }
    }
}
pub fn batch(paths: Vec<PathBuf>, mut rules: media::Rules, tx: Sender<Event>) {
    let (lookup, artwork, rename) = (rules.lookup, rules.artwork, rules.rename);
    rules.lookup = false;
    rules.artwork = false;
    let paths = if rules.infer || rules.comments || rules.spaces {
        phase(paths, Change::Fix(rules), "Repair tags", &tx)
    } else {
        paths
    };
    if !lookup && !artwork {
        if rename {
            for path in paths {
                rename_one(path, &tx);
            }
        }
        return;
    }
    let rows = candidates(paths.clone(), &tx);
    let online = Online {
        rename,
        paths,
        lookup,
        artwork,
    };
    if rows.is_empty() {
        online.finish(&tx);
    } else {
        let _ = tx.send(Event::BatchReview(rows, online));
    }
}
impl Desk {
    pub fn artist_review(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("Review missing artists");
        ui.label(
            "Choose an artist for each matching title. A single catalogue match is preselected.",
        );
        let count = self.review.iter().filter(|r| r.choice.is_some()).count();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    count > 0 || self.online.is_some(),
                    egui::Button::new(if self.online.is_some() {
                        format!("Save {count} artist tags and continue")
                    } else {
                        format!("Save {count} artist tags")
                    }),
                )
                .clicked()
            {
                let rows = std::mem::take(&mut self.review);
                let online = self.online.take();
                let rename_only = online.is_none() && self.rules.rename;
                self.stop();
                self.job(ctx, move |tx| {
                    for row in rows {
                        let Some(i) = row.choice else { continue };
                        let artist = row.artists[i].0.clone();
                        let result = media::apply(
                            &row.path,
                            &Change::MissingArtist {
                                title: row.title,
                                artist: artist.clone(),
                            },
                        );
                        let msg = match result {
                            Ok(_) => {
                                let _ = tx.send(Event::Saved(row.path.clone()));
                                if rename_only {
                                    rename_one(row.path.clone(), &tx);
                                }
                                format!("Saved {} · {artist}", name(&row.path))
                            }
                            Err(e) => format!("{} · {e:#}", name(&row.path)),
                        };
                        let _ = tx.send(Event::Log(msg));
                    }
                    if let Some(online) = online {
                        online.finish(&tx);
                    }
                });
            }
            if ui.button("Cancel").clicked() {
                self.review.clear();
                self.online = None;
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for row in &mut self.review {
                ui.push_id(&row.path, |ui| {
                    ui.strong(&row.title);
                    ui.weak(row.path.display().to_string());
                    egui::ComboBox::from_id_salt("artist")
                        .selected_text(
                            row.choice
                                .map(|i| row.artists[i].0.as_str())
                                .unwrap_or("Skip / choose artist"),
                        )
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut row.choice, None, "Skip this track");
                            for (i, (artist, album)) in row.artists.iter().enumerate() {
                                ui.selectable_value(
                                    &mut row.choice,
                                    Some(i),
                                    format!("{artist} · {album}"),
                                );
                            }
                        });
                    ui.separator();
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{ensure, Context, Result};
    use lofty::file::TaggedFileExt;

    #[test]
    #[ignore = "uses the live catalogue, cover service and FFmpeg"]
    fn repair_before_artwork() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let p = dir.path().join("One More Time.mp3");
        ensure!(
            media::command("ffmpeg")
                .args([
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=duration=0.2"
                ])
                .arg(&p)
                .status()?
                .success(),
            "fixture"
        );
        let (tx, rx) = std::sync::mpsc::channel();
        batch(
            vec![p.clone()],
            media::Rules {
                infer: true,
                lookup: true,
                artwork: true,
                rename: true,
                ..Default::default()
            },
            tx.clone(),
        );
        let (rows, online) = rx
            .try_iter()
            .find_map(|e| {
                if let Event::BatchReview(r, o) = e {
                    Some((r, o))
                } else {
                    None
                }
            })
            .context("missing artist review")?;
        assert_eq!(media::read(&p)?[0], "One More Time");
        assert!(lofty::read_from_path(&p)?
            .primary_tag()
            .unwrap()
            .pictures()
            .is_empty());
        let artist = &rows[0]
            .artists
            .iter()
            .find(|(n, _)| n == "Daft Punk")
            .context("artist")?
            .0;
        media::apply(
            &p,
            &Change::MissingArtist {
                title: rows[0].title.clone(),
                artist: artist.clone(),
            },
        )?;
        online.finish(&tx);
        assert!(!p.exists());
        let p = dir.path().join("Daft Punk - One More Time.mp3");
        assert_eq!(media::read(&p)?[2], "Discovery");
        assert!(!lofty::read_from_path(&p)?
            .primary_tag()
            .unwrap()
            .pictures()
            .is_empty());
        Ok(())
    }
}
