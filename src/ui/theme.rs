//! Design tokens (docs/ui-rebuild/design.md, "Visual system") and number formatting.
//!
//! Every colour, size and number format the UI uses comes from here, so a design change is an
//! edit to this file only.

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, Style, Visuals};

// ---------------------------------------------------------------------------------------------
// Surfaces: elevation by lightness, no shadows.
// ---------------------------------------------------------------------------------------------
pub const BG_BASE: Color32 = Color32::from_rgb(0x0c, 0x0f, 0x14);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x11, 0x15, 0x1c);
pub const BG_CARD: Color32 = Color32::from_rgb(0x17, 0x1c, 0x25);
pub const BG_RAISED: Color32 = Color32::from_rgb(0x1e, 0x24, 0x30);
pub const BG_POPOVER: Color32 = Color32::from_rgb(0x1e, 0x24, 0x30);
pub const BORDER: Color32 = Color32::from_rgb(0x26, 0x2d, 0x3a);
pub const BORDER_POPOVER: Color32 = Color32::from_rgb(0x34, 0x3d, 0x4d);
pub const CHART_GRID: Color32 = Color32::from_rgb(0x16, 0x1b, 0x23);
/// Hover fill for interactive surfaces.
pub const BG_HOVER: Color32 = mix(BG_RAISED, TEXT, 0.06);
/// Blocked-section scrim: BG_BASE at 80% (premultiplied).
pub const SCRIM: Color32 = Color32::from_rgba_premultiplied(10, 12, 16, 204);

// ---------------------------------------------------------------------------------------------
// Text. All three pass 4.5:1 on BG_CARD.
// ---------------------------------------------------------------------------------------------
pub const TEXT: Color32 = Color32::from_rgb(0xe9, 0xed, 0xf3);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0xa9, 0xb2, 0xc1);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x85, 0x90, 0xa2);
/// Text on a gold or up/down fill.
pub const TEXT_ON_ACCENT: Color32 = Color32::from_rgb(0x12, 0x10, 0x0a);

// ---------------------------------------------------------------------------------------------
// Colour roles. Gold is the only accent; up/down only for direction and P/L (always with a sign
// or an arrow); warning for cautions.
// ---------------------------------------------------------------------------------------------
pub const GOLD: Color32 = Color32::from_rgb(0xe3, 0xb3, 0x41);
pub const UP: Color32 = Color32::from_rgb(0x2e, 0xbd, 0x85);
pub const DOWN: Color32 = Color32::from_rgb(0xf0, 0x61, 0x6d);
pub const WARNING: Color32 = Color32::from_rgb(0xe8, 0xa2, 0x3a);

/// Tinted backgrounds for the roles: the role at 16% over BG_CARD.
const TINT: f32 = 0.16;
pub const GOLD_BG: Color32 = mix(BG_CARD, GOLD, TINT);
pub const UP_BG: Color32 = mix(BG_CARD, UP, TINT);
pub const DOWN_BG: Color32 = mix(BG_CARD, DOWN, TINT);
pub const WARNING_BG: Color32 = mix(BG_CARD, WARNING, TINT);

// Chart series.
pub const EMA20: Color32 = Color32::from_rgb(0x4e, 0xa8, 0xde);
pub const EMA50: Color32 = Color32::from_rgb(0xd9, 0x9a, 0x3e);
/// VWAP keeps the old violet; the design names no colour for it.
pub const VWAP: Color32 = Color32::from_rgb(0xb3, 0x8b, 0xf5);
pub const NEWS_BIG: Color32 = Color32::from_rgb(0xa8, 0x55, 0xf7);
pub const NEWS_MEDIUM: Color32 = Color32::from_rgb(0xfa, 0xcc, 0x15);

/// `a` moved towards `b` by `t` (0..1), opaque.
pub const fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    const fn ch(x: u8, y: u8, t: f32) -> u8 {
        (x as f32 + (y as f32 - x as f32) * t + 0.5) as u8
    }
    Color32::from_rgb(ch(a.r(), b.r(), t), ch(a.g(), b.g(), t), ch(a.b(), b.b(), t))
}

// ---------------------------------------------------------------------------------------------
// Type scale (px). Nothing under 12.
// ---------------------------------------------------------------------------------------------
pub const FONT_SMALL: f32 = 12.0;
pub const FONT_BODY: f32 = 13.0;
pub const FONT_TITLE: f32 = 15.0;
pub const FONT_PRICE: f32 = 22.0;

/// Font families registered by `ui::fonts::install`.
pub const FAMILY_SEMIBOLD: &str = "semibold";
pub const FAMILY_NUMBERS: &str = "numbers";

/// Text in the proportional (Segoe UI) family.
pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Strong text (titles, labels that carry weight) in Segoe UI Semibold.
pub fn font_semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_SEMIBOLD.into()))
}

/// Numbers: a family whose ten digits have equal advance widths, so changing values never
/// jiggle (see `ui::fonts`). egui's `Monospace` family points at the same fonts.
pub fn font_numbers(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_NUMBERS.into()))
}

// ---------------------------------------------------------------------------------------------
// Spacing (4/8 grid), radii, fixed heights.
// ---------------------------------------------------------------------------------------------
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_S: f32 = 8.0;
pub const SPACE_M: f32 = 12.0;
pub const SPACE_L: f32 = 16.0;
pub const CARD_PADDING: i8 = 14;
pub const RADIUS_S: u8 = 6;
pub const RADIUS_M: u8 = 8;
pub const PANEL_HEADER_H: f32 = 40.0;
pub const CONTROL_H: f32 = 28.0;

// Window layout (design "Layout and the fixed-slot rule").
pub const TOP_STRIP_H: f32 = 56.0;
pub const TOOLBAR_H: f32 = 40.0;
pub const ACCOUNT_STRIP_H: f32 = 52.0;
pub const TAB_BAR_H: f32 = PANEL_HEADER_H;
pub const DOCK_DEFAULT_H: f32 = 260.0;
pub const DOCK_MIN_H: f32 = 160.0;
pub const PANEL_DEFAULT_W: f32 = 380.0;
pub const PANEL_MIN_W: f32 = 360.0;
pub const PANEL_MAX_W: f32 = 480.0;

pub fn apply_theme(ctx: &egui::Context) {
    let mut style = Style::default();
    let mut visuals = Visuals::dark();
    visuals.dark_mode = true;
    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_POPOVER;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_POPOVER);
    visuals.window_shadow = egui::Shadow::NONE;
    visuals.popup_shadow = egui::Shadow::NONE;
    visuals.extreme_bg_color = BG_BASE;
    visuals.faint_bg_color = BG_CARD;
    visuals.override_text_color = Some(TEXT);

    let radius = CornerRadius::same(RADIUS_S);
    let w = &mut visuals.widgets;
    w.noninteractive.bg_fill = BG_CARD;
    w.noninteractive.weak_bg_fill = BG_CARD;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_SECONDARY);
    w.noninteractive.corner_radius = radius;

    w.inactive.bg_fill = BG_RAISED;
    w.inactive.weak_bg_fill = BG_RAISED;
    w.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.inactive.corner_radius = radius;

    w.hovered.bg_fill = BG_HOVER;
    w.hovered.weak_bg_fill = BG_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_POPOVER);
    w.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.hovered.corner_radius = radius;

    w.active.bg_fill = mix(BG_RAISED, TEXT, 0.10);
    w.active.weak_bg_fill = mix(BG_RAISED, TEXT, 0.10);
    w.active.bg_stroke = Stroke::new(1.0_f32, GOLD);
    w.active.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.active.corner_radius = radius;

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(0xe3, 0xb3, 0x41, 48);
    visuals.selection.stroke = Stroke::new(1.0_f32, GOLD);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(SPACE_S, 6.0);
    style.spacing.button_padding = egui::vec2(SPACE_S, SPACE_XS);
    style.spacing.window_margin = Margin::same(CARD_PADDING);
    use egui::TextStyle;
    style.text_styles = [
        (TextStyle::Small, font(FONT_SMALL)),
        (TextStyle::Body, font(FONT_BODY)),
        (TextStyle::Button, font(FONT_BODY)),
        (TextStyle::Heading, font_semibold(FONT_TITLE)),
        (TextStyle::Monospace, FontId::new(FONT_BODY, FontFamily::Monospace)),
    ]
    .into();
    ctx.set_style(style);
}

// ---------------------------------------------------------------------------------------------
// Number formatting. Fixed decimals, thousands separators, U+2212 for minus.
// ---------------------------------------------------------------------------------------------

/// The typographic minus sign used for every negative number.
pub const MINUS: char = '\u{2212}';
/// Shown in a slot whose value is unknown.
pub const PLACEHOLDER: &str = "-";

/// `v.abs()` with `dp` decimals and comma thousands separators.
fn grouped_abs(v: f64, dp: usize) -> String {
    let s = format!("{:.*}", dp, v.abs());
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (s.as_str(), None),
    };
    let mut out = String::with_capacity(s.len() + int.len() / 3);
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    out
}

/// True when `v` shows as a negative number at `dp` decimals (-0.001 at 2 dp is not negative).
fn shows_negative(v: f64, dp: usize) -> bool {
    v < 0.0 && format!("{:.*}", dp, v.abs()).bytes().any(|b| (b'1'..=b'9').contains(&b))
}

#[derive(Clone, Copy)]
enum Sign {
    Always,
    NegativeOnly,
}

fn fmt_number(v: f64, dp: usize, sign: Sign, prefix: &str) -> String {
    if !v.is_finite() {
        return PLACEHOLDER.into();
    }
    let lead = match (shows_negative(v, dp), sign) {
        (true, _) => MINUS.to_string(),
        (false, Sign::Always) => "+".into(),
        (false, Sign::NegativeOnly) => String::new(),
    };
    format!("{lead}{prefix}{}", grouped_abs(v, dp))
}

/// A price, 2 dp: `3,773.46`.
pub fn fmt_price(v: f64) -> String {
    fmt_number(v, 2, Sign::NegativeOnly, "")
}

/// An order level (entry, TP, SL), 3 dp as the old app: `3,773.460`.
pub fn fmt_level(v: f64) -> String {
    fmt_number(v, 3, Sign::NegativeOnly, "")
}

/// Money: `$1,234.56`, negative `−$1,234.56`.
pub fn fmt_money(v: f64) -> String {
    fmt_number(v, 2, Sign::NegativeOnly, "$")
}

/// Signed money: `+$1.00` / `−$1.00`; a value that rounds to zero is `+$0.00`.
pub fn fmt_signed_money(v: f64) -> String {
    fmt_number(v, 2, Sign::Always, "$")
}

/// A signed number, 2 dp: `+1.25` / `−1,234.50`.
pub fn fmt_signed(v: f64) -> String {
    fmt_number(v, 2, Sign::Always, "")
}

/// Countdown with seconds precision: `42s`, `3m 05s`, `1h 02m`.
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

/// Splits `total` into whole `big` units and the remainder rounded to `small` units, carrying a
/// remainder that rounds up to a whole `big` unit (1h 59m 40s is `2h`, never `1h 60m`).
fn split_rounded(total: i64, big: i64, small: i64) -> (i64, i64) {
    let mut whole = total / big;
    let mut rest = ((total % big) as f64 / small as f64).round() as i64;
    if rest * small >= big {
        whole += 1;
        rest = 0;
    }
    (whole, rest)
}

/// Short duration, as the old app's history "held": `45s`, `12m`, `1h 5m`, `2d 3h`.
pub fn fmt_duration_short(secs: i64) -> String {
    let s = secs.max(0);
    if s < 60 {
        return format!("{s}s");
    }
    if s < 3600 {
        return format!("{}m", ((s as f64) / 60.0).round() as i64);
    }
    let (big, small, big_unit, small_unit) = if s < 86_400 {
        (3600, 60, "h", "m")
    } else {
        (86_400, 3600, "d", "h")
    };
    let (whole, rest) = split_rounded(s, big, small);
    if rest == 0 {
        format!("{whole}{big_unit}")
    } else {
        format!("{whole}{big_unit} {rest}{small_unit}")
    }
}

/// Age, as the old app's order rows: `5m ago`, `1h 20m ago`, `2d ago` (at least `1m ago`).
pub fn fmt_age(elapsed_secs: i64) -> String {
    let s = elapsed_secs.max(0);
    if s < 3600 {
        let m = (((s as f64) / 60.0).round() as i64).max(1);
        return format!("{m}m ago");
    }
    if s < 86_400 {
        let (h, m) = split_rounded(s, 3600, 60);
        return format!("{h}h {m}m ago");
    }
    format!("{}d ago", s / 86_400)
}

// --- Legacy frame and shape helpers, moved to `ui::widgets` in the next step. ---

pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(RADIUS_M))
        .inner_margin(Margin::same(10))
}

pub fn tinted_frame(fill: Color32, border: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(RADIUS_M))
        .inner_margin(Margin::same(10))
}

pub fn pill(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, fg.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(fg).size(FONT_SMALL).strong());
        });
}

pub fn dot(ui: &mut egui::Ui, color: Color32, radius: f32) -> egui::Response {
    let size = (radius * 2.0 + 2.0).max(8.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
    resp
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_and_level_have_thousands_separators_and_fixed_decimals() {
        assert_eq!(fmt_price(3773.46), "3,773.46");
        assert_eq!(fmt_price(3773.0), "3,773.00");
        assert_eq!(fmt_price(12.5), "12.50");
        assert_eq!(fmt_price(1_234_567.891), "1,234,567.89");
        assert_eq!(fmt_level(3773.46), "3,773.460");
        assert_eq!(fmt_level(3778.6), "3,778.600");
        assert_eq!(fmt_price(f64::NAN), "-");
    }

    #[test]
    fn money_uses_dollar_and_typographic_minus() {
        assert_eq!(fmt_money(1234.56), "$1,234.56");
        assert_eq!(fmt_money(0.0), "$0.00");
        assert_eq!(fmt_money(-1234.56), "\u{2212}$1,234.56");
        assert_eq!(fmt_signed_money(1.0), "+$1.00");
        assert_eq!(fmt_signed_money(-1.0), "\u{2212}$1.00");
        assert_eq!(fmt_signed_money(0.0), "+$0.00");
        assert_eq!(fmt_signed_money(-0.004), "+$0.00");
        assert_eq!(fmt_signed_money(-12345.678), "\u{2212}$12,345.68");
        assert_eq!(fmt_signed(1.25), "+1.25");
        assert_eq!(fmt_signed(-1234.5), "\u{2212}1,234.50");
    }

    #[test]
    fn short_durations_match_the_old_held_format() {
        assert_eq!(fmt_duration_short(45), "45s");
        assert_eq!(fmt_duration_short(12 * 60), "12m");
        assert_eq!(fmt_duration_short(3600 + 5 * 60), "1h 5m");
        assert_eq!(fmt_duration_short(3600), "1h");
        assert_eq!(fmt_duration_short(2 * 86_400 + 3 * 3600), "2d 3h");
        assert_eq!(fmt_duration_short(2 * 86_400), "2d");
        assert_eq!(fmt_duration_short(7180), "2h");
        assert_eq!(fmt_duration_short(-5), "0s");
    }

    #[test]
    fn ages_match_the_old_order_row_format() {
        assert_eq!(fmt_age(10), "1m ago");
        assert_eq!(fmt_age(5 * 60), "5m ago");
        assert_eq!(fmt_age(3600 + 20 * 60), "1h 20m ago");
        assert_eq!(fmt_age(2 * 86_400 + 500), "2d ago");
    }

    #[test]
    fn countdown_keeps_seconds() {
        assert_eq!(fmt_duration(42), "42s");
        assert_eq!(fmt_duration(185), "3m 05s");
        assert_eq!(fmt_duration(3720), "1h 02m");
    }

    #[test]
    fn tints_are_the_role_over_the_card() {
        // 16% of the way from #171c25 to #2ebd85: (27, 54, 52), worked by hand.
        assert_eq!(UP_BG, Color32::from_rgb(27, 54, 52));
    }
}
