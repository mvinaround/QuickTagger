use super::{egui, style::*, Desk, Track, FORMATS};
use egui::{vec2, RichText};
use egui_extras::{Column, TableBuilder};
use std::path::{Path, PathBuf};

fn progress_bar(ui: &mut egui::Ui, label: &str, p: u8) {
    ui.add(
        egui::ProgressBar::new(p as f32 / 100.)
            .desired_width(ui.available_width())
            .desired_height(17.)
            .fill(crate::style::LINE)
            .text(format!("{p}%")),
    )
    .on_hover_text(label);
}

fn reveal_file(path: &Path) -> std::io::Result<()> {
    let path = std::path::absolute(path)?;
    if !path.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "File no longer exists",
        ));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut arg = std::ffi::OsString::from("/select,\"");
        arg.push(&path);
        arg.push("\"");
        std::process::Command::new(
            PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into()))
                .join("explorer.exe"),
        )
        .raw_arg(arg)
        .spawn()?;
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg(&path)
        .spawn()?;
    #[cfg(not(any(windows, target_os = "macos")))]
    std::process::Command::new("xdg-open")
        .arg(path.parent().unwrap())
        .spawn()?;
    Ok(())
}

const HEADERS: [&str; 8] = [
    "Status", "Title", "Artist", "Album", "Filename", "Track", "Genre", "Format",
];
impl Track {
    fn column(&self, index: usize) -> &str {
        match index {
            0 => self.status,
            1 if self.fields[0].is_empty() => self
                .path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default(),
            1..=3 => &self.fields[index - 1],
            4 => self
                .path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default(),
            5 => &self.fields[4],
            6 => &self.fields[3],
            _ => self
                .path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default(),
        }
    }
}
impl Desk {
    pub fn flag(&mut self, path: &Path, flag: &'static str) {
        if let Some(track) = self.files.iter_mut().find(|t| t.path == path) {
            if !matches!(track.status, "Error" | "Skipped")
                || matches!(flag, "Queued" | "Error" | "Review")
            {
                track.status = flag;
            }
        }
    }
    pub fn queue(&mut self, paths: &[PathBuf]) {
        for path in paths {
            self.busy.insert(path.clone());
            self.flag(path, "Queued");
        }
    }
    pub fn header(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(14, 9)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    brand(ui);
                    ui.separator();
                    ui.menu_button("\u{e906}  Settings", |ui| {
                        ui.label(RichText::new("Interface scale").color(MUTED));
                        let current = (ctx.zoom_factor() * 100.).round() as u16;
                        for percent in [75, 100, 125, 150, 175, 200] {
                            if ui
                                .selectable_label(current == percent, format!("{percent}%"))
                                .clicked()
                            {
                                ctx.set_zoom_factor(percent as f32 / 100.);
                                if let Err(e) = super::save_scale(percent) {
                                    self.record(format!("Scale error · {e}"));
                                }
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        if ui
                            .add_enabled(
                                self.worker.is_none()
                                    && self.review.is_empty()
                                    && !self.downloads.running(),
                                egui::Button::new("Media tools…"),
                            )
                            .clicked()
                        {
                            self.setup_open = true;
                            self.setup_message.clear();
                            ui.close_menu();
                        }
                        ui.menu_button("Bootstrap Icons licence", |ui| {
                            ui.set_max_width(370.);
                            ui.label(include_str!("../assets/bootstrap-icons/LICENSE"));
                        });
                        if ui.button("Open diagnostic log").clicked() {
                            if let Err(e) = crate::diagnostics::open() {
                                self.record(e.to_string());
                            }
                            ui.close_menu();
                        }
                    });
                    if self.tool_report.updates
                        && ui
                            .add_enabled(
                                self.worker.is_none()
                                    && !self.downloads.running()
                                    && self.review.is_empty(),
                                primary("Tool updates"),
                            )
                            .clicked()
                    {
                        self.setup_open = true;
                        self.setup_message.clear();
                    }
                    if ui.available_width() > 225. && ui.button("\u{e910}  Activity").clicked() {
                        self.history_open = !self.history_open;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let width = ui.available_width().min(230.);
                        ui.allocate_ui_with_layout(
                            vec2(width, 28.),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(width);
                                ui.spacing_mut().item_spacing.y = 4.;
                                let (task, fraction) = if self.worker.is_some() {
                                    let (label, n, total) = self.progress;
                                    if let Some((_, percent)) = &self.encoding {
                                        let value = (*percent as f32) / 100.;
                                        let count = if total > 1 {
                                            format!("  {} / {total}", n + 1)
                                        } else {
                                            String::new()
                                        };
                                        (
                                            format!("{label}{count}   {percent}%"),
                                            (n as f32 + value) / total.max(1) as f32,
                                        )
                                    } else if total > 0 {
                                        (
                                            format!("{label}   {} / {total}", (n + 1).min(total)),
                                            (n as f32 + 0.5) / total as f32,
                                        )
                                    } else {
                                        (
                                            label.into(),
                                            (0.08
                                                + 0.82
                                                    * (1.
                                                        - (-self
                                                            .started
                                                            .unwrap()
                                                            .elapsed()
                                                            .as_secs_f32()
                                                            / 15.)
                                                            .exp()))
                                            .min(0.9),
                                        )
                                    }
                                } else if self.downloads.running() {
                                    self.downloads.progress()
                                } else if self.checks.left() > 0 {
                                    let left = self.checks.left();
                                    let total = self.checks.total;
                                    (
                                        format!("Checking   {} / {total}", total - left + 1),
                                        (total as f32 - left as f32 + 0.5) / total as f32,
                                    )
                                } else if !self.review.is_empty() {
                                    let count =
                                        self.review.iter().filter(|r| r.choice.is_some()).count();
                                    (
                                        format!(
                                            "Review · {count} / {} selected",
                                            self.review.len()
                                        ),
                                        count as f32 / self.review.len() as f32,
                                    )
                                } else {
                                    let issues = self
                                        .files
                                        .iter()
                                        .filter(|t| matches!(t.status, "Error" | "Skipped"))
                                        .count();
                                    if issues > 0 {
                                        (format!("{issues} need attention"), 1.)
                                    } else if self.player.running() {
                                        ("Playing".into(), 1.)
                                    } else if self.files.is_empty() {
                                        ("Ready".into(), 0.)
                                    } else {
                                        (format!("Ready · {} tracks", self.files.len()), 1.)
                                    }
                                };
                                let color = if task.contains("attention") {
                                    AMBER
                                } else {
                                    ACCENT
                                };
                                ui.add(
                                    egui::Label::new(RichText::new(task).size(12.).color(color))
                                        .truncate(),
                                );
                                ui.add(
                                    egui::ProgressBar::new(fraction)
                                        .desired_width(width)
                                        .desired_height(4.)
                                        .fill(color)
                                        .animate(
                                            self.worker.is_some()
                                                || self.checks.left() > 0
                                                || self.downloads.running(),
                                        ),
                                );
                            },
                        );
                    });
                });
            });
        if self.history_open {
            egui::Window::new("Activity")
                .open(&mut self.history_open)
                .default_width(530.)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(320.)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for message in &self.log {
                                ui.label(message);
                            }
                        });
                });
        }
    }
    fn add_folder(&mut self, ctx: &egui::Context) {
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            self.import(ctx, vec![dir]);
        }
    }
    fn clear_tracks(&mut self, checked_only: bool) {
        let focused = self.focus.map(|i| self.files[i].path.clone());
        let mut keep = vec![true; self.files.len()];
        if checked_only {
            for &i in &self.order {
                keep[i] = !self.files[i].checked;
            }
        } else {
            keep.fill(false);
            self.library_search = Default::default();
        }
        let mut flags = keep.into_iter();
        self.files.retain(|_| flags.next().unwrap());
        self.order.clear();
        self.confirm = false;
        self.focus = focused.and_then(|path| self.files.iter().position(|t| t.path == path));
        if self.focus.is_none() {
            self.fields = Default::default();
        }
        if !self.files.iter().any(|t| t.path == self.player.path) {
            let volume = self.player.volume;
            self.player = super::player::Player::new();
            self.player.volume = volume;
        }
    }
    fn library(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, ready: bool) {
        // Keep both scroll areas interactive. Only lock actions that can change the job or its targets.
        ui.horizontal_wrapped(|ui| {
            ui.heading("Library");
            if ui.add_enabled(ready, primary("\u{e903}  Files")).clicked() {
                if let Some(paths) = rfd::FileDialog::new()
                    .add_filter("Media", &FORMATS)
                    .pick_files()
                {
                    self.import(ctx, paths);
                }
            }
            if ui
                .add_enabled(ready, egui::Button::new("\u{e905}  Add folder"))
                .clicked()
            {
                self.add_folder(ctx);
            }
            if ui
                .add_enabled(
                    ready
                        && !self.files.is_empty()
                        && self.checks.left() == 0
                        && self.checks.results.is_empty(),
                    egui::Button::new("\u{e90f}  Clear list"),
                )
                .on_hover_text("Unload all tracks, including hidden rows. Files stay on disk.")
                .clicked()
            {
                self.clear_tracks(false);
            }
            if ui
                .button(if self.hide_panel {
                    "Show tools"
                } else {
                    "Hide tools"
                })
                .clicked()
            {
                self.hide_panel = !self.hide_panel;
            }
        });
        let changed = self
            .library_search
            .show(ui, "Find title, artist, album or file");
        if changed {
            self.confirm = false;
        }
        let mut visible: Vec<_> = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, t)| t.matches(&self.library_search))
            .map(|(i, _)| i)
            .collect();
        if let Some(col) = self.sort {
            visible.sort_by_cached_key(|&i| {
                let s = self.files[i].column(col);
                if col == 5 {
                    format!("{:010}", s.parse::<u32>().unwrap_or_default())
                } else {
                    s.to_lowercase()
                }
            });
            if self.descending {
                visible.reverse();
            }
        }
        self.order = visible;
        let checked = self
            .order
            .iter()
            .filter(|&&i| self.files[i].checked)
            .count();
        let mut remove = false;
        let mut enqueue = false;
        let mut open_review = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} tracks   ·   {checked} checked",
                    self.order.len()
                ))
                .size(12.)
                .color(MUTED),
            );
            for (label, value) in [("All", true), ("None", false)] {
                if ui
                    .add_enabled(!self.setup_open, egui::Button::new(label).small())
                    .clicked()
                {
                    for &i in &self.order {
                        self.files[i].checked = value;
                    }
                    self.confirm = false;
                }
            }
            enqueue = ui.add_enabled(checked > 0 && !self.setup_open, egui::Button::new("Queue checks").small())
                .on_hover_text("Look up missing artists on visible checked tracks. Skip unchanged completed checks.")
                .clicked();
            let count = self.checks.results.len();
            if count > 0 {
                open_review = ui.add_enabled(ready, primary(format!("Review ({count})"))).clicked();
            }
            if self.checks.left() > 0 {
                ui.label(format!("{} pending", self.checks.left()));
            }
            let can_remove = ready && checked > 0 && !self.order.iter().any(|&i| {
                self.files[i].checked && self.checks.contains(&self.files[i].path)
            });
            remove = ui.add_enabled(can_remove, egui::Button::new("Remove checked").small())
                .on_hover_text("Unload checked tracks in this view only. Files stay on disk.")
                .clicked();
        });
        if enqueue {
            self.enqueue(self.selected(), false);
            ctx.request_repaint();
        }
        if open_review {
            self.review = std::mem::take(&mut self.checks.results);
            self.review_search = Default::default();
            self.player.select(self.review[0].path.clone());
            return;
        }
        if remove {
            self.clear_tracks(true);
            ctx.request_repaint();
            return;
        }
        ui.separator();
        let mut reveal = None;
        let mut show_remux = None;
        let mut vegas_copy = None;
        let mut recheck = None;
        let mut selected = None;
        let mut sort = None;
        let mut toggle_all = None;
        let height = ui.available_height();
        let width = ui.available_width();
        egui::ScrollArea::horizontal()
            .id_salt("details")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(width.max(990.));
                ui.set_max_height((height - 10.).max(30.));
                let mut table = TableBuilder::new(ui)
                    .id_salt("tracks")
                    .striped(true)
                    .resizable(true)
                    .sense(egui::Sense::click())
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::exact(21.));
                for w in [94., 172., 128., 138., 194., 56., 86., 65.] {
                    table = table.column(Column::initial(w).at_least(44.).clip(true));
                }
                if changed {
                    table = table.vertical_scroll_offset(0.);
                }
                table
                    .header(25., |mut header| {
                        header.col(|ui| {
                            let mut all = checked > 0 && checked == self.order.len();
                            let mixed = checked > 0 && !all;
                            if ui
                                .add_enabled(
                                    !self.setup_open,
                                    egui::Checkbox::without_text(&mut all).indeterminate(mixed),
                                )
                                .changed()
                            {
                                toggle_all = Some(all);
                            }
                        });
                        for (index, label) in HEADERS.iter().enumerate() {
                            header.col(|ui| {
                                let active = self.sort == Some(index);
                                let (rect, response) = ui.allocate_exact_size(
                                    vec2(ui.available_width(), 22.),
                                    egui::Sense::click(),
                                );
                                let color = if active || response.hovered() {
                                    ACCENT
                                } else {
                                    MUTED
                                };
                                let label_rect = rect.shrink2(vec2(2., 0.));
                                let mut clip = label_rect;
                                if active {
                                    clip.max.x -= 14.;
                                    let center =
                                        egui::pos2(label_rect.right() - 6., label_rect.center().y);
                                    ui.painter().text(
                                        center,
                                        egui::Align2::CENTER_CENTER,
                                        if self.descending {
                                            "\u{e900}"
                                        } else {
                                            "\u{e901}"
                                        },
                                        egui::FontId::proportional(11.),
                                        color,
                                    );
                                }
                                ui.painter()
                                    .with_clip_rect(ui.clip_rect().intersect(clip))
                                    .text(
                                        label_rect.left_center(),
                                        egui::Align2::LEFT_CENTER,
                                        *label,
                                        egui::FontId::proportional(12.),
                                        color,
                                    );
                                if response
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    sort = Some(index);
                                }
                            });
                        }
                    })
                    .body(|body| {
                        let rows=self.order.len()+self.downloads.rows.len()+self.downloads.failed.len();
                        body.rows(29., rows, |mut row| {
                            if row.index()>=self.order.len(){
                                let n=row.index()-self.order.len();
                                let d=self.downloads.rows.get(n).unwrap_or_else(||&self.downloads.failed[n-self.downloads.rows.len()]);
                                row.col(|_|{});
                                row.col(|ui|{
                                    if let Some((action,value))=d.status.split_once(' '){
                                        if let Ok(p)=value.trim_end_matches('%').parse::<u8>(){progress_bar(ui,action,p);return;}
                                    }
                                    badge(ui,&d.status)
                                });
                                for value in [d.title.as_str(),"",d.album.as_str(),"","","",d.fmt]{
                                    row.col(|ui|{ui.add(egui::Label::new(value).selectable(false).truncate()).on_hover_text(value);});
                                }
                                return;
                            }
                            let index = self.order[row.index()];
                            let t = &mut self.files[index];
                            row.set_selected(self.focus == Some(index));
                            let mut check_clicked = false;
                            row.col(|ui| {
                                check_clicked = ui
                                    .add_enabled(
                                        !self.setup_open,
                                        egui::Checkbox::without_text(&mut t.checked),
                                    )
                                    .changed();
                            });
                            row.col(|ui| {
                                if let Some((_,p))=self.encoding.as_ref().filter(|(path,_)|*path==t.path){
                                    progress_bar(ui,t.status,*p);return;
                                }
                                badge(
                                    ui,
                                    if self.player.path == t.path && self.player.running() {
                                        "Playing"
                                    } else {
                                        t.status
                                    },
                                )
                            });
                            for col in 1..HEADERS.len() {
                                row.col(|ui| {
                                    let value = t.column(col);
                                    let text = if value.is_empty() { "—" } else { value };
                                    let color = if col == 1 { INK } else { MUTED };
                                    ui.add(
                                        egui::Label::new(RichText::new(text).color(color))
                                            .selectable(false)
                                            .truncate(),
                                    )
                                    .on_hover_text(
                                        if col == 4 {
                                            t.path.display().to_string()
                                        } else {
                                            text.to_owned()
                                        },
                                    );
                                });
                            }
                            let response = row.response();
                            let selectable = !self.setup_open && !self.busy.contains(&t.path);
                            if selectable && response.hovered() {
                                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if !self.setup_open {
                                response.context_menu(|ui| {
                                    ui.weak(t.column(4));
                                    if ui.button("Open in folder").clicked(){
                                        reveal=Some(t.path.clone());
                                        ui.close_menu();
                                    }
                                    if ui.add_enabled(selectable,egui::Button::new("Remux…")).clicked(){
                                        show_remux=Some(index);
                                        ui.close_menu();
                                    }
                                    let available = selectable && !self.checks.contains(&t.path);
                                    if t.path.extension().is_some_and(|e|e.eq_ignore_ascii_case("mp4")) && ui.add_enabled(ready && available,egui::Button::new("Export VEGAS copy…")).on_hover_text("Save a new H.264 MP4 with AAC audio. Only the primary video and audio streams are included.").clicked(){
                                        vegas_copy=Some(t.path.clone());
                                        ui.close_menu();
                                    }
                                    if ui.add_enabled(available, egui::Button::new("Force recheck"))
                                        .on_hover_text("Queue a fresh artist lookup even if already checked. Review before saving.")
                                        .clicked()
                                    {
                                        recheck = Some(t.path.clone());
                                        ui.close_menu();
                                    }
                                });
                            }
                            if check_clicked {
                                self.confirm = false;
                            } else if selectable && response.clicked() {
                                selected = Some((index, response.double_clicked()));
                            }
                        });
                    });
            });
        if let Some(path) = reveal {
            if let Err(e) = reveal_file(&path) {
                self.record(format!("Cannot show {} in folder: {e}", path.display()));
                self.history_open = true;
            }
        }
        if let Some(index) = show_remux {
            if self.focus != Some(index) {
                self.focus(index);
            }
            self.page = super::Page::Remux;
            self.hide_panel = false;
        }
        if let Some(path) = vegas_copy {
            self.vegas_copy(ctx, path);
        }
        if let Some(path) = recheck {
            self.enqueue(vec![path], true);
            ctx.request_repaint();
        }
        if let Some(all) = toggle_all {
            for &i in &self.order {
                self.files[i].checked = all;
            }
            self.confirm = false;
        }
        if let Some(col) = sort {
            self.descending = self.sort == Some(col) && !self.descending;
            self.sort = Some(col);
        }
        if let Some((index, play)) = selected {
            self.focus(index);
            if play {
                self.toggle_track(self.files[index].path.clone());
            }
        }
        if self.order.is_empty()
            && self.downloads.rows.is_empty()
            && self.downloads.failed.is_empty()
            && height > 110.
        {
            let center = ui.max_rect().center() + vec2(0., 35.);
            let label = if self.files.is_empty() {
                "Add files or a folder to start"
            } else {
                "No matching tracks"
            };
            ui.painter().text(
                center,
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(14.),
                MUTED,
            );
        }
    }
    pub fn workspace(&mut self, ctx: &egui::Context, ready: bool) {
        if self.review.is_empty() && !self.hide_panel {
            let max = (ctx.screen_rect().width() * 0.45).max(180.);
            egui::SidePanel::right("tools")
                .width_range(176.0..=max)
                .default_width(298.)
                .frame(egui::Frame::new().fill(PANEL).inner_margin(12))
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("workspace")
                        .show(ui, |ui| {
                            ui.add_enabled_ui(ready, |ui| self.panel(ui, ctx));
                        });
                });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BASE).inner_margin(13))
            .show(ctx, |ui| {
                if self.review.is_empty() {
                    self.library(ui, ctx, ready && self.worker.is_none());
                } else {
                    self.artist_review(ui, ctx);
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clearing_respects_filter_and_remaps_editor() {
        let mut app = Desk::default();
        for path in ["one", "two", "three"] {
            app.files.push(Track {
                path: path.into(),
                checked: true,
                fields: Default::default(),
                status: "Ready",
            });
        }
        app.order = vec![1];
        app.focus = Some(2);
        app.fields[0] = "draft".into();
        app.clear_tracks(true);
        assert_eq!(app.focus, Some(1));
        assert_eq!(app.fields[0], "draft");
        assert_eq!(app.files[0].path, Path::new("one"));
        app.clear_tracks(false);
        assert!(app.files.is_empty() && app.focus.is_none() && app.fields[0].is_empty());
    }

    #[test]
    fn clicking_details_text_focuses_track_without_checking_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.wav");
        assert!(crate::media::command("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "anullsrc=d=1"])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        for label in [
            "Example title",
            "Example artist",
            "Example album",
            "sample.wav",
            "Ready",
            "Rock",
            "wav",
        ] {
            let mut app = Desk {
                hide_panel: true,
                ..Default::default()
            };
            app.files.push(Track {
                path: path.clone(),
                checked: false,
                fields: [
                    "Example title",
                    "Example artist",
                    "Example album",
                    "Rock",
                    "1",
                ]
                .map(String::from),
                status: "Ready",
            });
            let ctx = egui::Context::default();
            let frame = |app: &mut Desk, events| {
                ctx.run(
                    egui::RawInput {
                        events,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(1400., 600.),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.workspace(ctx, true),
                )
            };
            frame(&mut app, vec![]);
            let output = frame(&mut app, vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + vec2(5., 6.)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {label}"));
            for pressed in [true, false] {
                frame(
                    &mut app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
            assert_eq!(app.focus, Some(0), "clicked {label}");
            assert_eq!(app.player.path, path);
            assert!(!app.files[0].checked);
            for pressed in [true, false] {
                frame(
                    &mut app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Secondary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
            let menu = frame(&mut app, vec![]);
            for item in ["Open in folder", "Remux…"] {
                assert!(
                    menu.shapes
                        .iter()
                        .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()==item)),
                    "Missing {item}"
                );
            }
            assert!(
                menu.shapes.iter().any(
                    |s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Force recheck")
                ),
                "no menu on {label}"
            );
        }
    }

    #[test]
    fn wheel_scrolls_details_during_a_job() {
        let ctx = egui::Context::default();
        let mut app = Desk {
            hide_panel: true,
            worker: Some(std::sync::mpsc::channel().1),
            ..Default::default()
        };
        for n in 0..100 {
            let mut fields: crate::media::Fields = Default::default();
            fields[0] = format!("Title {n}");
            app.files.push(Track {
                path: format!("file{n}.wav").into(),
                checked: true,
                fields,
                status: "Queued",
            });
        }
        let mut frame = |delta: f32| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(900., 480.),
                )),
                events: vec![
                    egui::Event::PointerMoved(egui::pos2(320., 300.)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(0., delta),
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| app.workspace(ctx, false));
            output
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Text(t) if t.galley.text().starts_with("Title ") => {
                        Some(t.galley.text().to_owned())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        frame(0.);
        let before = frame(0.);
        assert!(before.iter().any(|s| s == "Title 0"), "{before:?}");
        frame(-800.);
        for _ in 0..15 {
            frame(0.);
        }
        let after = frame(0.);
        assert!(
            !after.is_empty() && !after.iter().any(|s| s == "Title 0"),
            "{after:?}"
        );
        assert!(app.files.iter().all(|t| t.checked));
    }
}
