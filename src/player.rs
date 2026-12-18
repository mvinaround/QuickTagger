use super::{egui, media, name, Desk, Event, PathBuf};
use crate::playback::Playback;
use crate::style::{ACCENT, INK, LINE, MUTED, PANEL};
use egui::{vec2, Color32, RichText, TextureHandle};
use lofty::file::TaggedFileExt;
use std::{path::Path, time::Duration};

pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
fn cover(ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
    let file = lofty::read_from_path(path).ok()?;
    let picture = file
        .tags()
        .iter()
        .flat_map(|t| t.pictures())
        .find(|p| p.pic_type() == lofty::picture::PictureType::CoverFront)
        .or_else(|| file.tags().iter().find_map(|t| t.pictures().first()))?;
    let image = image::load_from_memory(picture.data())
        .ok()?
        .thumbnail(400, 400)
        .to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(ctx.load_texture(
        "cover",
        egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
        Default::default(),
    ))
}
#[derive(Default)]
pub struct Player {
    pub path: PathBuf,
    duration: f64,
    position: f64,
    pub playback: Option<Playback>,
    pub volume: f32,
    muted: bool,
    repeat: bool,
    pub dirty: bool,
    art: Option<TextureHandle>,
    frame: Option<TextureHandle>,
    video_open: bool,
    trim_open: bool,
    start: f64,
    end: f64,
    preview: bool,
    scrubbing: Option<f64>,
    title: String,
    artist: String,
    pub error: Option<String>,
}
impl Player {
    pub fn new() -> Self {
        Self {
            volume: 0.8,
            ..Default::default()
        }
    }
    pub fn running(&self) -> bool {
        self.playback.as_ref().is_some_and(|p| !p.sink.is_paused())
    }
    pub fn stop(&mut self) {
        self.playback = None;
        self.position = 0.;
        self.scrubbing = None;
        self.preview = false;
        self.frame = None;
        self.video_open = false;
    }
    pub fn select(&mut self, path: PathBuf) {
        if self.path == path && !self.dirty {
            return;
        }
        let changed = self.path != path;
        self.stop();
        self.path = path;
        self.error = None;
        self.dirty = true;
        self.art = None;
        if changed {
            self.trim_open = false;
        }
        match media::inspect(&self.path) {
            Ok((mut v, duration)) => {
                crate::filename::infer(&self.path, &mut v);
                self.title = v[0].clone();
                self.artist = v[1].clone();
                self.duration = duration.as_secs_f64();
            }
            Err(e) => {
                self.duration = 0.;
                self.title = name(&self.path);
                self.artist.clear();
                self.error = Some(e.to_string());
            }
        }
        self.start = 0.;
        self.end = self.duration;
    }
    fn gain(&self) -> f32 {
        if self.muted {
            0.
        } else {
            self.volume * self.volume
        }
    }
    fn is_video(&self) -> bool {
        self.path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mp4"))
    }
    fn start_at(&mut self, position: f64) {
        self.playback = None;
        self.position = position.max(0.).min(self.duration);
        self.error = None;
        if self.position >= self.duration {
            self.position = 0.;
        }
        let video = self.is_video();
        match Playback::start(&self.path, self.position, self.gain(), video) {
            Ok(session) => {
                self.playback = Some(session);
                self.video_open = video;
                let _ = crate::diagnostics::write(&format!(
                    "Playback at {:.3}s · {}",
                    self.position,
                    self.path.display()
                ));
            }
            Err(e) => self.error = Some(format!("Playback error · {e:#}")),
        }
    }
    pub fn toggle(&mut self) {
        if let Some(p) = &self.playback {
            if p.sink.is_paused() {
                p.sink.play();
            } else {
                p.sink.pause();
            }
        } else {
            self.start_at(self.position);
        }
    }
    fn seek(&mut self, position: f64) {
        let running = self.running();
        self.preview = false;
        self.position = position.clamp(0., self.duration);
        self.frame = None;
        if running && self.position < self.duration {
            self.start_at(self.position);
        } else {
            self.playback = None;
            self.video_open = false;
        }
    }
    fn poll(&mut self, ctx: &egui::Context) {
        if self.dirty {
            self.art = cover(ctx, &self.path);
            self.dirty = false;
        }
        let Some(session) = &mut self.playback else {
            return;
        };
        if session.sink.is_paused() {
            return;
        }
        self.position = session.position().min(self.duration);
        if let Some(image) = session.frame() {
            if let Some(texture) = &mut self.frame {
                texture.set(image, Default::default());
            } else {
                self.frame = Some(ctx.load_texture("video", image, Default::default()));
            }
        }
        ctx.request_repaint_after(Duration::from_millis(if self.is_video() { 30 } else { 70 }));
        let session = self.playback.as_mut().unwrap();
        let ended = session.sink.empty();
        let limit = self.preview && self.position >= self.end;
        if ended || limit {
            if ended && session.failed() {
                self.error = Some(
                    "Audio decoding failed. Check the media file and FFmpeg installation.".into(),
                );
                self.stop();
            } else if self.repeat {
                self.start_at(if self.preview { self.start } else { 0. });
            } else {
                self.stop();
            }
        }
    }
    fn artwork(&self, ui: &mut egui::Ui, size: f32) {
        let (rect, response) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
        if let Some(art) = &self.art {
            egui::Image::new(art).corner_radius(7.).paint_at(ui, rect);
            response.on_hover_ui(|ui| {
                ui.add(egui::Image::new(art).max_size(vec2(225., 225.)));
            });
        } else {
            let p = ui.painter();
            p.rect_filled(rect, 7., crate::style::RAISED);
            for (i, h) in [0.17, 0.37, 0.58, 0.29, 0.46, 0.22, 0.12]
                .iter()
                .enumerate()
            {
                let bar = egui::Rect::from_center_size(
                    rect.center() + vec2((i as f32 - 3.) * size * 0.09, 0.),
                    vec2(size * 0.046, size * h),
                );
                p.rect_filled(bar, 2., ACCENT);
            }
        }
    }
    fn timeline(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let at = self.scrubbing.unwrap_or(self.position);
            ui.label(RichText::new(clock(at)).monospace().small().color(INK));
            let (rect, response) = ui.allocate_exact_size(
                vec2((ui.available_width() - 63.).max(35.), 18.),
                egui::Sense::click_and_drag(),
            );
            let width = rect.width();
            let line = egui::Rect::from_center_size(rect.center(), vec2(width, 4.));
            let duration = self.duration.max(0.001);
            let to_x = |t: f64| line.left() + width * (t / duration).clamp(0., 1.) as f32;
            let p = ui.painter();
            p.rect_filled(line, 2., LINE);
            let x = to_x(at);
            p.rect_filled(
                egui::Rect::from_min_max(line.min, egui::pos2(x, line.bottom())),
                2.,
                crate::style::PINK,
            );
            if self.trim_open {
                for value in [self.start, self.end] {
                    p.vline(
                        to_x(value),
                        rect.y_range(),
                        egui::Stroke::new(2_f32, crate::style::CYAN),
                    );
                }
            }
            p.circle_filled(
                egui::pos2(x, line.center().y),
                if response.hovered() { 6. } else { 4. },
                ACCENT,
            );
            if let Some(pos) = response.interact_pointer_pos() {
                let t = ((pos.x - rect.left()) / width).clamp(0., 1.) as f64 * self.duration;
                if response.dragged() {
                    self.scrubbing = Some(t);
                }
                if response.clicked() || response.drag_stopped() {
                    self.scrubbing = None;
                    self.seek(t);
                }
            }
            if response.drag_stopped() {
                if let Some(t) = self.scrubbing.take() {
                    self.seek(t);
                }
            }
            ui.label(
                RichText::new(clock(self.duration))
                    .monospace()
                    .small()
                    .color(MUTED),
            );
        });
    }
}

impl Desk {
    pub fn stop(&mut self) {
        self.player.stop();
    }
    pub fn toggle_track(&mut self, path: PathBuf) {
        if self.player.path != path {
            self.player.select(path);
        }
        self.player.toggle();
    }
    fn adjacent(&mut self, delta: isize) {
        let paths: Vec<_> = if self.review.is_empty() {
            self.order
                .iter()
                .filter_map(|&i| self.files.get(i))
                .map(|t| t.path.clone())
                .collect()
        } else {
            self.review
                .iter()
                .filter(|r| r.matches(&self.review_search))
                .map(|r| r.path.clone())
                .collect()
        };
        if paths.is_empty() {
            return;
        }
        let index = paths
            .iter()
            .position(|p| p == &self.player.path)
            .map(|i| (i as isize + delta).rem_euclid(paths.len() as isize) as usize)
            .unwrap_or(0);
        let path = paths[index].clone();
        if self.review.is_empty() {
            if let Some(i) = self.files.iter().position(|t| t.path == path) {
                self.focus(i);
            }
        }
        self.player.select(path);
        self.player.start_at(0.);
    }
    pub fn player_bar(&mut self, ctx: &egui::Context) {
        if self.player.path.as_os_str().is_empty() {
            if let Some(i) = self.focus {
                self.player.select(self.files[i].path.clone());
            }
        }
        self.player.poll(ctx);
        if let Some(error) = self.player.error.take() {
            self.record(error);
            self.history_open = true;
        }
        let enabled = self.worker.is_none() && !self.setup_open && self.player.duration > 0.;
        if enabled && !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Space))
        {
            self.player.toggle();
        }
        egui::TopBottomPanel::bottom("transport")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(14, 9)),
            )
            .show(ctx, |ui| {
                let wide = ui.available_width() > 690.;
                ui.horizontal(|ui| {
                    self.player.artwork(ui, if wide { 68. } else { 51. });
                    let info = if wide {
                        (ui.available_width() * 0.28).min(286.)
                    } else {
                        ui.available_width()
                    };
                    ui.allocate_ui_with_layout(
                        vec2(info, 44.),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_max_width(info);
                            let title = if self.player.path.as_os_str().is_empty() {
                                "No track selected"
                            } else {
                                &self.player.title
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(title).strong().size(15.).color(INK),
                                )
                                .truncate(),
                            )
                            .on_hover_text(self.player.path.display().to_string());
                            ui.add(
                                egui::Label::new(RichText::new(&self.player.artist).color(MUTED))
                                    .truncate(),
                            );
                        },
                    );
                    if wide {
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            self.transport(ui, enabled);
                        });
                    }
                });
                if !wide {
                    self.transport(ui, enabled);
                }
            });
        if self.player.video_open {
            egui::Window::new("Video")
                .open(&mut self.player.video_open)
                .default_width(480.)
                .show(ctx, |ui| {
                    if let Some(frame) = &self.player.frame {
                        let width = ui.available_width();
                        ui.add(
                            egui::Image::new(frame)
                                .fit_to_exact_size(vec2(width, width * 9. / 16.)),
                        );
                    } else {
                        ui.spinner();
                    }
                });
        }
        if self.player.trim_open {
            self.trim_panel(ctx);
        }
    }
    fn transport(&mut self, ui: &mut egui::Ui, enabled: bool) {
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 5.;
                if transport_button(ui, "Previous", false) {
                    self.adjacent(-1);
                }
                if transport_button(ui, "Back 10 seconds", false) {
                    self.player.seek(self.player.position - 10.);
                }
                if transport_button(
                    ui,
                    if self.player.running() {
                        "Pause"
                    } else {
                        "Play"
                    },
                    true,
                ) {
                    self.player.toggle();
                }
                if transport_button(ui, "Stop", false) {
                    self.stop();
                }
                if transport_button(ui, "Forward 10 seconds", false) {
                    self.player.seek(self.player.position + 10.);
                }
                if transport_button(ui, "Next", false) {
                    self.adjacent(1);
                }
                ui.toggle_value(&mut self.player.repeat, "Loop");
                if ui
                    .button(if self.player.muted { "Unmute" } else { "Mute" })
                    .clicked()
                {
                    self.player.muted = !self.player.muted;
                }
                ui.spacing_mut().slider_width = 70.;
                if ui
                    .add(egui::Slider::new(&mut self.player.volume, 0.0..=1.).show_value(false))
                    .on_hover_text("Volume")
                    .changed()
                {
                    self.player.muted = false;
                }
                if let Some(p) = &self.player.playback {
                    p.sink.set_volume(self.player.gain());
                }
                if ui.button("Trim…").clicked() {
                    self.player.trim_open = true;
                }
                if self.player.is_video() && ui.button("Video").clicked() {
                    self.player.video_open = true;
                }
            });
            self.player.timeline(ui);
        });
    }
    fn trim_panel(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut export = false;
        egui::Window::new("Trim track")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .default_width(330.)
            .show(ctx, |ui| {
                let p = &mut self.player;
                ui.set_max_width(370.);
                ui.add(egui::Label::new(&p.title).truncate());
                ui.label("Keep the section between these points");
                for (label, value) in [("Start", &mut p.start), ("End", &mut p.end)] {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        ui.add(
                            egui::DragValue::new(value)
                                .speed(0.05)
                                .range(0.0..=p.duration)
                                .fixed_decimals(3)
                                .suffix(" s"),
                        );
                        ui.monospace(clock(*value));
                        if ui.button("Set here").clicked() {
                            *value = p.position;
                        }
                    });
                }
                let valid = p.end > p.start;
                if valid {
                    ui.label(format!("Selection · {:.3} seconds", p.end - p.start));
                } else {
                    ui.colored_label(Color32::LIGHT_RED, "End must be after start");
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Reset").clicked() {
                        p.start = 0.;
                        p.end = p.duration;
                    }
                    if ui
                        .add_enabled(valid, egui::Button::new("Preview"))
                        .clicked()
                    {
                        p.preview = true;
                        p.start_at(p.start);
                    }
                    export = ui
                        .add_enabled(
                            valid && self.worker.is_none(),
                            crate::style::primary("Save trimmed copy…"),
                        )
                        .clicked();
                });
            });
        self.player.trim_open = open;
        if export {
            let source = self.player.path.clone();
            let stem = source.file_stem().unwrap_or_default().to_string_lossy();
            let ext = source.extension().unwrap_or_default().to_string_lossy();
            let target = rfd::FileDialog::new()
                .set_directory(source.parent().unwrap_or(Path::new(".")))
                .set_file_name(format!("{stem} (trimmed).{ext}"))
                .add_filter("Media", &[ext.as_ref()])
                .save_file();
            if let Some(target) = target {
                let (start, end) = (self.player.start, self.player.end);
                self.stop();
                self.player.trim_open = false;
                self.job(ctx, "Exporting trim", move |tx| {
                    let _ = tx.send(Event::Progress(
                        "Exporting trim",
                        0,
                        1,
                        Some(source.clone()),
                    ));
                    match crate::trim::export(&source, &target, start, end)
                        .and_then(|_| media::read(&target))
                    {
                        Ok(fields) => {
                            let _ = tx.send(Event::Imported(target, fields));
                            let _ = tx.send(Event::Flag(source, "Done"));
                        }
                        Err(e) => {
                            let _ = tx.send(Event::Flag(source, "Error"));
                            let _ = tx.send(Event::Log(format!("Trim failed · {e:#}")));
                        }
                    }
                });
            }
        }
    }
}
fn transport_button(ui: &mut egui::Ui, label: &str, primary: bool) -> bool {
    let size = if primary { 33. } else { 26. };
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), egui::Sense::click());
    let painter = ui.painter();
    let center = rect.center();
    let color = if primary { PANEL } else { INK };
    if primary || response.hovered() {
        painter.circle_filled(center, size / 2., if primary { ACCENT } else { LINE });
    }
    let bar = |x: f32, w: f32, h: f32| {
        painter.rect_filled(
            egui::Rect::from_center_size(center + vec2(x, 0.), vec2(w, h)),
            1.,
            color,
        );
    };
    let triangle = |sign: f32| {
        painter.add(egui::Shape::convex_polygon(
            vec![
                center + vec2(-4. * sign, -6.),
                center + vec2(6. * sign, 0.),
                center + vec2(-4. * sign, 6.),
            ],
            color,
            egui::Stroke::NONE,
        ));
    };
    match label {
        "Play" => triangle(1.),
        "Pause" => {
            bar(-3., 3., 12.);
            bar(3., 3., 12.);
        }
        "Stop" => bar(0., 10., 10.),
        "Previous" => {
            triangle(-1.);
            bar(-7., 2., 12.);
        }
        "Next" => {
            triangle(1.);
            bar(7., 2., 12.);
        }
        _ => {
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                if label.starts_with("Back") {
                    "−10"
                } else {
                    "+10"
                },
                egui::FontId::proportional(12.),
                color,
            );
        }
    }
    response.on_hover_text(label).clicked()
}
