use super::{egui, media, name, Change, Desk, Event, PathBuf, Sender};
use std::collections::HashMap;
pub struct Row {
    path: PathBuf,
    title: String,
    artists: Vec<(String, String)>,
    choice: Option<usize>,
}
pub fn find(paths: Vec<PathBuf>, library: Vec<PathBuf>, tx: Sender<Event>) {
    let rows = candidates(paths, &library, true, &tx);
    let _ = tx.send(Event::Review(rows));
}
struct Reference {
    duration: std::time::Duration,
    artist: String,
    source: String,
}
fn references(library: &[PathBuf]) -> HashMap<String, Vec<Reference>> {
    let mut index: HashMap<String, Vec<Reference>> = HashMap::new();
    for path in library {
        let Ok((mut v, duration)) = media::inspect(path) else {
            continue;
        };
        crate::filename::infer(path, &mut v);
        let key = crate::filename::key(&v[0]);
        if !key.is_empty() && !v[1].trim().is_empty() && !duration.is_zero() {
            index.entry(key).or_default().push(Reference {
                duration,
                artist: v[1].clone(),
                source: name(path),
            });
        }
    }
    index
}
fn candidates(
    paths: Vec<PathBuf>,
    library: &[PathBuf],
    allow_online: bool,
    tx: &Sender<Event>,
) -> Vec<Row> {
    let index = references(library);
    let mut cache = HashMap::new();
    let mut rows = Vec::new();
    let mut filled = 0;
    for path in paths {
        let result = media::inspect(&path).and_then(|(fields, duration)| {
            let mut inferred = fields.clone();
            crate::filename::infer(&path, &mut inferred);
            if !inferred[1].is_empty()
                && !inferred[0].is_empty()
                && (inferred[0] != fields[0] || inferred[1] != fields[1])
            {
                rows.push(Row {
                    path: path.clone(),
                    title: inferred[0].clone(),
                    artists: vec![(inferred[1].clone(), "From file tags and name".into())],
                    choice: Some(0),
                });
                return Ok(());
            }
            if !fields[1].trim().is_empty() {
                filled += 1;
                return Ok(());
            }
            let title = inferred[0].trim().to_owned();
            let key = crate::filename::key(&title);
            let mut artists = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for other in index.get(&key).into_iter().flatten() {
                if other.duration.abs_diff(duration).as_millis() <= 500
                    && seen.insert(other.artist.to_lowercase())
                {
                    artists.push((other.artist.clone(), format!("Library · {}", other.source)));
                }
            }
            if artists.is_empty() && allow_online {
                if !cache.contains_key(&key) {
                    let _ = tx.send(Event::Log(format!("Looking up artist · {title}")));
                    cache.insert(key.clone(), media::artists_by_title(&title)?);
                }
                artists = cache[&key].clone();
            }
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
pub fn batch(
    paths: Vec<PathBuf>,
    library: Vec<PathBuf>,
    mut rules: media::Rules,
    tx: Sender<Event>,
) {
    let infer = rules.infer;
    let (lookup, artwork, rename) = (rules.lookup, rules.artwork, rules.rename);
    rules.lookup = false;
    rules.artwork = false;
    let paths = if rules.infer || rules.comments || rules.spaces || rules.clean_download {
        phase(paths, Change::Fix(rules), "Repair tags", &tx)
    } else {
        paths
    };
    if !lookup && !artwork && !infer {
        if rename {
            for path in paths {
                rename_one(path, &tx);
            }
        }
        return;
    }
    let rows = candidates(paths.clone(), &library, lookup || artwork, &tx);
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
        ui.heading("Review artists and titles");
        ui.label(
            "Check the proposed tags. Choose a performer where several artists share the title.",
        );
        let count = self.review.iter().filter(|r| r.choice.is_some()).count();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    count > 0 || self.online.is_some(),
                    egui::Button::new(if self.online.is_some() {
                        format!("Save {count} tracks and continue")
                    } else {
                        format!("Save {count} tracks")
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
                self.stop();
                self.review.clear();
                self.online = None;
            }
        });
        ui.separator();
        let mut toggle = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for row in &mut self.review {
                ui.push_id(&row.path, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let active = self.playing == row.path;
                        if ui.button(if active { "Stop" } else { "Play" }).clicked() {
                            toggle = Some(row.path.clone());
                        }
                        ui.strong(&row.title);
                    });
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
        if let Some(path) = toggle {
            if self.playing == path {
                self.stop();
            } else {
                self.play(path, true);
            }
        }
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

#[cfg(test)]
#[test]
#[ignore = "requires QUICKTAGGER_SAMPLE_DIR; audits imported files using temporary copies"]
fn audit_folder_copies() -> anyhow::Result<()> {
    let source = std::env::var_os("QUICKTAGGER_SAMPLE_DIR")
        .ok_or_else(|| anyhow::anyhow!("Set sample directory"))?;
    let dir = tempfile::tempdir()?;
    let mut paths = Vec::new();
    for e in std::fs::read_dir(source)? {
        let p = e?.path();
        if !p.is_file()
            || !media::FORMATS.contains(
                &p.extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
                    .as_str(),
            )
        {
            continue;
        }
        let copy = dir.path().join(p.file_name().unwrap());
        std::fs::copy(&p, &copy)?;
        paths.push(copy);
    }
    paths.sort();
    let count = paths.len();
    anyhow::ensure!(count > 0, "No supported files");
    let (tx, rx) = std::sync::mpsc::channel();
    let mut library = paths.clone();
    if let Some(reference) = std::env::var_os("QUICKTAGGER_REFERENCE_DIR") {
        library.extend(
            std::fs::read_dir(reference)?
                .flatten()
                .map(|f| f.path())
                .filter(|p| p.is_file()),
        );
    }
    let rows = candidates(paths.clone(), &library, true, &tx);
    let mut local = 0;
    let mut reviewed = 0;
    for r in rows {
        if r.artists[0].1 == "From file tags and name"
            || (r.artists.len() == 1 && r.artists[0].1.starts_with("Library ·"))
        {
            media::apply(
                &r.path,
                &Change::MissingArtist {
                    title: r.title.clone(),
                    artist: r.artists[0].0.clone(),
                },
            )?;
            let v = media::read(&r.path)?;
            assert_eq!(v[0], r.title);
            assert_eq!(v[1], r.artists[0].0);
            local += 1;
        } else {
            reviewed += 1;
            println!("Review: {} ({} candidates)", r.title, r.artists.len());
        }
    }
    for p in &paths {
        media::apply(
            p,
            &Change::Fix(media::Rules {
                infer: true,
                comments: true,
                clean_download: true,
                ..Default::default()
            }),
        )?;
        let v = media::read(p)?;
        assert!(!v[0].is_empty());
        if crate::filename::video_stem(&p.file_stem().unwrap().to_string_lossy()).is_some() {
            assert!(!v[1].is_empty());
            assert!(!v[0].contains("Official Video"));
            assert!(!v[0].starts_with(&format!("{} - ", v[1])));
            use lofty::file::TaggedFileExt;
            let file = lofty::read_from_path(p)?;
            let tag = lofty::id3::v2::Id3v2Tag::from(file.primary_tag().unwrap().clone());
            for key in ["description", "synopsis", "purl"] {
                assert!(tag.get_user_text(key).is_none(), "{key}: {}", p.display());
            }
        }
    }
    for e in rx.try_iter() {
        if let Event::Log(s) = e {
            println!("{s}");
        }
    }
    println!("Verified {count} titles, {local} local artist/title repairs, {reviewed} catalogue review rows.");
    Ok(())
}
