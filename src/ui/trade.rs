//! The Trade tab (design "Right panel tabs", Trade): the setup radar (112 px, room for three
//! caution lines), the guard's status line (one line; soft warnings take turns in it), the order
//! ticket, the book tiles (D3.15-D3.16) and the Today card (target, ceiling and loss-limit bars).
//! Every part is a fixed slot: nothing moves or resizes with the data.

use crate::discipline::{GuardSnapshot, GuardStateKind};
use crate::engine::{Engine, LiveSnapshot};
use crate::indicators::{RadarAlert, SetupRadar, TrendDir};
use crate::model::{AccountTrade, Price};
use crate::ui::account::{live_account, margin_tone, tile_edge, TILE_NEUTRAL};
use crate::ui::chart::overlays::order_lines::is_position;
use crate::ui::cockpit::CockpitState;
use crate::ui::theme;
use crate::ui::widgets::{self, slot};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::sync::Arc;

/// Room for the alert ring and, beside it, the header, the headline, the trend chips and the
/// usual-range row; under them, across the card, two caution lines.
pub const RADAR_H: f32 = 128.0;
/// The most caution lines the radar shows; more go on its hover. Two since the usual-range row
/// took the third's place (Mulla agreed, 2026-12-11).
pub const RADAR_CAUTIONS: usize = 2;
pub const STATUS_H: f32 = 28.0;
pub const TILE_H: f32 = 42.0;
pub const TODAY_H: f32 = 116.0;

pub fn render(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState, now: i64) {
    let w = ui.available_width();
    ui.spacing_mut().item_spacing.y = theme::SPACE_S;
    slot(ui, "trade.radar", Vec2::new(w, RADAR_H), |ui| {
        radar_card(ui, snap.radar.as_ref());
    });
    slot(ui, "trade.status", Vec2::new(w, STATUS_H), |ui| status_line(ui, snap.guard.as_ref(), now));
    slot(ui, "trade.ticket", Vec2::new(w, crate::ui::ticket::TICKET_H), |ui| {
        crate::ui::ticket::render(ui, engine, snap, state);
    });
    let tiles = book_tiles(snap);
    let rows = tiles.len().div_ceil(TILES_PER_ROW);
    let tiles_h = rows as f32 * TILE_H + (rows.saturating_sub(1)) as f32 * 4.0;
    slot(ui, "trade.tiles", Vec2::new(w, tiles_h), |ui| draw_tiles(ui, &tiles));
    slot(ui, "trade.today", Vec2::new(w, TODAY_H), |ui| today_card(ui, snap.guard.as_ref()));
}

// ---------------------------------------------------------------------------------------------
// Radar
// ---------------------------------------------------------------------------------------------

/// The cautions the radar shows, and how many more there are: all of them up to three lines; past
/// that, two and a "+N more" line, so the card never needs a fourth.
pub fn shown_cautions(cautions: &[String]) -> (&[String], usize) {
    let n = if cautions.len() > RADAR_CAUTIONS { RADAR_CAUTIONS - 1 } else { cautions.len() };
    (&cautions[..n], cautions.len() - n)
}

/// Draws the radar card ("A · Status disc", Mulla's pick, 2026-12-11); returns how far its content
/// runs past the card's padding (at most 0 when it fits).
fn radar_card(ui: &mut egui::Ui, radar: Option<&SetupRadar>) -> f32 {
    let rect = ui.max_rect();
    let Some(radar) = radar else {
        ui.painter().rect(rect, CornerRadius::same(theme::RADIUS_M), theme::BG_CARD, Stroke::new(1.0_f32, theme::BORDER), StrokeKind::Inside);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Setup radar: waiting for candles", theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
        return 0.0;
    };
    // The tint says how the conditions read; the radar names no side to trade.
    let (accent, bg, word) = match radar.alert {
        RadarAlert::Clear => (theme::TEXT_MUTED, theme::BG_CARD, "Clear"),
        RadarAlert::Caution => (theme::WARNING, theme::WARNING_BG, "Caution"),
        RadarAlert::Danger => (theme::DOWN, theme::DOWN_BG, "Danger"),
    };
    ui.painter().rect(rect, CornerRadius::same(theme::RADIUS_M), bg, Stroke::new(1.0_f32, accent.gamma_multiply(0.55)), StrokeKind::Inside);
    let painter = ui.painter_at(rect);

    // The alert as a ring with its sign, and its word under it, at the left.
    let c = Pos2::new(rect.left() + 12.0 + RING_R + 2.0, rect.top() + 8.0 + RING_R + 4.0);
    painter.circle_stroke(c, RING_R, Stroke::new(RING_W, accent));
    let s = Stroke::new(2.2_f32, accent);
    let v = Vec2::new;
    match radar.alert {
        RadarAlert::Clear => {
            painter.line_segment([c + v(-6.0, 0.5), c + v(-1.5, 5.0)], s);
            painter.line_segment([c + v(-1.5, 5.0), c + v(6.5, -5.0)], s);
        }
        RadarAlert::Caution => {
            painter.line_segment([c + v(0.0, -7.0), c + v(0.0, 2.5)], s);
            painter.circle_filled(c + v(0.0, 6.5), 1.6, accent);
        }
        RadarAlert::Danger => {
            painter.line_segment([c + v(-5.5, -5.5), c + v(5.5, 5.5)], s);
            painter.line_segment([c + v(-5.5, 5.5), c + v(5.5, -5.5)], s);
        }
    }
    painter.text(Pos2::new(c.x, c.y + RING_R + 10.0), Align2::CENTER_CENTER, word, theme::font(10.0), accent);

    // Beside it: the header with the session, the headline, the trend chips with RSI and ATR,
    // and the usual range.
    let x = c.x + RING_R + 14.0;
    let right = rect.right() - 12.0;
    let mut y = rect.top() + 8.0;
    let head_l = painter.text(Pos2::new(x, y), Align2::LEFT_TOP, "Setup radar", theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
    one_line(ui, &painter, Rect::from_min_max(Pos2::new(head_l.right() + 10.0, y), Pos2::new(right, y + 14.0)), &radar.session.label, theme::font(theme::FONT_SMALL), theme::TEXT_MUTED, Align2::RIGHT_TOP, "radar_session");
    y += 16.0;
    let head_color = if radar.alert == RadarAlert::Danger { theme::DOWN } else { theme::TEXT };
    one_line(ui, &painter, Rect::from_min_max(Pos2::new(x, y), Pos2::new(right, y + 17.0)), &radar.headline, theme::font(theme::FONT_BODY), head_color, Align2::LEFT_TOP, "radar_head");
    y += 20.0;

    // The trends as small chips outlined in their direction's colour, then RSI and ATR at the right.
    let chip_font = theme::font_numbers(theme::FONT_SMALL - 1.0);
    let mut cx = x;
    for tf in &radar.mtf {
        let col = match tf.dir {
            TrendDir::Up => theme::UP,
            TrendDir::Down => theme::DOWN,
            TrendDir::Flat => theme::TEXT_MUTED,
        };
        let lbl = match tf.tf.as_str() {
            "M1" => "1m",
            "M5" => "5m",
            "M15" => "15m",
            "H1" => "1h",
            "H4" => "4h",
            x => x,
        };
        let g = painter.layout_no_wrap(lbl.to_string(), chip_font.clone(), col);
        let chip = Rect::from_min_size(Pos2::new(cx, y), Vec2::new(g.size().x + 15.0, 15.0));
        painter.rect_stroke(chip, CornerRadius::same(4), Stroke::new(1.0_f32, col), StrokeKind::Inside);
        painter.galley(Pos2::new(chip.left() + 3.0, chip.center().y - g.size().y / 2.0), g, col);
        let m = Pos2::new(chip.right() - 6.0, chip.center().y);
        match tf.dir {
            TrendDir::Up => widgets::triangle(&painter, m, true, col),
            TrendDir::Down => widgets::triangle(&painter, m, false, col),
            TrendDir::Flat => {
                painter.line_segment([m - Vec2::new(3.0, 0.0), m + Vec2::new(3.0, 0.0)], Stroke::new(1.5_f32, col));
            }
        }
        cx = chip.right() + 3.0;
    }
    let mut rx = right;
    let mut extra: Vec<(String, Color32)> = Vec::new();
    if let Some(st) = radar.stretch_atr {
        extra.push((format!("ATR {st:+.1}\u{d7}"), if st.abs() >= 1.5 { theme::WARNING } else { theme::TEXT_MUTED }));
    }
    if let Some(rsi) = radar.mtf.first().and_then(|m| m.rsi14) {
        extra.push((format!("RSI {rsi:.0}"), if rsi >= 70.0 { theme::DOWN } else if rsi <= 30.0 { theme::UP } else { theme::TEXT_MUTED }));
    }
    for (text, col) in extra {
        let r = painter.text(Pos2::new(rx, y + 7.5), Align2::RIGHT_CENTER, text, theme::font_numbers(theme::FONT_SMALL - 1.0), col);
        rx = r.left() - 6.0;
    }
    // RSI and ATR must not run into the chips (the fit test measures it at the narrowest panel).
    let squeeze = cx - (rx + 6.0);
    y += 19.0;

    // How far gold usually travels from here (`indicators::expected_ranges`).
    if let (Some(r15), Some(r1h)) = (radar.expected_range_15m, radar.expected_range_1h) {
        let text = format!("Usual range: next 15m ~${r15:.2} \u{b7} next hour ~${r1h:.2}");
        one_line(ui, &painter, Rect::from_min_max(Pos2::new(x, y), Pos2::new(right, y + 14.0)), &text, theme::font(theme::FONT_SMALL), theme::TEXT_SECONDARY, Align2::LEFT_TOP, "radar_range");
    }

    // The cautions across the whole card, under the ring, each after a painted warning sign.
    let x0 = rect.left() + 12.0;
    let mut y = rect.top() + 8.0 + 2.0 * RING_R + 29.0;
    let (shown, more) = shown_cautions(&radar.cautions);
    for text in shown {
        let line = Rect::from_min_max(Pos2::new(x0, y), Pos2::new(right, y + 15.0));
        let m = Pos2::new(x0 + 5.0, line.center().y);
        painter.add(egui::Shape::convex_polygon(vec![m + Vec2::new(0.0, -5.0), m + Vec2::new(5.0, 4.0), m + Vec2::new(-5.0, 4.0)], theme::WARNING, Stroke::NONE));
        one_line(ui, &painter, Rect::from_min_max(Pos2::new(x0 + 16.0, y), Pos2::new(right, y + 15.0)), text, theme::font(theme::FONT_SMALL), theme::WARNING, Align2::LEFT_TOP, text);
        y += 16.0;
    }
    if more > 0 {
        let line = painter.text(Pos2::new(x0, y), Align2::LEFT_TOP, format!("+{more} more cautions"), theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
        ui.interact(line, ui.id().with("radar_more"), Sense::hover()).on_hover_text(radar.cautions.join("\n"));
        y += 16.0;
    }
    // How far the content runs past the card's padding, or RSI and ATR into the chips (at most
    // 0 when it fits).
    (y - (rect.bottom() - 6.0)).max(squeeze)
}

/// The alert ring's radius and line width.
const RING_R: f32 = 20.0;
const RING_W: f32 = 4.0;

/// `text` on one line in `rect`, cut with "…" when it is too long, the whole of it on hover.
#[allow(clippy::too_many_arguments)]
fn one_line(ui: &egui::Ui, painter: &egui::Painter, rect: Rect, text: &str, font: egui::FontId, color: Color32, align: Align2, id: &str) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap.max_width = rect.width().max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.overflow_character = Some('\u{2026}');
    let g = painter.layout_job(job);
    let at = if align == Align2::RIGHT_TOP { Pos2::new(rect.right() - g.size().x, rect.top()) } else { rect.min };
    let r = Rect::from_min_size(at, g.size());
    painter.galley(at, g, color);
    ui.interact(r, ui.id().with(("one_line", id)), Sense::hover()).on_hover_text(text);
}

// ---------------------------------------------------------------------------------------------
// Guard status line
// ---------------------------------------------------------------------------------------------

/// The sign before the status line's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusIcon {
    Shield,
    Warning,
    None,
}

/// What the status line shows ("Timer", Mulla's pick, 2026-12-11): the edge and sign colour, the
/// words, a figure at the right, and a bar along the bottom that runs down (0-1) through a
/// cooldown or a warning's turn.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusView {
    pub edge: Color32,
    pub icon: StatusIcon,
    pub text: String,
    pub text_color: Color32,
    pub right: Option<(String, Color32)>,
    pub bar: Option<f32>,
}

/// How long each soft warning holds the line.
const WARNING_TURN_SECS: i64 = 5;

pub fn status_view(g: Option<&GuardSnapshot>, now: i64) -> StatusView {
    let Some(g) = g else {
        return StatusView {
            edge: theme::BORDER_POPOVER,
            icon: StatusIcon::None,
            text: "Iron Guard: waiting for the account".into(),
            text_color: theme::TEXT_MUTED,
            right: None,
            bar: None,
        };
    };
    // Soft warnings only while trading is open; Locked and Cooldown have the overlay's reason.
    if g.can_trade && !g.warnings.is_empty() {
        let n = g.warnings.len();
        let i = (now.div_euclid(WARNING_TURN_SECS) as usize) % n;
        let (right, bar) = if n > 1 {
            let left = WARNING_TURN_SECS - now.rem_euclid(WARNING_TURN_SECS);
            (Some((format!("{}/{n}", i + 1), theme::TEXT_MUTED)), Some(left as f32 / WARNING_TURN_SECS as f32))
        } else {
            (None, None)
        };
        return StatusView { edge: theme::WARNING, icon: StatusIcon::Warning, text: g.warnings[i].clone(), text_color: theme::WARNING, right, bar };
    }
    let today = || {
        let v = g.realized_today.get();
        let c = if v > 0.0 { theme::UP } else if v < 0.0 { theme::DOWN } else { theme::TEXT_SECONDARY };
        Some((format!("Today {}", theme::fmt_signed_money(v)), c))
    };
    let view = |edge: Color32, text: &str, text_color: Color32, right: Option<(String, Color32)>, bar: Option<f32>| StatusView {
        edge,
        icon: StatusIcon::Shield,
        text: text.into(),
        text_color,
        right,
        bar,
    };
    match g.state {
        GuardStateKind::Open => view(theme::UP, "Iron Guard open", theme::TEXT_SECONDARY, today(), None),
        GuardStateKind::TargetReached => view(theme::GOLD, "Daily target reached", theme::GOLD, today(), None),
        GuardStateKind::Cooldown => {
            let len = g.effective_rules.loss_cooldown_secs;
            let bar = (len > 0).then(|| (g.cooldown_remaining_secs as f32 / len as f32).clamp(0.0, 1.0));
            let left = format!("{} left", theme::fmt_duration(g.cooldown_remaining_secs));
            view(theme::WARNING, "Cooldown", theme::WARNING, Some((left, theme::WARNING)), bar)
        }
        GuardStateKind::Locked => view(theme::DOWN, "Trading locked for today", theme::DOWN, None, None),
    }
}

fn status_line(ui: &mut egui::Ui, g: Option<&GuardSnapshot>, now: i64) {
    let rect = ui.max_rect();
    let v = status_view(g, now);
    let painter = ui.painter_at(rect);
    // A dark tile with the state's colour as its edge, as the radar and the account strip.
    painter.rect_filled(rect, CornerRadius { nw: 0, sw: 0, ne: 6, se: 6 }, theme::BG_BASE);
    painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())), CornerRadius::ZERO, v.edge);
    let cy = rect.center().y;
    let mut x = rect.left() + 3.0 + 10.0;
    match v.icon {
        StatusIcon::Shield => {
            widgets::shield(&painter, Pos2::new(x + 5.0, cy), v.edge);
            x += 18.0;
        }
        StatusIcon::Warning => {
            let m = Pos2::new(x + 5.0, cy);
            painter.add(egui::Shape::convex_polygon(vec![m + Vec2::new(0.0, -5.0), m + Vec2::new(5.0, 4.0), m + Vec2::new(-5.0, 4.0)], v.edge, Stroke::NONE));
            x += 18.0;
        }
        StatusIcon::None => {}
    }
    let mut right_edge = rect.right() - 10.0;
    if let Some((text, color)) = &v.right {
        let r = painter.text(Pos2::new(right_edge, cy), Align2::RIGHT_CENTER, text, theme::font_numbers(theme::FONT_SMALL), *color);
        right_edge = r.left() - 10.0;
    }
    let words = painter.with_clip_rect(Rect::from_min_max(Pos2::new(x, rect.top()), Pos2::new(right_edge, rect.bottom())).intersect(rect));
    words.text(Pos2::new(x, cy), Align2::LEFT_CENTER, &v.text, theme::font(theme::FONT_SMALL), v.text_color);
    // The bar along the bottom that runs down through a cooldown or a warning's turn.
    if let Some(f) = v.bar {
        let w = (rect.width() - 3.0) * f;
        painter.rect_filled(Rect::from_min_size(Pos2::new(rect.left() + 3.0, rect.bottom() - 2.0), Vec2::new(w, 2.0)), CornerRadius::ZERO, v.edge);
        // It moves every second, so draw again then.
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    }
    let tip = match &v.right {
        Some((r, _)) => format!("{} \u{b7} {r}", v.text),
        None => v.text.clone(),
    };
    ui.interact(rect, ui.id().with("status"), Sense::hover()).on_hover_text(tip);
}

// ---------------------------------------------------------------------------------------------
// Book tiles (D3.15-D3.16)
// ---------------------------------------------------------------------------------------------

/// One tile: a label, its value and the value's colour; a wide tile spans two places.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub label: &'static str,
    pub value: String,
    pub color: Color32,
    pub wide: bool,
}

const TILES_PER_ROW: usize = 3;

/// A book tile's edge colour from its figure (Mulla's pick, "A · Edged tiles", 2026-12-11).
pub fn book_tile_edge(t: &Tile) -> Color32 {
    // A placeholder has no direction.
    if t.color == theme::TEXT_MUTED && t.value == theme::PLACEHOLDER {
        return TILE_NEUTRAL;
    }
    let has = |v: &str| !v.starts_with("0 ");
    match t.label {
        "Sells" if has(&t.value) => theme::DOWN,
        "Buys" if has(&t.value) => theme::UP,
        "Sells" | "Buys" => TILE_NEUTRAL,
        "Net" if t.value.ends_with("long") => theme::UP,
        "Net" if t.value.ends_with("short") => theme::DOWN,
        "Net" => TILE_NEUTRAL,
        // Equity is red below the balance, green at or above it.
        "Equity" => if t.color == theme::DOWN { theme::DOWN } else { theme::UP },
        "Free margin" | "Margin level" => tile_edge(t.color, true),
        _ => tile_edge(t.color, false),
    }
}

fn tile(label: &'static str, value: String, color: Color32) -> Tile {
    Tile { label, value, color, wide: false }
}

fn lots_text(n: usize, lots: f64) -> String {
    format!("{n} · {lots:.2} lot")
}

/// The tiles for the chart symbol's positions (D3.15-D3.16): the account's equity and margin
/// (live), sides, net, per $1 move, spread and its total, bid and ask, and what every target and
/// every stop would make.
pub fn book_tiles(snap: &LiveSnapshot) -> Vec<Tile> {
    let desk = snap.desk.as_ref();
    let symbol = desk.map_or("", |d| d.symbol.as_str());
    let positions: Vec<&AccountTrade> = desk.map_or(Vec::new(), |d| d.positions.iter().filter(|p| p.symbol == symbol && is_position(p)).collect());
    let spec = desk.and_then(|d| d.spec.as_ref());
    // The broker's value per lot; without it, the tiles that need it show "-" (no guess).
    let per_lot = spec.map(|s| s.value_per_lot).filter(|v| *v > 0.0);
    let quote = snap.tick.as_ref().map(|t| (Price::new(t.bid), Price::new(t.ask)));
    let mut tiles = Vec::new();

    // The account tiles keep their places with placeholders while no account is connected (the
    // fixed-slot rule; the old app hid them).
    match desk.and_then(|d| d.account.as_ref()) {
        Some(a) => {
            let all: &[AccountTrade] = desk.map_or(&[], |d| &d.positions);
            let l = live_account(a, all, symbol, quote, spec.map(|s| s.value_per_lot));
            tiles.push(tile("Equity", theme::fmt_money(l.equity), if l.equity < l.balance { theme::DOWN } else { theme::TEXT }));
            tiles.push(tile("Free margin", theme::fmt_money(l.margin_free), margin_tone(l.margin_level)));
            tiles.push(tile("Margin level", l.margin_level.map_or_else(|| theme::PLACEHOLDER.into(), crate::ui::account::level_text), margin_tone(l.margin_level)));
            tiles.push(tile("Used margin", theme::fmt_money(l.margin_used), theme::TEXT));
        }
        None => {
            for label in ["Equity", "Free margin", "Margin level", "Used margin"] {
                tiles.push(tile(label, theme::PLACEHOLDER.into(), theme::TEXT_MUTED));
            }
        }
    }

    let side = |sell: bool| positions.iter().filter(|p| p.side.starts_with("sell") == sell).copied().collect::<Vec<_>>();
    let (sells, buys) = (side(true), side(false));
    let lots = |v: &[&AccountTrade]| v.iter().map(|p| p.volume.get()).sum::<f64>();
    let (sell_lots, buy_lots) = (lots(&sells), lots(&buys));
    tiles.push(tile("Sells", lots_text(sells.len(), sell_lots), theme::TEXT));
    tiles.push(tile("Buys", lots_text(buys.len(), buy_lots), theme::TEXT));
    let net = buy_lots - sell_lots;
    let flat = net.abs() < 1e-9;
    tiles.push(tile(
        "Net",
        if flat { "Flat".into() } else { format!("{:.2} lot {}", net.abs(), if net > 0.0 { "long" } else { "short" }) },
        theme::TEXT,
    ));
    tiles.push(tile(
        if net < 0.0 { "Per $1 move down" } else { "Per $1 move up" },
        match per_lot {
            _ if flat => theme::fmt_money(0.0),
            Some(per_lot) => theme::fmt_signed_money(net.abs() * per_lot),
            None => theme::PLACEHOLDER.into(),
        },
        theme::TEXT,
    ));
    let spread = snap.tick.as_ref().map(|t| t.ask - t.bid);
    tiles.push(tile("Spread", spread.map_or_else(|| theme::PLACEHOLDER.into(), |s| format!("${s:.3}")), theme::TEXT));
    tiles.push(tile(
        "Spread total",
        spread.zip(per_lot).map_or_else(|| theme::PLACEHOLDER.into(), |(s, per_lot)| theme::fmt_signed_money(-(s * (sell_lots + buy_lots) * per_lot))),
        theme::TEXT,
    ));
    tiles.push(Tile {
        label: "Bid / Ask",
        value: snap.tick.as_ref().map_or_else(|| theme::PLACEHOLDER.into(), |t| format!("{} / {}", theme::fmt_price(t.bid), theme::fmt_price(t.ask))),
        color: theme::TEXT,
        wide: true,
    });
    let with_tp: Vec<f64> = positions.iter().filter(|p| p.tp > Price::ZERO).filter_map(|p| p.potential).collect();
    tiles.push(tile(
        "All targets hit",
        if with_tp.is_empty() { theme::PLACEHOLDER.into() } else { theme::fmt_signed_money(with_tp.iter().sum()) },
        if with_tp.is_empty() { theme::TEXT_MUTED } else { theme::UP },
    ));
    let with_sl: Vec<f64> = positions.iter().filter(|p| p.sl > Price::ZERO).filter_map(|p| p.risk).collect();
    let no_stop = positions.iter().filter(|p| p.sl <= Price::ZERO).count();
    let stops = if with_sl.is_empty() {
        "No stops set".to_string()
    } else {
        let mut s = theme::fmt_signed_money(with_sl.iter().sum());
        if no_stop > 0 {
            s.push_str(&format!(" · {no_stop} with no stop"));
        }
        s
    };
    let stops_sum: f64 = with_sl.iter().sum();
    tiles.push(Tile { label: "All stops hit", value: stops, color: if with_sl.is_empty() { theme::WARNING } else if stops_sum < 0.0 { theme::DOWN } else { theme::UP }, wide: true });
    tiles
}

fn draw_tiles(ui: &mut egui::Ui, tiles: &[Tile]) {
    let rect = ui.max_rect();
    let cell = (rect.width() - 8.0) / TILES_PER_ROW as f32;
    let (mut col, mut row) = (0usize, 0usize);
    for t in tiles {
        let span = if t.wide { 2 } else { 1 };
        if col + span > TILES_PER_ROW {
            (col, row) = (0, row + 1);
        }
        let min = Pos2::new(rect.left() + col as f32 * (cell + 4.0), rect.top() + row as f32 * (TILE_H + 4.0));
        let r = Rect::from_min_size(min, Vec2::new(cell * span as f32 + 4.0 * (span - 1) as f32, TILE_H));
        let painter = ui.painter_at(r);
        // A dark tile with a colour edge, as the account strip ("A · Edged tiles").
        painter.rect_filled(r, CornerRadius { nw: 0, sw: 0, ne: theme::RADIUS_S, se: theme::RADIUS_S }, theme::BG_BASE);
        painter.rect_filled(Rect::from_min_size(r.min, Vec2::new(3.0, r.height())), CornerRadius::ZERO, book_tile_edge(t));
        painter.text(Pos2::new(r.left() + 3.0 + 7.0, r.top() + 5.0), Align2::LEFT_TOP, t.label, theme::font(theme::FONT_SMALL), theme::TEXT_MUTED);
        painter.text(Pos2::new(r.left() + 3.0 + 7.0, r.bottom() - 5.0), Align2::LEFT_BOTTOM, &t.value, theme::font_numbers(theme::FONT_SMALL), t.color);
        ui.interact(r, ui.id().with(("tile", t.label)), Sense::hover()).on_hover_text(format!("{}: {}", t.label, t.value));
        col += span;
        if col >= TILES_PER_ROW {
            (col, row) = (0, row + 1);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Today card
// ---------------------------------------------------------------------------------------------

fn today_card(ui: &mut egui::Ui, g: Option<&GuardSnapshot>) {
    let rect = ui.max_rect();
    // A dark card with a gold edge ("A · Edged tiles", Mulla's pick, 2026-12-11).
    ui.painter().rect_filled(rect, CornerRadius { nw: 0, sw: 0, ne: theme::RADIUS_M, se: theme::RADIUS_M }, theme::BG_BASE);
    ui.painter().rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())), CornerRadius::ZERO, theme::GOLD);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(rect.min + Vec2::new(3.0 + 12.0, 12.0), rect.max - Vec2::new(12.0, 12.0))));
    inner.shrink_clip_rect(rect);
    let ui = &mut inner;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Today").font(theme::font_semibold(theme::FONT_TITLE)).color(theme::TEXT));
        if let Some(g) = g {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let r = g.realized_today.get();
                ui.label(RichText::new(theme::fmt_signed_money(r)).font(theme::font_numbers(theme::FONT_BODY)).color(if r >= 0.0 { theme::UP } else { theme::DOWN }));
            });
        }
    });
    let Some(g) = g else {
        ui.label(RichText::new("Waiting for the account.").size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
        return;
    };
    let eff = &g.effective_rules;
    for (label, pct, color) in [
        (format!("Daily target +${:.0}", eff.daily_profit_target), g.target_progress_pct, theme::UP),
        (format!("Hard ceiling +${:.0}", eff.daily_profit_ceiling), g.ceiling_progress_pct, theme::GOLD),
        (format!("Daily loss limit \u{2212}${:.0}", eff.daily_loss_limit), g.loss_progress_pct, theme::DOWN),
    ] {
        ui.horizontal(|ui| {
            let (lr, _) = ui.allocate_exact_size(Vec2::new(150.0, 16.0), Sense::hover());
            ui.painter().text(lr.left_center(), Align2::LEFT_CENTER, label, theme::font(theme::FONT_SMALL), theme::TEXT_SECONDARY);
            widgets::progress_bar(ui, Vec2::new(ui.available_width() - 44.0, 6.0), pct / 100.0, color);
            ui.label(RichText::new(format!("{pct:.0}%")).font(theme::font_numbers(theme::FONT_SMALL)).color(theme::TEXT_MUTED));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{self, DemoState};

    #[test]
    fn the_radar_never_needs_more_than_two_caution_lines() {
        let c: Vec<String> = (1..=5).map(|i| format!("c{i}")).collect();
        let (shown, more) = shown_cautions(&c);
        // Five: one line and "+4 more"; two fit as they are; three: one and "+2 more".
        assert_eq!((shown.len(), more), (1, 4));
        assert_eq!(shown_cautions(&c[..2]), (&c[..2], 0));
        assert_eq!(shown_cautions(&c[..3]), (&c[..1], 2));
    }

    #[test]
    fn the_radar_fits_its_card_with_long_text_and_many_cautions() {
        use crate::ui::test_support::Harness;
        let mut radar = demo::snapshot(DemoState::Normal, 1_796_817_600).radar.unwrap();
        let long = "Late session chop and fakeouts, stay selective and size down before the close";
        radar.headline = format!("{long} {long}");
        // With the usual-range row showing, as on any weekday with history.
        radar.expected_range_15m = Some(12_345.67);
        radar.expected_range_1h = Some(23_456.78);
        for n in [0, 1, 2, 3, 4, 5] {
            radar.cautions = (0..n).map(|i| format!("{i} {long}")).collect();
            let mut over = f32::MAX;
            // The narrowest right panel the window allows.
            let mut h = Harness::new(Vec2::new(360.0, 400.0));
            h.frame(|ui| {
                slot(ui, "radar", Vec2::new(340.0, RADAR_H), |ui| over = radar_card(ui, Some(&radar)));
            });
            assert!(over <= 0.0, "{n} cautions: the content runs {over} px past the card");
        }
    }

    #[test]
    fn the_status_line_rotates_warnings_and_otherwise_names_the_state() {
        let now = 1_796_817_600;
        let mut g = demo::snapshot(DemoState::Normal, now).guard.unwrap();
        g.warnings = vec!["first".into(), "second".into()];
        // Each warning holds for five seconds; its bar runs down over them, and "1/2" counts.
        let v = status_view(Some(&g), 0);
        assert_eq!((v.text.as_str(), v.icon, v.right.map(|r| r.0), v.bar), ("first", StatusIcon::Warning, Some("1/2".to_string()), Some(1.0)));
        let v = status_view(Some(&g), 3);
        assert_eq!((v.text.as_str(), v.bar), ("first", Some(0.4)));
        let v = status_view(Some(&g), 5);
        assert_eq!((v.text.as_str(), v.right.map(|r| r.0)), ("second", Some("2/2".to_string())));
        assert_eq!(status_view(Some(&g), 10).text, "first");
        // One warning does not take turns: no count, no bar.
        g.warnings = vec!["only".into()];
        let v = status_view(Some(&g), 3);
        assert_eq!((v.text.as_str(), v.right, v.bar), ("only", None, None));
        // Open: the shield in green and today's P/L at the right.
        g.warnings.clear();
        let v = status_view(Some(&g), 0);
        assert_eq!((v.text.as_str(), v.icon, v.edge), ("Iron Guard open", StatusIcon::Shield, theme::UP));
        assert!(v.right.unwrap().0.starts_with("Today "));
        let locked = demo::snapshot(DemoState::Locked, now).guard.unwrap();
        let v = status_view(Some(&locked), 0);
        assert_eq!((v.text.as_str(), v.edge, v.right, v.bar), ("Trading locked for today", theme::DOWN, None, None));
        assert_eq!(status_view(None, 0).text, "Iron Guard: waiting for the account");
    }

    #[test]
    fn the_cooldown_bar_runs_down_over_the_cooldown_length() {
        let now = 1_796_817_600;
        let mut g = demo::snapshot(DemoState::Cooldown, now).guard.unwrap();
        g.effective_rules.loss_cooldown_secs = 600;
        g.cooldown_remaining_secs = 450;
        let v = status_view(Some(&g), now);
        assert_eq!((v.text.as_str(), v.edge, v.bar), ("Cooldown", theme::WARNING, Some(0.75)));
        assert_eq!(v.right.unwrap().0, format!("{} left", theme::fmt_duration(450)));
        // A cooldown longer than today's setting (the rule changed) never overfills the bar.
        g.cooldown_remaining_secs = 900;
        assert_eq!(status_view(Some(&g), now).bar, Some(1.0));
    }

    #[test]
    fn the_book_tiles_add_up_the_chart_symbols_positions() {
        let now = 1_796_817_600;
        let mut snap = demo::snapshot(DemoState::Normal, now);
        let desk = snap.desk.as_mut().unwrap();
        let sym = desk.symbol.clone();
        // Two buys of 0.05 with targets and stops, one sell of 0.03 without a stop, and one buy in
        // another symbol (left out).
        let mk = |t: i64, side: &str, vol: f64, tp: f64, sl: f64, pot: f64, risk: f64, symbol: &str| {
            let mut p = crate::ui::chart::overlays::order_lines::tests::trade(t, side, "position", vol, 3770.0, sl, tp);
            p.symbol = symbol.into();
            p.potential = (tp > 0.0).then_some(pot);
            p.risk = (sl > 0.0).then_some(risk);
            p
        };
        desk.positions = vec![
            mk(1, "buy", 0.05, 3775.0, 3765.0, 25.0, -25.0, &sym),
            mk(2, "buy", 0.05, 3776.0, 3764.0, 30.0, -30.0, &sym),
            mk(3, "sell", 0.03, 3765.0, 0.0, 15.0, 0.0, &sym),
            mk(4, "buy", 1.00, 0.0, 0.0, 0.0, 0.0, "EURUSD"),
        ];
        let tiles = book_tiles(&snap);
        let get = |l: &str| tiles.iter().find(|t| t.label == l).map(|t| t.value.clone()).unwrap_or_default();
        assert_eq!(get("Sells"), "1 · 0.03 lot");
        assert_eq!(get("Buys"), "2 · 0.10 lot");
        // Net 0.10 - 0.03 = 0.07 long; per $1: 0.07 x 100 = $7.00.
        assert_eq!(get("Net"), "0.07 lot long");
        assert_eq!(get("Per $1 move up"), "+$7.00");
        // Spread 0.14 on 0.13 lots: 0.14 x 0.13 x 100 = $1.82.
        assert_eq!(get("Spread total"), "\u{2212}$1.82");
        assert_eq!(get("All targets hit"), "+$70.00");
        assert_eq!(get("All stops hit"), "\u{2212}$55.00 · 1 with no stop");
        // A short book: one sell of 0.10 alone -> 0.10 lot short, +$10.00 per $1 down.
        snap.desk.as_mut().unwrap().positions = vec![mk(5, "sell", 0.10, 0.0, 0.0, 0.0, 0.0, &sym)];
        let tiles = book_tiles(&snap);
        let get = |l: &str| tiles.iter().find(|t| t.label == l).map(|t| t.value.clone()).unwrap_or_default();
        assert_eq!((get("Net"), get("Per $1 move down")), ("0.10 lot short".into(), "+$10.00".into()));
        // Flat book.
        snap.desk.as_mut().unwrap().positions.clear();
        let tiles = book_tiles(&snap);
        let get = |l: &str| tiles.iter().find(|t| t.label == l).map(|t| t.value.clone()).unwrap_or_default();
        assert_eq!((get("Net"), get("Per $1 move up"), get("All stops hit")), ("Flat".into(), "$0.00".into(), "No stops set".into()));
        let edge = |l: &str| tiles.iter().find(|t| t.label == l).map(book_tile_edge).unwrap();
        assert_eq!((edge("Net"), edge("Sells"), edge("Buys")), (TILE_NEUTRAL, TILE_NEUTRAL, TILE_NEUTRAL));
        assert_eq!(edge("All stops hit"), theme::WARNING, "no stops set");
        // Without the broker's spec there is no value per lot, so nothing is priced from a guess.
        let desk = snap.desk.as_mut().unwrap();
        desk.spec = None;
        desk.positions = vec![mk(6, "buy", 0.10, 0.0, 0.0, 0.0, 0.0, &sym)];
        let tiles = book_tiles(&snap);
        let get = |l: &str| tiles.iter().find(|t| t.label == l).map(|t| t.value.clone()).unwrap_or_default();
        assert_eq!((get("Per $1 move up"), get("Spread total")), ("-".into(), "-".into()));
    }

    #[test]
    fn each_book_tile_edge_follows_its_figure() {
        // "A · Edged tiles" (Mulla's pick, 2026-12-11): sells red, buys green, the net by its
        // side, the outcomes by their sign, the margins by their warnings, the rest neutral.
        let now = 1_796_817_600;
        let snap = demo::snapshot(DemoState::Normal, now);
        let tiles = book_tiles(&snap);
        let edge = |l: &str| tiles.iter().find(|t| t.label == l).map(book_tile_edge).unwrap();
        assert_eq!((edge("Sells"), edge("Buys"), edge("Net")), (theme::DOWN, theme::UP, theme::UP));
        assert_eq!((edge("Free margin"), edge("Margin level")), (theme::UP, theme::UP));
        assert_eq!((edge("Used margin"), edge("Spread"), edge("Spread total"), edge("Bid / Ask")), (TILE_NEUTRAL, TILE_NEUTRAL, TILE_NEUTRAL, TILE_NEUTRAL));
        assert_eq!(edge("All targets hit"), theme::UP);
        let short = Tile { label: "Net", value: "0.10 lot short".into(), color: theme::TEXT, wide: false };
        assert_eq!(book_tile_edge(&short), theme::DOWN);
        let blank = Tile { label: "Equity", value: theme::PLACEHOLDER.into(), color: theme::TEXT_MUTED, wide: false };
        assert_eq!(book_tile_edge(&blank), TILE_NEUTRAL);
    }
}
