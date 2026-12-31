#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod checks;
mod diagnostics;
mod downloads;
mod encoding;
mod filename;
mod library;
mod media;
mod playback;
mod player;
mod remux;
mod rename;
mod review;
mod search;
mod setup;
mod style;
mod trim;
mod vegas;
use eframe::egui;
use media::{Change, Fields, Rules, FORMATS, LABELS};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

#[derive(PartialEq, Default)]
enum Page {
    #[default]
    Editor,
    Batch,
    Remux,
    Download,
}
enum Event {
    Progress(&'static str, usize, usize, Option<PathBuf>),
    Remuxed(PathBuf, Fields),
    RemuxSummary(usize, usize),
    Encoding(&'static str, usize, usize, PathBuf, u8),
    Flag(PathBuf, &'static str),
    Renamed(PathBuf, PathBuf),
    BatchReview(Vec<review::Row>, review::Online),
    ToolsChecked(Vec<String>, Vec<(&'static str, String)>),
    SetupProgress(String),
    SetupFinished(Result<(), String>),
    Review(Vec<review::Row>),
    Confirmed(PathBuf),
    Saved(PathBuf),
    Imported(PathBuf, Fields),
    RecheckNotice(String),
    Log(String),
    Done,
}
struct Track {
    status: &'static str,
    path: PathBuf,
    checked: bool,
    fields: Fields,
}
impl Track {
    fn matches(&self, search: &search::Search) -> bool {
        !search.active()
            || self.fields[..3].iter().any(|v| search.matches(v))
            || search.matches(&name(&self.path))
    }
}
#[derive(Default)]
struct Desk {
    checks: checks::Checks,
    downloads: downloads::Downloads,
    busy: std::collections::HashSet<PathBuf>,
    confirmed: std::collections::HashSet<PathBuf>,
    library_search: search::Search,
    review_search: search::Search,
    artist_filter: Option<(PathBuf, String)>,
    online: Option<review::Online>,
    missing: Vec<String>,
    setup_open: bool,
    tool_report: setup::Report,
    tool_check: Option<Receiver<setup::Report>>,
    setup_message: String,
    review: Vec<review::Row>,
    files: Vec<Track>,
    focus: Option<usize>,
    fields: Fields,
    page: Page,
    remuxer: remux::Remuxer,
    remux_summary: String,
    encoding: Option<(PathBuf, u8)>,
    rules: Rules,
    url: String,
    directory: PathBuf,
    fmt: usize,
    vegas: bool,
    log: Vec<String>,
    worker: Option<Receiver<Event>>,
    player: player::Player,
    progress: (&'static str, usize, usize),
    started: Option<std::time::Instant>,
    history_open: bool,
    hide_panel: bool,
    order: Vec<usize>,
    sort: Option<usize>,
    descending: bool,
    confirm: bool,
}
fn expand_inputs(inputs: Vec<PathBuf>, tx: &Sender<Event>) -> Vec<PathBuf> {
    let supported = |path: &Path| {
        path.extension()
            .is_some_and(|ext| FORMATS.iter().any(|fmt| ext.eq_ignore_ascii_case(fmt)))
            && path.is_file()
    };
    let mut paths = Vec::new();
    for input in inputs {
        if input.is_dir() {
            let start = paths.len();
            match std::fs::read_dir(&input) {
                Ok(entries) => {
                    for entry in entries {
                        match entry {
                            Ok(e) if supported(&e.path()) => paths.push(e.path()),
                            Ok(_) => {}
                            Err(e) => {
                                let _ = tx.send(Event::Log(format!(
                                    "Cannot read entry in {}: {e}",
                                    input.display()
                                )));
                            }
                        }
                    }
                    paths[start..].sort();
                    let _ = tx.send(Event::Log(format!(
                        "Opening folder {} ({} supported files)",
                        input.display(),
                        paths.len() - start
                    )));
                }
                Err(e) => {
                    let _ = tx.send(Event::Log(format!(
                        "Cannot open folder {}: {e}",
                        input.display()
                    )));
                }
            }
        } else if supported(&input) {
            paths.push(input);
        } else {
            let _ = tx.send(Event::Log(format!(
                "Unsupported or missing file: {}",
                input.display()
            )));
        }
    }
    let mut seen = std::collections::HashSet::new();
    paths.retain(|p| seen.insert(p.clone()));
    paths
}

fn import_paths(inputs: Vec<PathBuf>, tx: &Sender<Event>) {
    let paths = expand_inputs(inputs, tx);
    let total = paths.len();
    for (i, p) in paths.into_iter().enumerate() {
        let _ = tx.send(Event::Progress("Importing files", i, total, None));
        match media::read(&p) {
            Ok(v) => {
                let previous = checks::previous(&p);
                let _ = tx.send(Event::Imported(p.clone(), v));
                if let Some(status) = previous {
                    let _ = tx.send(Event::Flag(p, status));
                }
            }
            Err(e) => {
                let _ = tx.send(Event::Log(format!("{} · {e}", p.display())));
            }
        }
    }
}

#[test]
fn explorer_folders_match_add_folder() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("Music & Samples");
    std::fs::create_dir_all(dir.join("nested"))?;
    let files = ["a.MP3", "b.flac", "c.wav", "d.Mp4"].map(|n| dir.join(n));
    for f in &files {
        std::fs::write(f, [])?;
    }
    std::fs::write(dir.join("nested/ignored.mp3"), [])?;
    std::fs::write(dir.join("notes.txt"), [])?;
    let (tx, _rx) = mpsc::channel();
    assert_eq!(expand_inputs(vec![dir, files[1].clone()], &tx), files);
    Ok(())
}
impl Desk {
    fn record(&mut self, message: String) {
        if let Err(e) = diagnostics::write(&message) {
            self.log.push(format!("Cannot write diagnostic log: {e}"));
        }
        self.log.push(message);
    }
    fn refresh_track(&mut self, path: &Path) {
        if let Some(i) = self.files.iter().position(|t| t.path == path) {
            if let Ok(fields) = media::read(path) {
                if self.player.path == path {
                    self.player.dirty = true;
                }
                self.files[i].fields = fields.clone();
                if self.focus == Some(i) {
                    self.fields = fields;
                }
            }
        }
    }
    fn focus(&mut self, i: usize) {
        match media::read(&self.files[i].path) {
            Ok(v) => {
                self.files[i].fields = v.clone();

                self.fields = v;
                self.focus = Some(i);
                self.player.select(self.files[i].path.clone());
            }
            Err(e) => {
                self.focus = None;
                self.record(e.to_string());
            }
        }
    }
    fn job(
        &mut self,
        ctx: &egui::Context,
        task: &'static str,
        work: impl FnOnce(Sender<Event>) + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.worker = Some(rx);
        self.progress = (task, 0, 0);
        self.started = Some(std::time::Instant::now());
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
    fn apply(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>, change: Change) {
        self.stop();
        self.queue(&paths);
        self.job(ctx, "Saving tags", move |tx| {
            let total = paths.len();
            for (i, p) in paths.into_iter().enumerate() {
                let _ = tx.send(Event::Progress("Saving tags", i, total, Some(p.clone())));
                let result = match media::apply(&p, &change) {
                    Ok(msg) => {
                        let _ = tx.send(Event::Saved(p.clone()));
                        format!("Saved {}  {msg}", p.display())
                    }
                    Err(e) => {
                        let _ = tx.send(Event::Flag(p.clone(), "Error"));
                        format!("Failed {}  ·  {e:#}", p.display())
                    }
                };
                let _ = tx.send(Event::Log(result));
            }
        });
    }
    fn selected(&self) -> Vec<PathBuf> {
        self.files
            .iter()
            .filter(|t| t.checked && t.matches(&self.library_search))
            .map(|t| t.path.clone())
            .collect()
    }
    fn library_paths(&self) -> Vec<PathBuf> {
        self.files.iter().map(|t| t.path.clone()).collect()
    }
    fn import(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        self.job(ctx, "Importing files", move |tx| {
            import_paths(paths, &tx);
        });
    }
    fn panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.page, Page::Editor, "Editor");
            ui.spacing_mut().button_padding.x = 5.;
            ui.selectable_value(&mut self.page, Page::Batch, "Batch");
            ui.selectable_value(&mut self.page, Page::Download, "Download");
            ui.selectable_value(&mut self.page, Page::Remux, "Remuxer");
        });
        ui.separator();
        ui.add_space(14.);
        match self.page {
            Page::Editor => {
                ui.heading("Track details");
                if let Some(i) = self.focus {
                    ui.add(egui::Label::new(name(&self.files[i].path)).truncate())
                        .on_hover_text(self.files[i].path.display().to_string());
                    ui.add_space(12.);
                    let locked = self.checks.contains(&self.files[i].path);
                    if locked {
                        ui.weak("Check pending for this track");
                        ui.disable();
                    }
                    for (label, v) in LABELS.iter().zip(&mut self.fields) {
                        ui.label(*label);
                        ui.add(
                            egui::TextEdit::singleline(v)
                                .desired_width(f32::INFINITY)
                                .margin(egui::Margin::symmetric(8, 5)),
                        );
                    }
                    ui.add_space(12.);
                    if ui.add(style::primary("\u{e911}  Save track")).clicked() {
                        self.apply(
                            ctx,
                            vec![self.files[i].path.clone()],
                            Change::Edit(self.fields.clone()),
                        );
                    }
                    if ui.button("Save and rename").clicked() {
                        let path = self.files[i].path.clone();
                        let fields = self.fields.clone();
                        self.stop();
                        self.queue(std::slice::from_ref(&path));
                        self.job(ctx, "Saving and renaming", move |tx| {
                            let _ =
                                tx.send(Event::Progress("Saving tags", 0, 1, Some(path.clone())));
                            match media::apply(&path, &Change::Edit(fields)) {
                                Ok(_) => {
                                    let _ = tx.send(Event::Saved(path.clone()));
                                    review::rename_one(path, &tx);
                                }
                                Err(e) => {
                                    let _ = tx.send(Event::Flag(path.clone(), "Error"));
                                    let _ = tx.send(Event::Log(format!(
                                        "Save failed: {} · {e:#}",
                                        path.display()
                                    )));
                                }
                            }
                        });
                    }
                } else {
                    ui.weak("Select a track to edit its tags.");
                }
            }
            Page::Batch => {
                let paths = self.selected();
                ui.heading("Automated tagging");
                if self.library_search.active() {
                    ui.label(format!("{} checked tracks in search results", paths.len()));
                } else {
                    ui.label(format!("{} checked tracks", paths.len()));
                }
                if ui
                    .add_enabled(
                        !paths.is_empty(),
                        egui::Button::new("Find missing artists and titles…"),
                    )
                    .clicked()
                {
                    self.enqueue(paths.clone(), false);
                    ctx.request_repaint();
                }
                let conflict = paths.iter().any(|p| self.checks.contains(p));
                if conflict {
                    ui.weak("Finish or review pending checks before changing these files.");
                }
                ui.add_enabled_ui(!conflict, |ui| {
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
                            style::primary("Apply checked options"),
                        )
                        .clicked()
                    {
                        self.stop();
                        let rules = self.rules.clone();
                        let selected = paths.clone();
                        let library = self.library_paths();
                        self.queue(&selected);
                        self.job(ctx, "Preparing batch", move |tx| {
                            review::batch(selected, library, rules, tx)
                        });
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
                });
            }
            Page::Remux => self.remux_panel(ui, ctx),
            Page::Download => {
                ui.heading("Download media");
                ui.label("Track, video or playlist URL");
                ui.add(egui::TextEdit::singleline(&mut self.url).desired_width(f32::INFINITY));
                ui.add_space(12.);
                ui.horizontal(|ui| {
                    for (i, fmt) in FORMATS.iter().enumerate() {
                        ui.selectable_value(&mut self.fmt, i, fmt.to_uppercase());
                    }
                });
                ui.add_space(12.);
                if FORMATS[self.fmt] == "mp4" {
                    if ui
                        .checkbox(&mut self.vegas, "Auto-remux for VEGAS")
                        .changed()
                    {
                        if let Err(e) =
                            save_setting("vegas-mp4", if self.vegas { "on" } else { "off" })
                        {
                            self.record(e.to_string());
                        }
                    }
                    ui.weak("Copies compatible streams. Converts other video to H.264 and audio to AAC when needed.");
                }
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
                        style::primary("\u{e902}  Queue download"),
                    )
                    .clicked()
                {
                    let url = self.url.trim().to_owned();
                    let dir = self.directory.clone();
                    let fmt = FORMATS[self.fmt];
                    self.record(format!("Download requested: {fmt} into {}", dir.display()));
                    self.downloads.requests.push_back(downloads::Request {
                        url,
                        fmt,
                        dir,
                        vegas: self.vegas && fmt == "mp4",
                    });
                    self.url.clear();
                    ctx.request_repaint();
                }
                if self.downloads.running() {
                    ui.label(format!(
                        "{} additional URLs queued",
                        self.downloads.requests.len()
                    ));
                }
                if !self.downloads.failed.is_empty()
                    && ui.button("Dismiss failed downloads").clicked()
                {
                    self.downloads.failed.clear();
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
        let mut events: Vec<_> = self.worker.iter().flat_map(|rx| rx.try_iter()).collect();
        events.extend(self.poll_downloads(ctx));
        for e in events {
            let remuxed = matches!(&e, Event::Remuxed(..));
            match e {
                Event::Encoding(label, n, total, path, p) => {
                    self.progress = (label, n, total);
                    self.flag(&path, label);
                    self.encoding = Some((path, p));
                }
                Event::RemuxSummary(saved, total) => {
                    self.remux_summary = format!("Saved {saved} of {total} copies");
                    self.record(self.remux_summary.clone());
                }
                Event::Progress(label, n, total, path) => {
                    self.encoding = None;
                    self.progress = (label, n, total);
                    if let Some(path) = path {
                        self.flag(&path, label);
                    }
                }
                Event::Flag(path, status) => self.flag(&path, status),
                Event::ToolsChecked(names, versions) => {
                    let (tx, rx) = mpsc::channel();
                    self.tool_check = Some(rx);
                    let repaint = ctx.clone();
                    thread::spawn(move || {
                        let _ = tx.send(setup::compare(versions));
                        repaint.request_repaint();
                    });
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
                Event::Imported(p, v) | Event::Remuxed(p, v) => {
                    self.record(format!("Imported {}", p.display()));
                    if let Some(t) = self.files.iter_mut().find(|t| t.path == p) {
                        t.fields = v.clone();
                    } else {
                        self.files.push(Track {
                            status: "Ready",
                            path: p.clone(),
                            checked: !remuxed,
                            fields: v.clone(),
                        });
                    }
                    if self.focus.is_none() {
                        self.focus = self.files.iter().position(|t| t.path == p);
                        self.player.select(p.clone());
                        self.fields = v;
                    }
                }
                Event::RecheckNotice(s) => {
                    self.record(s);
                    self.history_open = true;
                }
                Event::Log(s) => self.record(s),
                Event::Confirmed(p) => {
                    self.confirmed.insert(p);
                }
                Event::Renamed(old, new) => {
                    if self.busy.remove(&old) {
                        self.busy.insert(new.clone());
                    }
                    if self.confirmed.remove(&old) {
                        self.confirmed.insert(new.clone());
                    }
                    if let Some(t) = self.files.iter_mut().find(|t| t.path == old) {
                        t.path = new.clone();
                    }
                    if self.player.path == old {
                        self.player.select(new.clone());
                    }
                    self.refresh_track(&new);
                }
                Event::Review(rows) => {
                    for row in &rows {
                        self.flag(&row.path, "Review");
                    }
                    self.review_search = Default::default();
                    if let Some(r) = rows.first() {
                        self.player.select(r.path.clone());
                    }
                    self.review = rows;
                }
                Event::BatchReview(rows, online) => {
                    for row in &rows {
                        self.flag(&row.path, "Review");
                    }
                    self.review_search = Default::default();
                    if let Some(r) = rows.first() {
                        self.player.select(r.path.clone());
                    }
                    self.review = rows;
                    self.online = Some(online);
                }
                Event::Saved(p) => {
                    self.refresh_track(&p);
                    self.flag(&p, "Done");
                }
                Event::Done => {
                    self.worker = None;
                    self.encoding = None;
                    self.busy.clear();
                    for path in self.confirmed.drain() {
                        checks::remember(&path, "Checked");
                        if let Some(t) = self
                            .files
                            .iter_mut()
                            .find(|t| t.path == path && t.status == "Done")
                        {
                            t.status = "Checked";
                        }
                    }
                    for track in &mut self.files {
                        if self.checks.contains(&track.path) {
                            continue;
                        }
                        if !matches!(
                            track.status,
                            "Ready"
                                | "Review"
                                | "Error"
                                | "Skipped"
                                | "Done"
                                | "Checked"
                                | "No match"
                                | "100%"
                        ) {
                            track.status = "Done";
                        }
                    }
                    if self.player.dirty && !self.player.path.as_os_str().is_empty() {
                        self.player.select(self.player.path.clone());
                    }
                }
            }
        }
        if let Some(rx) = &self.tool_check {
            match rx.try_recv() {
                Ok(report) => {
                    for line in &report.lines {
                        self.record(line.clone());
                    }
                    self.tool_report = report;
                    self.tool_check = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.tool_check = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        self.poll_checks(ctx);
        let ready = self.worker.is_none() && self.review.is_empty() && !self.setup_open;
        self.header(ctx);
        self.player_bar(ctx);
        self.workspace(ctx, ready);
        if self.setup_open {
            egui::Window::new("Media tool setup")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER,egui::Vec2::ZERO)
                .show(ctx,|ui|{
                    ui.set_max_width(430.);
                    if !self.missing.is_empty(){
                        ui.heading("Media tools needed");
                        ui.label(format!("Missing or unavailable: {}", self.missing.join(", ")));
                    }
                    ui.label("Install the latest yt-dlp and FFmpeg for downloading and playback. FFprobe and FFplay are included.");
                    if self.tool_check.is_some(){ ui.label("Checking for tool updates…"); }
                    for line in &self.tool_report.lines{ ui.label(line); }
                    if !self.setup_message.is_empty(){ ui.label(&self.setup_message); }
                    if self.worker.is_some(){ ui.spinner(); return; }
                    ui.horizontal(|ui|{
                        let label=if self.tool_report.updates && self.missing.is_empty(){"Update tools"}else{"Install latest tools"};
                        if ui.button(label).clicked(){
                            self.tool_check=None;
                            self.setup_message="Starting download…".into();
                            self.job(ctx,"Installing tools",|tx|{
                                let result=setup::install(|s|{let _=tx.send(Event::SetupProgress(s));}).map_err(|e|format!("{e:#}"));
                                let ok=result.is_ok();
                                let _=tx.send(Event::SetupFinished(result));
                                if ok{
                                    let (missing,versions)=setup::check_tools();
                                    let _=tx.send(Event::ToolsChecked(missing,versions));
                                }
                            });
                        }
                        if ui.button("Close").clicked(){ self.setup_open=false; }
                    });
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
fn load_scale() -> f32 {
    setup::app_dir()
        .ok()
        .and_then(|p| std::fs::read_to_string(p.join("ui-scale")).ok())
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|value| (75..=200).contains(value))
        .unwrap_or(150) as f32
        / 100.
}
fn save_scale(percent: u16) -> anyhow::Result<()> {
    save_setting("ui-scale", &percent.to_string())
}
fn save_setting(key: &str, value: &str) -> anyhow::Result<()> {
    use std::io::Write;
    let dir = setup::app_dir()?;
    std::fs::create_dir_all(&dir)?;
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    write!(file, "{value}")?;
    file.persist(dir.join(key))?;
    Ok(())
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
            .with_icon(style::icon())
            .with_inner_size([1430., 890.])
            .with_min_inner_size([880., 650.]),
        ..Default::default()
    };
    eframe::run_native(
        "QuickTagger",
        options,
        Box::new(|cc| {
            style::install(&cc.egui_ctx);
            cc.egui_ctx.set_zoom_factor(load_scale());
            let home = std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            let downloads = home.join("Downloads");
            let mut desk = Desk {
                vegas: setup::app_dir()
                    .ok()
                    .and_then(|d| std::fs::read_to_string(d.join("vegas-mp4")).ok())
                    .as_deref()
                    == Some("on"),
                player: player::Player::new(),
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
            let open = std::env::args_os().skip(1).map(PathBuf::from).collect();
            desk.job(&cc.egui_ctx, "Checking tools", move |tx| {
                import_paths(open, &tx);
                let (missing, versions) = setup::check_tools();
                let _ = tx.send(Event::ToolsChecked(missing, versions));
            });
            Ok(Box::new(desk))
        }),
    )
}
