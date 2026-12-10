//! The Market tab (design "Right panel tabs", Market): the Outlook on top (F5.1-F5.8), then the
//! market flow and crowd detail, then the Daily summary (Phase 7 Part C). Every paragraph has a
//! fixed box sized for its longest realistic text at the narrowest panel; a longer one is cut,
//! and shows in full on hover.

use crate::digest::DayDigest;
use crate::engine::LiveSnapshot;
use crate::ui::chart::ChartSpan;
use crate::outlook::{SwingEstimate, HORIZONS};
use crate::ui::cockpit::CockpitState;
use crate::ui::theme;
use crate::ui::widgets::{self, slot};
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

pub const HORIZON_H: f32 = 32.0;
const LINE: f32 = 17.0;
const HEAD: f32 = 22.0;
const PAD: f32 = 12.0;
const GAP: f32 = 6.0;
// The Outlook card's boxes, in lines.
const HEADLINE_LINES: f32 = 2.0;
const RANGE_BAR_H: f32 = 46.0;
const RANGE_LINES: f32 = 3.0;
const SWING_LINES: f32 = 3.0;
/// The badge's line and four for "Why: ..." with all three reasons.
const LEAN_LINES: f32 = 5.0;
const NEWS_NOTE_LINES: f32 = 2.0;
/// The watch list's rows (design "Fixed slots in practice": 5) and each row's lines.
const WATCH_ROWS: usize = 5;
const WATCH_ROW_LINES: f32 = 2.0;
const FOOTER_LINES: f32 = 1.0;

/// The Outlook card's fixed height.
pub const OUTLOOK_H: f32 = PAD * 2.0
    + HEADLINE_LINES * 20.0
    + GAP
    + RANGE_BAR_H
    + RANGE_LINES * LINE
    + 3.0 * (HEAD + GAP)
    + SWING_LINES * LINE
    + LEAN_LINES * LINE
    + NEWS_NOTE_LINES * LINE
    + WATCH_ROWS as f32 * WATCH_ROW_LINES * LINE
    + GAP
    + FOOTER_LINES * LINE;
pub const FLOW_H: f32 = 132.0;
/// The Daily summary's slot; its cards grow inside it and it scrolls (design "Fixed slots in
/// practice": expanding rows only inside a fixed outer slot, the digest named).
pub const DIGEST_H: f32 = 620.0;

/// The words on the horizon control (F5.1).
pub fn horizon_label(h: f64) -> &'static str {
    match h as i64 {
        1 => "Next hour",
        12 => "Next 12 hours",
        _ => "Next 4 hours",
    }
}

pub fn render(ui: &mut egui::Ui, snap: &LiveSnapshot, state: &mut CockpitState, span: &mut Option<ChartSpan>, now: i64) {
    let w = ui.available_width();
    ui.spacing_mut().item_spacing.y = theme::SPACE_S;
    slot(ui, "market.horizon", Vec2::new(w, HORIZON_H), |ui| {
        let options: Vec<(i64, &str)> = HORIZONS.iter().map(|h| (*h as i64, horizon_label(*h))).collect();
        let mut pick = state.outlook_hours as i64;
        if widgets::segmented(ui, Vec2::new(ui.available_width(), HORIZON_H), &mut pick, &options) {
            state.outlook_hours = pick as f64;
        }
    });
    let est = match state.outlook_hours as i64 {
        1 => snap.outlook_1h.as_ref(),
        12 => snap.outlook_12h.as_ref(),
        _ => snap.outlook_4h.as_ref(),
    };
    slot(ui, "market.outlook", Vec2::new(w, OUTLOOK_H), |ui| {
        if let Some(ids) = outlook_card(ui, est) {
            state.open_releases = Some(ids);
        }
    });
    slot(ui, "market.flow", Vec2::new(w, FLOW_H), |ui| flow_card(ui, snap));
    slot(ui, "market.digest", Vec2::new(w, DIGEST_H), |ui| {
        if let Some(ids) = digest(ui, &snap.digest, state, span, now, snap.config.timezone_offset_mins) {
            state.open_releases = Some(ids);
        }
    });
}

/// A day card's title (G6.2): "Today", "Yesterday", else "Monday, Dec 7"; `today_start` is the
/// start of today's local day.
pub fn day_title(d: &DayDigest, today_start: i64) -> String {
    match (today_start - d.start_utc).div_euclid(86_400) {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => chrono::NaiveDate::parse_from_str(&d.date, "%Y-%m-%d").map_or_else(|_| d.date.clone(), |dt| dt.format("%A, %b %-d").to_string()),
    }
}

/// The change chip (G6.2): "+$12.40 (+0.33%)", or none without bars.
pub fn change_chip(d: &DayDigest) -> Option<(String, Color32)> {
    d.price.as_ref().map(|p| {
        (format!("{} ({}%)", theme::fmt_signed_money(p.change), theme::fmt_signed(p.change_pct)), if p.change >= 0.0 { theme::UP } else { theme::DOWN })
    })
}

/// The Daily summary: seven day cards, today first; returns the releases a key-news click asked
/// the Release desk to show.
fn digest(ui: &mut egui::Ui, days: &[DayDigest], state: &mut CockpitState, span: &mut Option<ChartSpan>, now: i64, tz: i32) -> Option<Vec<i64>> {
    let rect = ui.max_rect();
    ui.painter().rect(rect, CornerRadius::same(theme::RADIUS_M), theme::BG_CARD, Stroke::new(1.0_f32, theme::BORDER), StrokeKind::Inside);
    let mut picked = None;
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(PAD)));
    inner.shrink_clip_rect(rect);
    let ui = &mut inner;
    ui.label(egui::RichText::new("Daily summary").font(theme::font_semibold(theme::FONT_SMALL)).color(theme::TEXT));
    egui::ScrollArea::vertical().id_salt("digest").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        if days.is_empty() {
            ui.label(egui::RichText::new("Loading summaries...").size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
        }
        let tzs = tz as i64 * 60;
        let today_start = (now + tzs).div_euclid(86_400) * 86_400 - tzs;
        for d in days {
            let label = day_title(d, today_start);
            let day_span = ChartSpan { start: d.start_utc, end: d.start_utc + 86_400, label: label.clone(), live: d.is_today };
            let on = span.as_ref().is_some_and(|s| s.start == day_span.start && s.end == day_span.end);
            ui.horizontal(|ui| {
                let title = ui.add(egui::Label::new(egui::RichText::new(&label).font(theme::font_semibold(theme::FONT_BODY)).color(theme::TEXT)).sense(Sense::click()));
                let mut toggle = title.on_hover_text("Show this day on the chart").clicked();
                if let Some((text, color)) = change_chip(d) {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let chip = egui::Button::new(egui::RichText::new(text).font(theme::font_numbers(theme::FONT_SMALL)).color(color))
                            .fill(if on { theme::BG_RAISED } else { theme::BG_BASE });
                        toggle |= ui.add(chip).on_hover_text("Shade this day on the chart").clicked();
                    });
                }
                if toggle {
                    *span = if on { None } else { Some(day_span.clone()) };
                }
            });
            ui.label(egui::RichText::new(&d.summary).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY));
            if !d.key_releases.is_empty() {
                ui.label(egui::RichText::new("Key news").size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
            }
            for k in &d.key_releases {
                let resp = ui
                    .scope_builder(egui::UiBuilder::new().sense(Sense::click()), |ui| {
                        ui.horizontal_top(|ui| {
                            let chip = if k.importance >= 3 { theme::NEWS_BIG } else { theme::GOLD };
                            ui.label(egui::RichText::new(&k.time_local).font(theme::font_numbers(theme::FONT_SMALL)).color(chip));
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new(&k.text).size(theme::FONT_SMALL).color(theme::TEXT));
                                if !k.also_released.is_empty() {
                                    ui.label(egui::RichText::new(format!("Released together with: {}", k.also_released.join(", "))).size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
                                }
                                if let Some(r) = &k.gold_reaction_text {
                                    let c = match k.gold_reaction {
                                        Some(v) if v > 0.0 => theme::UP,
                                        Some(v) if v < 0.0 => theme::DOWN,
                                        _ => theme::TEXT_MUTED,
                                    };
                                    ui.label(egui::RichText::new(r).size(theme::FONT_SMALL).color(c));
                                }
                            });
                        });
                    })
                    .response;
                if resp.on_hover_text("Show this release in the Release desk").clicked() {
                    picked = Some(k.value_ids.clone());
                }
            }
            if !d.topics.is_empty() {
                ui.label(egui::RichText::new(format!("What the news talked about ({} headlines)", d.headline_count)).size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
                ui.horizontal_wrapped(|ui| {
                    for t in &d.topics {
                        let open = state.digest_topic.as_ref().is_some_and(|(day, topic)| *day == d.date && *topic == t.topic);
                        let chip = egui::Button::new(egui::RichText::new(format!("{} {}", t.topic, t.count)).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY))
                            .fill(if open { theme::BG_RAISED } else { theme::BG_BASE });
                        if ui.add(chip).clicked() {
                            state.digest_topic = if open { None } else { Some((d.date.clone(), t.topic.clone())) };
                        }
                    }
                });
                if let Some(t) = d.topics.iter().find(|t| state.digest_topic.as_ref().is_some_and(|(day, topic)| *day == d.date && *topic == t.topic)) {
                    for e in &t.examples {
                        ui.hyperlink_to(egui::RichText::new(&e.title).size(theme::FONT_SMALL), &e.url);
                    }
                }
            }
            ui.separator();
        }
        ui.label(
            egui::RichText::new("Headline history starts from when the app was first run, so older days show calendar news only.")
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
        );
    });
    picked
}

// ---------------------------------------------------------------------------------------------
// Pure parts
// ---------------------------------------------------------------------------------------------

/// "Why: ..." from the lean paragraph, as the old panel showed it after the badge.
pub fn why_text(explain_lean: &str) -> String {
    match explain_lean.split_once(": ") {
        Some((head, rest)) if head.starts_with("Leaning ") => format!("Why: {rest}"),
        _ => explain_lean.to_string(),
    }
}

/// Where a price sits on the range bar, 0-1: the band padded by a quarter of its width each side,
/// clamped (the old `RangeBar`).
pub fn bar_pos(v: f64, low: f64, high: f64) -> f64 {
    let pad = (high - low) * 0.25;
    let (min, max) = (low - pad, high + pad);
    if max <= min {
        return 0.5;
    }
    ((v - min) / (max - min)).clamp(0.0, 1.0)
}

/// The lean badge's colour.
pub fn lean_color(lean: &str) -> Color32 {
    match lean {
        "slightly up" => theme::UP,
        "slightly down" => theme::DOWN,
        _ => theme::TEXT_MUTED,
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// `text` wrapped in a box of `lines` lines at `y`; cut at the box, and in full on hover when
/// it is cut. Returns the box's bottom.
fn para(ui: &egui::Ui, x: f32, y: f32, w: f32, lines: f32, line_h: f32, text: &str, font: FontId, color: Color32, id: &str) -> f32 {
    let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, lines * line_h));
    let galley = ui.painter().layout(text.to_string(), font, color, w);
    let cut = galley.size().y > rect.height() + 0.5;
    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(rect.min, galley, color);
    if cut {
        ui.interact(rect, ui.id().with(("para", id)), Sense::hover()).on_hover_text(text);
    }
    rect.bottom()
}

fn heading(ui: &egui::Ui, x: f32, y: f32, text: &str) -> f32 {
    ui.painter().text(Pos2::new(x, y + HEAD / 2.0), Align2::LEFT_CENTER, text, theme::font_semibold(theme::FONT_SMALL), theme::TEXT);
    y + HEAD
}

/// Draws the Outlook card; returns the releases a watch-list click asked for.
fn outlook_card(ui: &mut egui::Ui, est: Option<&SwingEstimate>) -> Option<Vec<i64>> {
    let rect = ui.max_rect();
    ui.painter().rect(rect, CornerRadius::same(theme::RADIUS_M), theme::BG_CARD, Stroke::new(1.0_f32, theme::BORDER), StrokeKind::Inside);
    let Some(o) = est else {
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Not enough candle data yet.", theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
        return None;
    };
    let (x, w) = (rect.left() + PAD, rect.width() - 2.0 * PAD);
    let small = theme::font(theme::FONT_SMALL);
    let mut y = rect.top() + PAD;
    y = para(ui, x, y, w, HEADLINE_LINES, 20.0, &o.headline, theme::font_semibold(theme::FONT_BODY), theme::TEXT, "headline") + GAP;

    // The range bar (F5.3): the likely band, "now" above it, low and high under it.
    let bar = Rect::from_min_size(Pos2::new(x, y + 18.0), Vec2::new(w, 8.0));
    let at = |v: f64| bar.left() + bar.width() * bar_pos(v, o.likely_low, o.likely_high) as f32;
    let painter = ui.painter_at(rect);
    painter.rect_filled(bar, CornerRadius::same(4), theme::BG_RAISED);
    painter.rect_filled(Rect::from_x_y_ranges(at(o.likely_low)..=at(o.likely_high), bar.y_range()), CornerRadius::same(4), theme::EMA20.gamma_multiply(0.6));
    let now_x = at(o.price);
    painter.line_segment([Pos2::new(now_x, bar.top() - 4.0), Pos2::new(now_x, bar.bottom() + 4.0)], Stroke::new(2.0_f32, theme::GOLD));
    let now_r = painter.text(Pos2::new(now_x, bar.top() - 6.0), Align2::CENTER_BOTTOM, &format!("now ${}", theme::fmt_price(o.price)), theme::font_numbers(theme::FONT_SMALL), theme::GOLD);
    ui.interact(now_r, ui.id().with("outlook_now"), Sense::hover()).on_hover_text("Price now");
    let nums = theme::font_numbers(theme::FONT_SMALL);
    painter.text(Pos2::new(at(o.likely_low), bar.bottom() + 4.0), Align2::LEFT_TOP, &format!("${}", theme::fmt_price(o.likely_low)), nums.clone(), theme::TEXT_SECONDARY);
    painter.text(Pos2::new(at(o.likely_high), bar.bottom() + 4.0), Align2::RIGHT_TOP, &format!("${}", theme::fmt_price(o.likely_high)), nums, theme::TEXT_SECONDARY);
    y += RANGE_BAR_H;

    y = para(ui, x, y, w, RANGE_LINES, LINE, &o.explain_range, small.clone(), theme::TEXT_SECONDARY, "range") + GAP;
    y = heading(ui, x, y, "How much will it move?");
    y = para(ui, x, y, w, SWING_LINES, LINE, &o.explain_swing, small.clone(), theme::TEXT_SECONDARY, "swing") + GAP;
    y = heading(ui, x, y, "Which way?");
    // The lean badge, then "Why: ..." beside it on the first line.
    let badge_w = 120.0;
    let badge = Rect::from_min_size(Pos2::new(x, y + 1.0), Vec2::new(badge_w, LINE - 2.0));
    widgets::pill_in(&painter, badge, &o.lean.to_uppercase(), lean_color(&o.lean), theme::BG_RAISED);
    let why = why_text(&o.explain_lean);
    y = para(ui, x, y + LINE, w, LEAN_LINES - 1.0, LINE, &why, small.clone(), theme::TEXT_SECONDARY, "lean") + GAP;
    y = heading(ui, x, y, "Scheduled news");
    y = para(ui, x, y, w, NEWS_NOTE_LINES, LINE, &o.events_note, small.clone(), theme::TEXT_SECONDARY, "news_note");
    let mut picked = None;
    for (i, wr) in o.watch.iter().take(WATCH_ROWS).enumerate() {
        let row = Rect::from_min_size(Pos2::new(x, y + i as f32 * WATCH_ROW_LINES * LINE), Vec2::new(w, WATCH_ROW_LINES * LINE));
        let resp = ui.interact(row, ui.id().with(("watch", wr.time_utc)), Sense::click());
        if resp.hovered() {
            painter.rect_filled(row, CornerRadius::same(theme::RADIUS_S), theme::BG_RAISED);
        }
        let chip = Rect::from_min_size(Pos2::new(x, row.top() + 1.0), Vec2::new(44.0, LINE - 2.0));
        let chip_color = if wr.importance >= 3 { theme::NEWS_BIG } else { theme::GOLD };
        widgets::pill_in(&painter, chip, &wr.time_local, chip_color, theme::BG_BASE);
        para(ui, x + 50.0, row.top(), w - 50.0, WATCH_ROW_LINES, LINE, &wr.text, small.clone(), theme::TEXT_SECONDARY, &format!("watch{i}"));
        if resp.on_hover_text("Show this release in the Release desk").clicked() && !wr.value_ids.is_empty() {
            picked = Some(wr.value_ids.clone());
        }
    }
    y += WATCH_ROWS as f32 * WATCH_ROW_LINES * LINE + GAP;
    // Design decision 4: "Not financial advice." dropped, the rest kept.
    para(ui, x, y, w, FOOTER_LINES, LINE, "Based on past price behaviour only.", small, theme::TEXT_MUTED, "footer");
    picked
}

fn flow_card(ui: &mut egui::Ui, snap: &LiveSnapshot) {
    let rect = ui.max_rect();
    ui.painter().rect(rect, CornerRadius::same(theme::RADIUS_M), theme::BG_CARD, Stroke::new(1.0_f32, theme::BORDER), StrokeKind::Inside);
    let painter = ui.painter_at(rect);
    let x = rect.left() + PAD;
    painter.text(Pos2::new(x, rect.top() + 18.0), Align2::LEFT_CENTER, "Market flow and crowd", theme::font_semibold(theme::FONT_SMALL), theme::TEXT);
    let ph = theme::PLACEHOLDER.to_string();
    let flow = snap.flow.as_ref();
    let crowd = snap.retail.as_ref();
    let tone = |buy: f64| if buy >= 56.0 { theme::UP } else if buy <= 44.0 { theme::DOWN } else { theme::TEXT };
    let cells: [(&str, String, Color32, &str); 6] = [
        ("Buying, last 5 min", flow.map_or(ph.clone(), |f| format!("{:.0}%", f.buy_pct)), flow.map_or(theme::TEXT_MUTED, |f| tone(f.buy_pct)), "Share of price ticks that went up in the last 5 minutes."),
        ("Activity", flow.and_then(|f| f.activity).map_or(ph.clone(), |a| format!("{a:.1}\u{d7} usual")), theme::TEXT, "Ticks per minute against the usual rate."),
        ("Moved, 5 min", flow.map_or(ph.clone(), |f| theme::fmt_signed(f.moved)), flow.map_or(theme::TEXT_MUTED, |f| if f.moved >= 0.0 { theme::UP } else { theme::DOWN }), "How far the price moved in the last 5 minutes."),
        ("Crowd long", crowd.map_or(ph.clone(), |c| format!("{:.0}%", c.long_pct)), theme::UP, "Share of retail traders buying gold."),
        ("Crowd short", crowd.map_or(ph.clone(), |c| format!("{:.0}%", c.short_pct)), theme::DOWN, "Share of retail traders selling gold."),
        ("Crowd source", crowd.map_or(ph, |c| c.source.clone()), theme::TEXT_SECONDARY, "Where the crowd figures come from."),
    ];
    let cell_w = (rect.width() - 2.0 * PAD) / 3.0;
    for (i, (label, value, color, tip)) in cells.into_iter().enumerate() {
        let (col, row) = (i % 3, i / 3);
        let r = Rect::from_min_size(Pos2::new(x + col as f32 * cell_w, rect.top() + 38.0 + row as f32 * 44.0), Vec2::new(cell_w - 4.0, 40.0));
        painter.text(Pos2::new(r.left(), r.top() + 4.0), Align2::LEFT_TOP, label, theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
        painter.text(Pos2::new(r.left(), r.bottom() - 4.0), Align2::LEFT_BOTTOM, &value, theme::font_numbers(theme::FONT_SMALL), color);
        ui.interact(r, ui.id().with(("flow", i)), Sense::hover()).on_hover_text(tip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{self, DemoState};

    #[test]
    fn day_cards_are_titled_and_chipped_as_the_old_panel() {
        let snap = demo::snapshot(DemoState::Normal, 1_796_817_600);
        let days = &snap.digest;
        assert_eq!(days.len(), 7);
        let today = days[0].start_utc;
        assert_eq!((day_title(&days[0], today), day_title(&days[1], today)), ("Today".to_string(), "Yesterday".to_string()));
        // 1,796,817,600 is 2026-12-09 12:00 UTC, 19:00 in the demo's UTC+7: two days before is Monday.
        assert_eq!(day_title(&days[2], today), "Monday, Dec 7");
        let mut d = days[0].clone();
        d.price = Some(crate::digest::DayPrice { open: 3760.0, close: 3772.4, high: 3775.0, low: 3758.0, change: 12.4, change_pct: 0.33 });
        assert_eq!(change_chip(&d).unwrap().0, "+$12.40 (+0.33%)");
        d.price = None;
        assert_eq!(change_chip(&d), None);
    }

    #[test]
    fn the_lean_line_and_the_range_bar_follow_the_old_panel() {
        assert_eq!(
            why_text("Leaning slightly up: the last few hours are rising. This is a weak hint, not a forecast; the range above is the more reliable part."),
            "Why: the last few hours are rising. This is a weak hint, not a forecast; the range above is the more reliable part."
        );
        // Band 3,760-3,780 padded by $5 each side: 3,755-3,785. Low at 5/30, now 3,770 halfway.
        assert!((bar_pos(3760.0, 3760.0, 3780.0) - 5.0 / 30.0).abs() < 1e-12);
        assert_eq!(bar_pos(3770.0, 3760.0, 3780.0), 0.5);
        assert_eq!((bar_pos(3700.0, 3760.0, 3780.0), bar_pos(3800.0, 3760.0, 3780.0)), (0.0, 1.0));
        assert_eq!((horizon_label(1.0), horizon_label(4.0), horizon_label(12.0)), ("Next hour", "Next 4 hours", "Next 12 hours"));
    }

    /// Every Outlook text fits its box at the narrowest panel (360 px less the tab's margins),
    /// on the demo's three horizons.
    #[test]
    fn the_outlook_texts_fit_their_boxes_at_the_narrowest_panel() {
        use crate::ui::test_support::Harness;
        let snap = demo::snapshot(DemoState::Normal, 1_796_817_600);
        let w = crate::ui::theme::PANEL_MIN_W - 2.0 * crate::ui::theme::SPACE_M - 2.0 * PAD;
        let mut h = Harness::new(Vec2::new(400.0, 400.0));
        for o in [&snap.outlook_1h, &snap.outlook_4h, &snap.outlook_12h].map(|o| o.as_ref().expect("a demo outlook")) {
            let small = theme::font(theme::FONT_SMALL);
            let checks: Vec<(&str, String, FontId, f32, f32)> = vec![
                ("headline", o.headline.clone(), theme::font_semibold(theme::FONT_BODY), HEADLINE_LINES, 20.0),
                ("range", o.explain_range.clone(), small.clone(), RANGE_LINES, LINE),
                ("swing", o.explain_swing.clone(), small.clone(), SWING_LINES, LINE),
                ("lean", why_text(&o.explain_lean), small.clone(), LEAN_LINES - 1.0, LINE),
                ("news", o.events_note.clone(), small.clone(), NEWS_NOTE_LINES, LINE),
            ];
            // The longest each can be: five-figure prices, three-figure swings, every reason.
            let mut checks = checks;
            checks.extend([
                ("headline, longest", "In 12 hours, gold will most likely be between $10,999.99 and $11,999.99.".to_string(), theme::font_semibold(theme::FONT_BODY), HEADLINE_LINES, 20.0),
                ("swing, longest", "Along the way, expect the price to swing about $188 between its lowest and highest point. Bigger swings of $288 or more happen about 1 in 5 times.".to_string(), small.clone(), SWING_LINES, LINE),
                ("lean, longest", why_text("Leaning no clear direction: the price trend over the last few days is falling, the last few hours are falling, today's headlines lean negative for gold. This is a weak hint, not a forecast; the range above is the more reliable part."), small.clone(), LEAN_LINES - 1.0, LINE),
                ("range, longest", "This range was right about 8 out of 10 times in similar 12-hour periods over the last 60 days. 1 in 10 times the price ended higher, and 1 in 10 times lower.".to_string(), small.clone(), RANGE_LINES, LINE),
                ("news, longest", "Scheduled news in this window can cause sudden jumps, so the range has been widened.".to_string(), small.clone(), NEWS_NOTE_LINES, LINE),
            ]);
            let watch_longest = "US Inflation (consumer prices) at 17:30 usually moves gold about $10 within an hour.";
            h.frame(|ui| {
                let galley = ui.painter().layout(watch_longest.to_string(), small.clone(), Color32::WHITE, w - 50.0);
                assert!(galley.size().y <= WATCH_ROW_LINES * LINE + 0.5, "watch row, longest");
                for (name, text, font, lines, line_h) in &checks {
                    let galley = ui.painter().layout(text.clone(), font.clone(), Color32::WHITE, w);
                    assert!(galley.size().y <= lines * line_h + 0.5, "{name} needs {} px, has {}: {text}", galley.size().y, lines * line_h);
                }
                for wr in &o.watch {
                    let galley = ui.painter().layout(wr.text.clone(), small.clone(), Color32::WHITE, w - 50.0);
                    assert!(galley.size().y <= WATCH_ROW_LINES * LINE + 0.5, "watch row: {}", wr.text);
                }
            });
        }
    }
}
