use egui::{Color32, CornerRadius, Margin, Stroke, Style, Visuals};

pub const BG_VOID: Color32 = Color32::from_rgb(8, 10, 15);
pub const BG_PANEL: Color32 = Color32::from_rgb(13, 17, 25);
pub const BG_CARD: Color32 = Color32::from_rgb(19, 24, 36);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(26, 33, 48);
pub const BORDER: Color32 = Color32::from_rgb(36, 46, 66);

pub const TEXT_BRIGHT: Color32 = Color32::from_rgb(241, 245, 249);
pub const TEXT_BODY: Color32 = Color32::from_rgb(203, 213, 225);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(132, 146, 168);

pub const GOLD: Color32 = Color32::from_rgb(245, 196, 81);
pub const GOLD_DIM: Color32 = Color32::from_rgb(180, 140, 52);
pub const GREEN: Color32 = Color32::from_rgb(34, 197, 94);
pub const GREEN_SOFT: Color32 = Color32::from_rgb(74, 222, 128);
pub const GREEN_BG: Color32 = Color32::from_rgb(14, 46, 28);
pub const RED: Color32 = Color32::from_rgb(239, 68, 68);
pub const RED_SOFT: Color32 = Color32::from_rgb(251, 113, 133);
pub const RED_BG: Color32 = Color32::from_rgb(56, 18, 24);
pub const AMBER: Color32 = Color32::from_rgb(245, 158, 11);
pub const AMBER_BG: Color32 = Color32::from_rgb(56, 38, 12);
pub const SKY: Color32 = Color32::from_rgb(56, 189, 248);
pub const VIOLET: Color32 = Color32::from_rgb(192, 132, 252);

pub fn apply_theme(ctx: &egui::Context) {
    let mut style = Style::default();
    let mut visuals = Visuals::dark();
    visuals.dark_mode = true;
    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_CARD;
    visuals.extreme_bg_color = BG_VOID;
    visuals.faint_bg_color = BG_CARD;
    visuals.override_text_color = Some(TEXT_BODY);

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.weak_bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_BODY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_BRIGHT);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(34, 43, 64);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, GOLD_DIM);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_BRIGHT);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = Color32::from_rgb(44, 56, 82);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, GOLD);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_BRIGHT);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(245, 196, 81, 48);
    visuals.selection.stroke = Stroke::new(1.0_f32, GOLD);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(6.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.window_margin = Margin::same(10);
    ctx.set_style(style);
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
}

pub fn tinted_frame(fill: Color32, border: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
}

pub fn fmt_signed(v: f64) -> String {
    if v >= 0.0 {
        format!("+${:.2}", v)
    } else {
        format!("-${:.2}", v.abs())
    }
}

pub fn fmt_money(v: f64) -> String {
    if v >= 0.0 {
        format!("${:.2}", v)
    } else {
        format!("-${:.2}", v.abs())
    }
}

pub fn fmt_duration(secs: i64) -> String {
    let s = secs.max(0);
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m {:02}s", s / 60, s % 60)
    } else {
        format!("{}h {:02}m", s / 3600, (s % 3600) / 60)
    }
}

pub fn pill(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, fg.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(fg).size(11.0).strong());
        });
}

/// Crisp GPU-painted circle dot (never relies on Unicode font glyph coverage).
pub fn dot(ui: &mut egui::Ui, color: Color32, radius: f32) -> egui::Response {
    let size = (radius * 2.0 + 2.0).max(8.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
    resp
}

/// Crisp GPU-painted gold diamond emblem for the Aurum brand mark.
pub fn diamond(ui: &mut egui::Ui, color: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let c = rect.center();
    let r = size * 0.45;
    let pts = vec![
        egui::pos2(c.x, c.y - r),
        egui::pos2(c.x + r, c.y),
        egui::pos2(c.x, c.y + r),
        egui::pos2(c.x - r, c.y),
    ];
    ui.painter().add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}
