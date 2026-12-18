use super::{egui, media, name, Change, Desk, Event, PathBuf, Sender};
use std::collections::HashMap;
pub struct Row {
    pub(crate) path: PathBuf,
    title: String,
    album: String,
    artists: Vec<(String, String)>,
    pub(crate) choice: Option<usize>,
    original: Option<media::Fields>,
}

fn artist_matches(query: &str, artist: &str, album: &str) -> bool {
    let text = format!("{artist} {album}").to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| text.contains(word))
}
impl Row {
    fn matches_track(&self, search: &crate::search::Search) -> bool {
        search.matches(&self.title) || search.matches(&self.album)
    }
    pub(crate) fn matches(&self, search: &crate::search::Search) -> bool {
        self.matches_track(search)
            || self
                .artists
                .iter()
                .any(|(artist, album)| search.matches(artist) || search.matches(album))
    }
}
#[cfg(test)]
pub fn find(paths: Vec<PathBuf>, library: Vec<PathBuf>, tx: Sender<Event>) {
    let rows = candidates(paths, &library, true, &tx);
    let _ = tx.send(Event::Review(rows));
}
pub fn recheck(path: PathBuf, tx: Sender<Event>) {
    let _ = tx.send(Event::Progress("Rechecking", 0, 1, Some(path.clone())));
    let _ = tx.send(Event::Log(format!("Force recheck · {}", path.display())));
    let result = (|| -> anyhow::Result<Row> {
        let original = media::read(&path)?;
        let mut fields = original.clone();
        crate::filename::infer(&path, &mut fields);
        let title = fields[0].trim().to_owned();
        let mut artists = media::artists_by_title(&title)?;
        if !fields[1].is_empty()
            && fields[1] != original[1]
            && !artists.iter().any(|(a, _)| a == &fields[1])
        {
            artists.insert(0, (fields[1].clone(), "From file tags and name".into()));
        }
        Ok(Row {
            path: path.clone(),
            title,
            album: original[2].clone(),
            artists,
            choice: None,
            original: Some(original),
        })
    })();
    match result {
        Ok(row) if !row.artists.is_empty() => {
            let _ = tx.send(Event::Review(vec![row]));
        }
        other => {
            let (status, message) = match other {
                Ok(row) => (
                    "No match",
                    format!("No exact artist matches for {}", row.title),
                ),
                Err(e) => ("Error", format!("Recheck failed: {e:#}")),
            };
            if status == "No match" {
                crate::checks::remember(&path, status);
            }
            let _ = tx.send(Event::Flag(path.clone(), status));
            let _ = tx.send(Event::RecheckNotice(format!(
                "{} · {message}",
                path.display()
            )));
        }
    }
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
pub fn queued_find(paths: Vec<PathBuf>, library: Vec<PathBuf>, tx: &Sender<Event>) {
    let mut fresh = Vec::new();
    for p in paths {
        if let Some(status) = crate::checks::previous(&p) {
            let _ = tx.send(Event::Flag(p, status));
        } else {
            fresh.push(p);
        }
    }
    if !fresh.is_empty() {
        scan(fresh, &library, true, tx, true);
    }
}
fn candidates(
    paths: Vec<PathBuf>,
    library: &[PathBuf],
    allow_online: bool,
    tx: &Sender<Event>,
) -> Vec<Row> {
    scan(paths, library, allow_online, tx, false)
}
fn scan(
    paths: Vec<PathBuf>,
    library: &[PathBuf],
    allow_online: bool,
    tx: &Sender<Event>,
    stream: bool,
) -> Vec<Row> {
    let index = references(library);
    let mut cache = HashMap::new();
    let mut rows = Vec::new();
    let mut matches = 0;
    let mut filled = 0;
    let total = paths.len();
    for (i, path) in paths.into_iter().enumerate() {
        let _ = tx.send(Event::Progress("Matching", i, total, Some(path.clone())));
        let before = rows.len();
        let prior = filled;
        let result = media::inspect(&path).and_then(|(fields, duration)| {
            let mut inferred = fields.clone();
            crate::filename::infer(&path, &mut inferred);
            if !inferred[1].is_empty()
                && !inferred[0].is_empty()
                && (inferred[0] != fields[0] || inferred[1] != fields[1])
            {
                rows.push(Row {
                    original: None,
                    path: path.clone(),
                    title: inferred[0].clone(),
                    album: fields[2].clone(),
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
                    original: None,
                    path: path.clone(),
                    title,
                    album: fields[2].clone(),
                    artists,
                    choice,
                });
            }
            Ok(())
        });
        let status = if result.is_err() {
            "Error"
        } else if rows.len() > before {
            "Review"
        } else if prior == filled {
            "Skipped"
        } else {
            "Done"
        };
        if status == "Review" {
            matches += 1;
        }
        if stream && status == "Review" {
            let _ = tx.send(Event::Review(vec![rows.pop().unwrap()]));
        } else {
            let status = if stream {
                match status {
                    "Skipped" => "No match",
                    "Done" => "Checked",
                    other => other,
                }
            } else {
                status
            };
            if !stream && status == "Done" {
                let _ = tx.send(Event::Confirmed(path.clone()));
            }
            if stream && matches!(status, "Checked" | "No match") {
                crate::checks::remember(&path, status);
            }
            let _ = tx.send(Event::Flag(path.clone(), status));
        }
        if let Err(e) = result {
            let _ = tx.send(Event::Log(format!("{} · {e:#}", name(&path))));
        }
    }
    let _ = tx.send(Event::Log(format!(
        "{} tracks with artist matches. {filled} already had an artist.",
        matches
    )));
    rows
}
pub fn rename_one(path: PathBuf, tx: &Sender<Event>) {
    let _ = tx.send(Event::Flag(path.clone(), "Done"));
    let message = match crate::rename::from_tags(&path) {
        Ok(new) if path.as_os_str() == new.as_os_str() => {
            format!("Filename already correct: {}", path.display())
        }
        Ok(new) => {
            let message = format!("Renamed {} → {}", path.display(), new.display());
            let _ = tx.send(Event::Renamed(path, new));
            message
        }
        Err(e) => {
            let _ = tx.send(Event::Flag(path.clone(), "Skipped"));
            format!("Rename skipped: {} · {e:#}", path.display())
        }
    };
    let _ = tx.send(Event::Log(message));
}
pub struct Online {
    pub rename: bool,
    pub paths: Vec<PathBuf>,
    pub lookup: bool,
    pub artwork: bool,
}
fn phase(
    paths: Vec<PathBuf>,
    change: Change,
    label: &'static str,
    tx: &Sender<Event>,
) -> Vec<PathBuf> {
    let _ = tx.send(Event::Log(format!("{label} · {} tracks", paths.len())));
    let total = paths.len();
    paths
        .into_iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let _ = tx.send(Event::Progress(label, i, total, Some(p.clone())));
            Some(p)
        })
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
                let _ = tx.send(Event::Flag(p.clone(), "Error"));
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
            let total = paths.len();
            for (i, path) in paths.into_iter().enumerate() {
                let _ = tx.send(Event::Progress("Renaming", i, total, Some(path.clone())));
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
            let total = paths.len();
            for (i, path) in paths.into_iter().enumerate() {
                let _ = tx.send(Event::Progress("Renaming", i, total, Some(path.clone())));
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
        let changed = self
            .review_search
            .show(ui, "Search tracks, albums or artists");
        let visible = self
            .review
            .iter()
            .filter(|r| r.matches(&self.review_search))
            .count();
        let count = self.review.iter().filter(|r| r.choice.is_some()).count();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{visible} / {} tracks", self.review.len()));
            if ui
                .add_enabled(
                    self.review_search.valid() && (count > 0 || self.online.is_some()),
                    egui::Button::new(if self.online.is_some() {
                        format!("Save all {count} choices and continue")
                    } else {
                        format!("Save all {count} choices")
                    }),
                )
                .clicked()
            {
                let rows = std::mem::take(&mut self.review);
                let online = self.online.take();
                let rename_only = online.is_none() && self.rules.rename;
                self.stop();
                self.busy.extend(rows.iter().map(|r| r.path.clone()));
                if let Some(batch) = &online {
                    self.busy.extend(batch.paths.iter().cloned());
                }
                self.job(ctx, "Saving choices", move |tx| {
                    let total = rows.len();
                    for (n, row) in rows.into_iter().enumerate() {
                        let _ =
                            tx.send(Event::Progress("Saving", n, total, Some(row.path.clone())));
                        let Some(i) = row.choice else {
                            let _ = tx.send(Event::Flag(row.path, "Skipped"));
                            continue;
                        };
                        let artist = row.artists[i].0.clone();
                        let change = match row.original {
                            Some(original) => Change::Recheck {
                                original,
                                title: row.title,
                                artist: artist.clone(),
                            },
                            None => Change::MissingArtist {
                                title: row.title,
                                artist: artist.clone(),
                            },
                        };
                        let result = media::apply(&row.path, &change);
                        let msg = match result {
                            Ok(_) => {
                                let _ = tx.send(Event::Saved(row.path.clone()));
                                let _ = tx.send(Event::Confirmed(row.path.clone()));
                                if rename_only {
                                    rename_one(row.path.clone(), &tx);
                                }
                                format!("Saved {} · {artist}", name(&row.path))
                            }
                            Err(e) => {
                                let _ = tx.send(Event::Flag(row.path.clone(), "Error"));
                                format!("{} · {e:#}", name(&row.path))
                            }
                        };
                        let _ = tx.send(Event::Log(msg));
                    }
                    if let Some(online) = online {
                        online.finish(&tx);
                    }
                });
            }
            if self.online.is_none()
                && ui
                    .button("Back to library")
                    .on_hover_text("Keep your choices for later")
                    .clicked()
            {
                self.stop();
                self.review.append(&mut self.checks.results);
                self.checks.results = std::mem::take(&mut self.review);
                if let Some(i) = self.focus {
                    self.player.select(self.files[i].path.clone());
                }
            }
            if ui.button("Cancel").clicked() {
                self.stop();
                for t in &mut self.files {
                    if t.status == "Review" && self.review.iter().any(|r| r.path == t.path) {
                        t.status = "Skipped";
                    }
                }
                self.review.clear();
                self.online = None;
            }
        });
        ui.separator();
        let mut toggle = None;
        let mut scroll = egui::ScrollArea::vertical().id_salt("review_rows");
        if changed {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        if visible == 0 && self.review_search.valid() {
            ui.label("No matches. Try a different search or clear the filter.");
        }
        let mut picker_open = false;
        scroll.show(ui, |ui| {
            for row in &mut self.review {
                if !row.matches(&self.review_search) {
                    continue;
                }
                let show_all = row.matches_track(&self.review_search);
                ui.push_id(&row.path, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let active = self.player.path == row.path && self.player.running();
                        if ui.button(if active { "Pause" } else { "Play" }).clicked() {
                            toggle = Some(row.path.clone());
                        }
                        ui.strong(&row.title);
                        if !row.album.is_empty() {
                            ui.weak(&row.album);
                        }
                    });
                    ui.weak(row.path.display().to_string());
                    if let Some(original) = &row.original {
                        ui.label(format!(
                            "Current artist: {}   ·   Choose a match below to save.",
                            if original[1].is_empty() {
                                "(missing)"
                            } else {
                                &original[1]
                            }
                        ));
                    }
                    if !show_all {
                        if let Some((artist, album)) = row.artists.iter().find(|(artist, album)| {
                            self.review_search.matches(artist) || self.review_search.matches(album)
                        }) {
                            ui.label(format!("Match · {artist} · {album}"));
                        }
                    }
                    let width = ui.available_width().min(490.);
                    egui::ComboBox::from_id_salt("artist")
                        .width(width)
                        .height(274.)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .truncate()
                        .selected_text(
                            row.choice
                                .map(|i| row.artists[i].0.as_str())
                                .unwrap_or("Skip / choose artist"),
                        )
                        .show_ui(ui, |ui| {
                            picker_open = true;
                            let opening = self
                                .artist_filter
                                .as_ref()
                                .is_none_or(|(path, _)| path != &row.path);
                            if opening {
                                self.artist_filter = Some((row.path.clone(), String::new()));
                            }
                            let query = &mut self.artist_filter.as_mut().unwrap().1;
                            let field = ui.add(
                                egui::TextEdit::singleline(query)
                                    .hint_text("Search artist or album")
                                    .desired_width((width - 18.).max(80.))
                                    .char_limit(256),
                            );
                            if opening {
                                field.request_focus();
                            }
                            let enter =
                                field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            let mut selected = false;
                            if ui
                                .selectable_value(&mut row.choice, None, "Skip this track")
                                .clicked()
                            {
                                selected = true;
                            }
                            let mut options = egui::ScrollArea::vertical()
                                .id_salt("matches")
                                .max_height(192.);
                            if opening || field.changed() {
                                options = options.vertical_scroll_offset(0.);
                            }
                            options.show(ui, |ui| {
                                let mut found = false;
                                for (i, (artist, album)) in row.artists.iter().enumerate() {
                                    if query.trim().is_empty() {
                                        if !show_all
                                            && !self.review_search.matches(artist)
                                            && !self.review_search.matches(album)
                                        {
                                            continue;
                                        }
                                    } else if !artist_matches(query, artist, album) {
                                        continue;
                                    }
                                    if enter && !found && !query.trim().is_empty() {
                                        row.choice = Some(i);
                                        selected = true;
                                    }
                                    found = true;
                                    if ui
                                        .selectable_value(
                                            &mut row.choice,
                                            Some(i),
                                            format!("{artist} · {album}"),
                                        )
                                        .clicked()
                                    {
                                        selected = true;
                                    }
                                }
                                if !found {
                                    ui.weak("No matching artists or albums");
                                }
                            });
                            if selected {
                                field.surrender_focus();
                                ui.memory_mut(|m| m.close_popup());
                            } else if enter {
                                field.request_focus();
                            }
                        });
                    ui.separator();
                });
            }
        });
        if !picker_open {
            self.artist_filter = None;
        }
        if let Some(path) = toggle {
            self.toggle_track(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{ensure, Context, Result};
    use lofty::file::TaggedFileExt;
    #[test]
    #[ignore = "uses the live catalogue and FFmpeg"]
    fn force_recheck_existing_artist() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sample.mp3");
        ensure!(media::command("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=d=1",
                "-metadata",
                "title=One More Time",
                "-metadata",
                "artist=Incorrect"
            ])
            .arg(&path)
            .status()?
            .success());
        let (tx, rx) = std::sync::mpsc::channel();
        recheck(path.clone(), tx);
        let row = rx
            .into_iter()
            .find_map(|e| match e {
                Event::Review(mut rows) => rows.pop(),
                Event::RecheckNotice(s) => panic!("{s}"),
                _ => None,
            })
            .context("missing review")?;
        assert!(row.choice.is_none());
        assert_eq!(media::read(&path)?[1], "Incorrect");
        let artist = row
            .artists
            .iter()
            .find(|(a, _)| a == "Daft Punk")
            .context("no match")?
            .0
            .clone();
        let change = Change::Recheck {
            original: row.original.unwrap(),
            title: row.title,
            artist,
        };
        media::apply(&path, &change)?;
        assert_eq!(media::read(&path)?[1], "Daft Punk");
        assert!(media::apply(&path, &change).is_err());
        Ok(())
    }
    #[test]
    fn typing_in_dropdown_and_pressing_enter_selects_filtered_artist() {
        use eframe::egui::{self, Event};
        let mut app = Desk::default();
        app.review.push(Row {
            original: None,
            path: "song.wav".into(),
            title: "Track".into(),
            album: String::new(),
            artists: vec![
                ("First Artist".into(), "Demo".into()),
                ("Dean Martin".into(), "Classic Christmas".into()),
            ],
            choice: Some(0),
        });
        let ctx = egui::Context::default();
        let frame = |app: &mut Desk, events| {
            ctx.run(
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 700.),
                    )),
                    ..Default::default()
                },
                |ctx| app.workspace(ctx, false),
            )
        };
        frame(&mut app, vec![]);
        let output = frame(&mut app, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "First Artist" => {
                    Some(t.pos + egui::vec2(5., 5.))
                }
                _ => None,
            })
            .unwrap();
        for pressed in [true, false] {
            frame(
                &mut app,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        frame(&mut app, vec![Event::Text("mart class".into())]);
        assert_eq!(app.artist_filter.as_ref().unwrap().1, "mart class");
        assert_eq!(app.review[0].choice, Some(0));
        frame(
            &mut app,
            vec![Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
        );
        assert_eq!(app.review[0].choice, Some(1));
    }
    #[test]
    fn picker_filters_by_artist_and_album() {
        assert!(artist_matches(
            "class MART",
            "Dean Martin",
            "Classic Christmas"
        ));
        assert!(artist_matches("BUBL", "Michael Bublé", "Christmas"));
        assert!(!artist_matches("Dean", "Other", "Christmas"));
    }
    #[test]
    fn review_search_matches_track_and_candidate_albums() {
        let row = Row {
            original: None,
            path: "song.mp3".into(),
            title: "One More Time".into(),
            album: "Compilation".into(),
            artists: vec![
                ("First".into(), "Other".into()),
                ("Daft Punk".into(), "Discovery".into()),
            ],
            choice: Some(1),
        };
        for pattern in ["^one more", "^compilation$", "disco.*y$", "daft|winter"] {
            assert!(row.matches(&crate::search::Search::with_regex(pattern)));
        }
        assert!(!row.matches(&crate::search::Search::with_regex("^no match$")));
        assert_eq!(row.choice, Some(1));
    }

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
