use super::{egui, media, name, Change, Desk, Event, PathBuf, Sender};
use std::collections::HashMap;
pub struct Row {
    path: PathBuf,
    title: String,
    artists: Vec<(String, String)>,
    choice: Option<usize>,
}
pub fn find(paths: Vec<PathBuf>, tx: Sender<Event>) {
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
    let _ = tx.send(Event::Review(rows));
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
                    count > 0,
                    egui::Button::new(format!("Save {count} artist tags")),
                )
                .clicked()
            {
                let rows = std::mem::take(&mut self.review);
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
                                format!("Saved {} · {artist}", name(&row.path))
                            }
                            Err(e) => format!("{} · {e:#}", name(&row.path)),
                        };
                        let _ = tx.send(Event::Log(msg));
                    }
                });
            }
            if ui.button("Cancel").clicked() {
                self.review.clear();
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
