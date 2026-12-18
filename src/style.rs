use eframe::egui::{self, vec2, Color32, RichText, Stroke};
// TechSane palette from https://techsane.co.uk/files/css/mvin.css
pub const PINK: Color32 = Color32::from_rgb(255, 31, 86);
pub const CYAN: Color32 = Color32::from_rgb(7, 206, 224);
pub const BASE: Color32 = Color32::from_rgb(16, 0, 24);
pub const PANEL: Color32 = Color32::from_rgb(31, 11, 54);
pub const RAISED: Color32 = Color32::from_rgb(49, 20, 83);
pub const LINE: Color32 = Color32::from_rgb(76, 39, 115);
pub const ACCENT: Color32 = Color32::from_rgb(253, 130, 52);
pub const INK: Color32 = Color32::from_rgb(255, 255, 255);
pub const MUTED: Color32 = Color32::from_rgb(206, 187, 227);
pub const AMBER: Color32 = Color32::from_rgb(255, 176, 91);
pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "bootstrap".into(),
        egui::FontData::from_static(include_bytes!("../assets/bootstrap-icons/controls.ttf"))
            .into(),
    );
    fonts
        .families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap()
        .push("bootstrap".into());
    ctx.set_fonts(fonts);
    let mut v = egui::Visuals::dark();
    v.panel_fill = BASE;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1_f32, LINE);
    v.extreme_bg_color = Color32::from_rgb(10, 0, 17);
    v.faint_bg_color = Color32::from_rgb(37, 14, 69);
    v.selection.bg_fill = Color32::from_rgb(100, 21, 77);
    v.selection.stroke = Stroke::new(1_f32, ACCENT);
    v.widgets.noninteractive.fg_stroke.color = INK;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, LINE);
    v.widgets.inactive.weak_bg_fill = RAISED;
    v.widgets.inactive.bg_fill = RAISED;
    v.widgets.inactive.fg_stroke.color = INK;
    v.widgets.hovered.bg_fill = LINE;
    v.widgets.open.bg_fill = RAISED;
    v.widgets.open.weak_bg_fill = LINE;
    v.widgets.hovered.weak_bg_fill = LINE;
    v.widgets.hovered.bg_stroke = Stroke::new(1_f32, ACCENT);
    v.widgets.active.bg_fill = ACCENT;
    v.widgets.active.weak_bg_fill = Color32::from_rgb(60, 23, 111);
    v.widgets.active.fg_stroke.color = INK;
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.active,
        &mut v.widgets.hovered,
        &mut v.widgets.open,
    ] {
        w.corner_radius = egui::CornerRadius::same(5);
    }
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(7., 6.);
        s.spacing.button_padding = vec2(9., 5.);
        s.spacing.interact_size.y = 23.;
        s.spacing.window_margin = egui::Margin::same(12);
        s.spacing.combo_width = 80.;
        s.text_styles
            .insert(egui::TextStyle::Heading, egui::FontId::proportional(17.));
    });
}
pub fn primary(label: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(label.into()).color(BASE).strong())
        .fill(ACCENT)
        .min_size(vec2(0., 28.))
}
pub fn brand(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(28., 29.), egui::Sense::hover());
    for (index, h) in [8., 18., 25., 13., 19.].iter().enumerate() {
        let bar = egui::Rect::from_center_size(
            r.center() + vec2((index as f32 - 2.) * 5., 0.),
            vec2(3., *h),
        );
        ui.painter()
            .rect_filled(bar, 2., if index < 3 { PINK } else { ACCENT });
    }
    ui.label(RichText::new("QuickTagger").size(19.).strong().color(INK));
}
pub fn badge(ui: &mut egui::Ui, label: &str) {
    let color = match label {
        "Ready" | "Queued" => MUTED,
        "Review" | "Skipped" => AMBER,
        "Error" => Color32::LIGHT_RED,
        "Done" | "Playing" => CYAN,
        _ => Color32::from_rgb(255, 140, 182),
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.;
        let (rect, _) = ui.allocate_exact_size(vec2(6., 6.), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 2.8, color);
        ui.add(egui::Label::new(RichText::new(label).color(color).size(11.5)).truncate())
            .on_hover_text(label);
    });
}
