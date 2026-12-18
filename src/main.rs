#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod diagnostics;
mod filename;
mod media;
mod rename;
mod review;
mod setup;
use eframe::egui::{self, Color32, RichText};
use media::{Change, Fields, Rules, FORMATS, LABELS};
use std::{
    path::{Path, PathBuf},
    process::Child,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

#[derive(PartialEq, Default)]
enum Page {
    #[default]
    Editor,
    Batch,
    Download,
}
enum Event {
    Renamed(PathBuf, PathBuf),
    BatchReview(Vec<review::Row>, review::Online),
    ToolsChecked(Vec<String>),
    SetupProgress(String),
    SetupFinished(Result<(), String>),
    Review(Vec<review::Row>),
    Saved(PathBuf),
    Imported(PathBuf, Fields),
    Log(String),
    Done,
}
#[derive(Default)]
struct Desk {
    online: Option<review::Online>,
    missing: Vec<String>,
    setup_open: bool,
    setup_message: String,
    review: Vec<review::Row>,
    files: Vec<(PathBuf, bool)>,
    focus: Option<usize>,
    fields: Fields,
    page: Page,
    rules: Rules,
    url: String,
    directory: PathBuf,
    fmt: usize,
    log: Vec<String>,
    worker: Option<Receiver<Event>>,
    player: Option<Child>,
    playing: PathBuf,
    confirm: bool,
}
impl Desk {
    fn record(&mut self, message: String) {
        if let Err(e) = diagnostics::write(&message) {
            self.log.push(format!("Cannot write diagnostic log: {e}"));
        }
        self.log.push(message);
    }
    fn add(&mut self, p: PathBuf) {
        if !self.files.iter().any(|(f, _)| f == &p) {
            self.files.push((p, true));
        }
    }
    fn focus(&mut self, i: usize) {
        match media::read(&self.files[i].0) {
            Ok(v) => {
                self.fields = v;
                self.focus = Some(i)
            }
            Err(e) => {
                self.focus = None;
                self.record(e.to_string());
            }
        }
    }
    fn job(&mut self, ctx: &egui::Context, work: impl FnOnce(Sender<Event>) + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.worker = Some(rx);
        let ctx = ctx.clone();
        thread::spawn(move || {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(tx.clone()))).is_err()
            {
                let _ = tx.send(Event::Log(
                    "Operation stopped unexpectedly. See the diagnostic log.".into(),
                ));
            }
            let _ = tx.send(Event::Done);
            ctx.request_repaint();
        });
    }
    fn play(&mut self, path: PathBuf, audio_only: bool) {
        self.stop();
        let mut player = media::command("ffplay");
        player.arg("-autoexit");
        if audio_only {
            player.args(["-nodisp", "-vn"]);
        } else {
            player.args(["-window_title", "QuickTagger Player"]);
        }
        match player.arg("-i").arg(&path).spawn() {
            Ok(child) => {
                self.player = Some(child);
                self.record(format!("Playback started: {}", path.display()));
                self.playing = path;
            }
            Err(e) => self.record(format!("Cannot start ffplay: {e}")),
        }
    }
    fn stop(&mut self) {
        if let Some(mut p) = self.player.take() {
            let _ = p.kill();
            let _ = p.wait();
        }
        self.playing.clear();
    }
    fn apply(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>, change: Change) {
        self.stop();
        self.job(ctx, move |tx| {
            for p in paths {
                let result = match media::apply(&p, &change) {
                    Ok(msg) => {
                        let _ = tx.send(Event::Saved(p.clone()));
                        format!("Saved {}  {msg}", p.display())
                    }
                    Err(e) => format!("Failed {}  ·  {e:#}", p.display()),
                };
                let _ = tx.send(Event::Log(result));
            }
        });
    }
    fn selected(&self) -> Vec<PathBuf> {
        self.files
            .iter()
            .filter(|(_, s)| *s)
            .map(|(p, _)| p.clone())
            .collect()
    }
    fn library_paths(&self) -> Vec<PathBuf> {
        self.files.iter().map(|(path, _)| path.clone()).collect()
    }
    fn import(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        self.job(ctx, move |tx| {
            for p in paths {
                match media::read(&p) {
                    Ok(v) => {
                        let _ = tx.send(Event::Imported(p, v));
                    }
                    Err(e) => {
                        let _ = tx.send(Event::Log(format!("{} · {e}", p.display())));
                    }
                }
            }
        });
    }
    fn panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.page, Page::Editor, "Tag editor");
            ui.selectable_value(&mut self.page, Page::Batch, "Batch tools");
            ui.selectable_value(&mut self.page, Page::Download, "Downloader");
        });
        ui.separator();
        ui.add_space(14.);
        match self.page {
            Page::Editor => {
                ui.heading("Track details");
                if let Some(i) = self.focus {
                    ui.weak(self.files[i].0.display().to_string());
                    ui.add_space(12.);
                    for (label, v) in LABELS.iter().zip(&mut self.fields) {
                        ui.label(*label);
                        ui.add(egui::TextEdit::singleline(v).desired_width(340.));
                    }
                    ui.add_space(12.);
                    if ui.button("Save track").clicked() {
                        self.apply(
                            ctx,
                            vec![self.files[i].0.clone()],
                            Change::Edit(self.fields.clone()),
                        );
                    }
                    if ui.button("Save and rename").clicked() {
                        let path = self.files[i].0.clone();
                        let fields = self.fields.clone();
                        self.stop();
                        self.job(ctx, move |tx| {
                            match media::apply(&path, &Change::Edit(fields)) {
                                Ok(_) => {
                                    let _ = tx.send(Event::Saved(path.clone()));
                                    review::rename_one(path, &tx);
                                }
                                Err(e) => {
                                    let _ = tx.send(Event::Log(format!(
                                        "Save failed: {} · {e:#}",
                                        path.display()
                                    )));
                                }
                            }
                        });
                    }
                } else {
                    ui.label("Add a track to edit its tags.");
                }
            }
            Page::Batch => {
                let paths = self.selected();
                ui.heading("Automated tagging");
                ui.label(format!("{} checked tracks", paths.len()));
                if ui
                    .add_enabled(
                        !paths.is_empty(),
                        egui::Button::new("Find missing artists and titles…"),
                    )
                    .clicked()
                {
                    let selected = paths.clone();
                    let library = self.library_paths();
                    self.stop();
                    self.job(ctx, move |tx| review::find(selected, library, tx));
                }
                ui.add_space(12.);
                ui.checkbox(&mut self.rules.spaces, "Clean up whitespace");
                ui.checkbox(
                    &mut self.rules.infer,
                    "Repair artist, title and track from filenames",
                );
                ui.checkbox(&mut self.rules.comments, "Remove comments");
                ui.checkbox(
                    &mut self.rules.clean_download,
                    "Clean yt-dlp tags and remove web metadata",
                );
                ui.checkbox(
                    &mut self.rules.lookup,
                    "Fill missing album, genre and track from iTunes",
                );
                ui.checkbox(&mut self.rules.artwork, "Fetch matching album artwork");
                ui.checkbox(&mut self.rules.rename, "Rename last: Artist - Title.ext");
                ui.add_space(10.);
                if ui
                    .add_enabled(
                        !paths.is_empty()
                            && (self.rules.spaces
                                || self.rules.infer
                                || self.rules.comments
                                || self.rules.clean_download
                                || self.rules.lookup
                                || self.rules.rename
                                || self.rules.artwork),
                        egui::Button::new("Apply checked options"),
                    )
                    .clicked()
                {
                    self.stop();
                    let rules = self.rules.clone();
                    let selected = paths.clone();
                    let library = self.library_paths();
                    self.job(ctx, move |tx| review::batch(selected, library, rules, tx));
                }
                ui.add_space(22.);
                ui.separator();
                ui.heading("Remove tags");
                ui.label("Erase supported tags and embedded artwork from checked tracks.");
                if ui
                    .add_enabled(!paths.is_empty(), egui::Button::new("Remove all tags…"))
                    .clicked()
                {
                    self.confirm = true;
                }
                if self.confirm {
                    ui.label(format!(
                        "Permanently remove tags from {} files?",
                        paths.len()
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Confirm removal").clicked() {
                            self.confirm = false;
                            self.apply(ctx, paths, Change::Strip);
                        }
                        if ui.button("Cancel").clicked() {
                            self.confirm = false;
                        }
                    });
                }
            }
            Page::Download => {
                ui.heading("Download media");
                ui.label("Track or video URL");
                ui.add(egui::TextEdit::singleline(&mut self.url).desired_width(f32::INFINITY));
                ui.add_space(12.);
                ui.horizontal(|ui| {
                    for (i, fmt) in FORMATS.iter().enumerate() {
                        ui.selectable_value(&mut self.fmt, i, fmt.to_uppercase());
                    }
                });
                ui.add_space(12.);
                ui.label("Save to");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Choose folder…").clicked() {
                        if let Some(p) = rfd::FileDialog::new().pick_folder() {
                            self.directory = p;
                        }
                    }
                    ui.label(self.directory.display().to_string());
                });
                if ui
                    .add_enabled(
                        !self.url.trim().is_empty(),
                        egui::Button::new("Download and add to library"),
                    )
                    .clicked()
                {
                    let url = self.url.trim().to_owned();
                    let dir = self.directory.clone();
                    let fmt = FORMATS[self.fmt];
                    self.record(format!("Download requested: {fmt} into {}", dir.display()));
                    self.job(ctx, move |tx| match media::download(&url, fmt, &dir) {
                        Ok(p) => match media::read(&p) {
                            Ok(v) => {
                                let _ = tx.send(Event::Log(format!("Downloaded {}", p.display())));
                                let _ = tx.send(Event::Imported(p, v));
                            }
                            Err(e) => {
                                let _ = tx.send(Event::Log(format!(
                                    "Downloaded {} but could not read tags: {e}",
                                    p.display()
                                )));
                            }
                        },
                        Err(e) => {
                            let _ = tx.send(Event::Log(format!("Download failed · {e:#}")));
                        }
                    });
                }
            }
        }
    }
}

impl eframe::App for Desk {
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.stop();
    }
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if self.worker.is_some() {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        let events: Vec<_> = self.worker.iter().flat_map(|rx| rx.try_iter()).collect();
        for e in events {
            match e {
                Event::ToolsChecked(names) => {
                    self.record(if names.is_empty() {
                        "Startup check: all media tools available".into()
                    } else {
                        format!("Startup check: unavailable tools: {}", names.join(", "))
                    });
                    self.setup_open = !names.is_empty();
                    self.missing = names;
                }
                Event::SetupProgress(s) => {
                    let _ = diagnostics::write(&s);
                    self.setup_message = s;
                }
                Event::SetupFinished(result) => match result {
                    Ok(()) => {
                        self.setup_open = false;
                        self.missing.clear();
                        self.setup_message.clear();
                        self.record("Latest media tools installed and verified.".into());
                    }
                    Err(e) => {
                        self.setup_open = true;
                        self.setup_message = format!("Installation failed · {e}");
                        self.record(self.setup_message.clone());
                    }
                },
                Event::Imported(p, v) => {
                    self.record(format!("Imported {}", p.display()));
                    self.add(p.clone());
                    if self.focus.is_none() {
                        self.focus = self.files.iter().position(|(f, _)| *f == p);
                        self.fields = v;
                    }
                }
                Event::Log(s) => self.record(s),
                Event::Renamed(old, new) => {
                    for (p, _) in &mut self.files {
                        if *p == old {
                            *p = new.clone();
                        }
                    }
                    if let Some(i) = self.focus {
                        if self.files[i].0 == new {
                            self.focus(i);
                        }
                    }
                }
                Event::Review(rows) => self.review = rows,
                Event::BatchReview(rows, online) => {
                    self.review = rows;
                    self.online = Some(online);
                }
                Event::Saved(p) => {
                    if let Some(i) = self.focus {
                        if self.files[i].0 == p && p.exists() {
                            self.focus(i);
                        }
                    }
                }
                Event::Done => {
                    self.worker = None;
                }
            }
        }
        if let Some(player) = &mut self.player {
            if let Ok(Some(status)) = player.try_wait() {
                if !status.success() {
                    self.record(format!("Player exited with {status}"));
                }
                self.player = None;
                self.playing.clear();
            }
            ctx.request_repaint_after(Duration::from_millis(400));
        }
        let ready = self.worker.is_none() && self.review.is_empty() && !self.setup_open;
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(8.);
            ui.horizontal(|ui| {
                ui.heading(RichText::new("QuickTagger").color(Color32::from_rgb(116, 218, 198)));
                ui.separator();
                ui.label("Media library");
                if ui
                    .add_enabled(ready, egui::Button::new("Media tools…"))
                    .clicked()
                {
                    self.setup_open = true;
                    self.setup_message.clear();
                }
            });
            ui.add_space(8.);
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if self.review.is_empty()
                    && ui
                        .add_enabled(self.focus.is_some() && ready, egui::Button::new("Play"))
                        .clicked()
                {
                    self.play(self.files[self.focus.unwrap()].0.clone(), false);
                }
                if ui
                    .add_enabled(self.player.is_some(), egui::Button::new("Stop"))
                    .clicked()
                {
                    self.stop();
                }
                if self.player.is_some() {
                    ui.label(format!("Playing · {}", name(&self.playing)));
                    if self.review.is_empty() {
                        ui.weak("Space to pause in player");
                    }
                }
                if self.worker.is_some() {
                    ui.spinner();
                    ui.label("Working…");
                }
            });
            ui.collapsing("Activity history", |ui| {
                if let Ok(path) = diagnostics::path() {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Open diagnostic log").clicked() {
                            if let Err(e) = diagnostics::open() {
                                self.record(format!("Cannot open log: {e}"));
                            }
                        }
                        ui.weak(path.display().to_string());
                    });
                }
                egui::ScrollArea::vertical()
                    .max_height(105.)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for s in &self.log {
                            ui.label(s);
                        }
                    });
            });
            if let Some(s) = self.log.last() {
                ui.label(s);
            }
        });
        egui::SidePanel::left("library")
            .default_width(300.)
            .show(ctx, |ui| {
                ui.add_enabled_ui(ready, |ui| {
                    ui.heading("Library");
                    ui.horizontal(|ui| {
                        if ui.button("Add files…").clicked() {
                            if let Some(v) = rfd::FileDialog::new()
                                .add_filter("Media", &FORMATS)
                                .pick_files()
                            {
                                self.import(ctx, v);
                            }
                        }
                        if ui.button("Add folder…").clicked() {
                            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                match std::fs::read_dir(dir) {
                                    Ok(dir) => {
                                        let mut v: Vec<_> = dir
                                            .flatten()
                                            .map(|e| e.path())
                                            .filter(|p| {
                                                p.is_file()
                                                    && FORMATS.contains(
                                                        &p.extension()
                                                            .unwrap_or_default()
                                                            .to_string_lossy()
                                                            .to_lowercase()
                                                            .as_str(),
                                                    )
                                            })
                                            .collect();
                                        v.sort();
                                        self.import(ctx, v);
                                    }
                                    Err(e) => self.record(e.to_string()),
                                }
                            }
                        }
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(format!("{} tracks", self.files.len()));
                        for (s, b) in [("All", true), ("None", false)] {
                            if ui.small_button(s).clicked() {
                                for (_, v) in &mut self.files {
                                    *v = b;
                                }
                            }
                        }
                    });
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for i in 0..self.files.len() {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.files[i].1, "");
                                if ui
                                    .selectable_label(self.focus == Some(i), name(&self.files[i].0))
                                    .clicked()
                                {
                                    self.focus(i);
                                }
                            });
                        }
                    });
                });
            });
        egui::CentralPanel::default().show(ctx, |ui| {
            if !self.review.is_empty() {
                self.artist_review(ui, ctx);
            } else {
                ui.add_enabled_ui(ready, |ui| self.panel(ui, ctx));
            }
        });
        if self.setup_open {
            egui::Window::new("Media tool setup").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER,egui::Vec2::ZERO).show(ctx,|ui|{
                ui.set_max_width(430.);
                if !self.missing.is_empty(){ui.heading("Media tools needed");ui.label(format!("Missing or unavailable: {}",self.missing.join(", ")));}
                ui.label("Install the latest yt-dlp and FFmpeg for downloading and playback. FFprobe and FFplay are included.");
                if !self.setup_message.is_empty(){ui.label(&self.setup_message);}
                if self.worker.is_some(){ui.spinner();}else{ui.horizontal(|ui|{
                    if ui.button("Install latest tools").clicked(){
                        self.setup_message="Starting download…".into();
                        self.job(ctx,|tx|{
                            let result=setup::install(|s|{let _=tx.send(Event::SetupProgress(s));}).map_err(|e|format!("{e:#}"));
                            let _=tx.send(Event::SetupFinished(result));
                        });
                    }
                    if ui.button("Close").clicked(){self.setup_open=false;}
                });}
            });
        }
    }
}
fn name(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn main() -> eframe::Result<()> {
    let _ = diagnostics::write(&format!(
        "Starting QuickTagger {} on {} {} | {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::env::current_exe().unwrap_or_default().display()
    ));
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let _ = diagnostics::write(&format!("Panic: {p}"));
        previous(p);
    }));
    #[cfg(target_os = "macos")]
    {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut dirs: Vec<_> = std::env::split_paths(&path).collect();
        dirs.extend([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]);
        if let Ok(path) = std::env::join_paths(dirs) {
            std::env::set_var("PATH", path);
        }
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1020., 680.])
            .with_min_inner_size([760., 540.]),
        ..Default::default()
    };
    eframe::run_native(
        "QuickTagger",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            let home = std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            let downloads = home.join("Downloads");
            let mut desk = Desk {
                directory: if downloads.is_dir() { downloads } else { home },
                rules: Rules {
                    clean_download: true,
                    rename: true,
                    spaces: true,
                    infer: true,
                    ..Default::default()
                },
                ..Desk::default()
            };
            desk.job(&cc.egui_ctx, |tx| {
                let _ = tx.send(Event::ToolsChecked(setup::missing()));
            });
            Ok(Box::new(desk))
        }),
    )
}
