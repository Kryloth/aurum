//! The top strip (64 px; design "Top strip", parity B1.1-B1.11, and Mulla's pick "B",
//! 2026-12-12): brand and live dot | price | 24h | Today | Week | Pressure 5m | Traders | Outlook
//! | next big report || Balance | Equity | Free margin | Today P/L | Open | MCP | Guard. Every
//! item is a fixed slot; only its text and colour follow the data. Below `FULL_WIDTH` the items
//! hide in a fixed order (`HIDE_ORDER`, the market's first) into a "More" pop-over; Today P/L
//! never hides (`hidden_items`).

use crate::outlook::SwingEstimate;
use crate::discipline::GuardStateKind;
use crate::engine::{Engine, LiveSnapshot};
use crate::market::{mcp_connected, SpreadState, SpreadView};
use crate::model::TickFlow;
use crate::news::RetailSentiment;
use crate::ui::account;
use crate::ui::chart::ChartSpan;
use crate::ui::shell::DockTab;
use crate::ui::cockpit::DeskTab;
use crate::ui::theme;
use crate::ui::widgets::{self, slot};
use chrono::{FixedOffset, TimeZone};
use egui::{Align2, Color32, CornerRadius, Layout, Pos2, Rect, RichText, Stroke, StrokeKind, Vec2};
use std::sync::Arc;

/// The items that can hide, in the order they hide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Traders,
    Pressure,
    Countdown,
    Mcp,
    Week,
    Open,
    Balance,
    Outlook,
    Equity,
    Margin,
}

const HIDE_ORDER: [Item; 10] = [
    Item::Traders,
    Item::Pressure,
    Item::Countdown,
    Item::Mcp,
    Item::Week,
    Item::Open,
    Item::Balance,
    Item::Outlook,
    Item::Equity,
    Item::Margin,
];

/// The strip's text: labels and values a size up from the panel's (Mulla, 2026-12-12: "can be a
/// bit bigger").
pub const TOP_LABEL: f32 = theme::FONT_SMALL + 1.0;
pub const TOP_VALUE: f32 = theme::FONT_BODY + 2.0;

const GAP: f32 = 8.0;
const BRAND_W: f32 = 112.0;
/// The price, its last-tick arrow, and under them the ask and the spread (the spread has no
/// cell of its own since Mulla's mix, 2026-12-11).
const PRICE_W: f32 = 214.0;
const CHANGE_W: f32 = 108.0;
const TODAY_W: f32 = 108.0;
const WEEK_W: f32 = 108.0;
const PRESSURE_W: f32 = 168.0;
const TRADERS_W: f32 = 156.0;
const OUTLOOK_W: f32 = 196.0;
const COUNTDOWN_W: f32 = 210.0;
const MCP_W: f32 = 64.0;
const GUARD_W: f32 = 168.0;
/// The account's cells (moved up from the right panel, Mulla 2026-12-12).
const BALANCE_W: f32 = 112.0;
const EQUITY_W: f32 = 112.0;
const MARGIN_W: f32 = 120.0;
const TODAY_PL_W: f32 = 168.0;
const OPEN_W: f32 = 120.0;
/// The hairlines between the moves and the market, and between the market and what is ahead.
const DIVIDER_W: f32 = 1.0;
const MORE_W: f32 = 64.0;
/// At or above this window width every item shows; below it items hide (`hidden_items`).
pub const FULL_WIDTH: f32 = 2440.0;
/// The strip's inner margin, left and right (shell.rs).
const STRIP_MARGIN: f32 = 24.0;

/// Pop-over ids of the top strip.
pub const TOP_POPOVERS: [&str; 5] = ["spread", "pressure", "traders", "mcp", "more"];

fn item_width(item: Item) -> f32 {
    match item {
        Item::Traders => TRADERS_W,
        Item::Pressure => PRESSURE_W,
        Item::Countdown => COUNTDOWN_W,
        Item::Mcp => MCP_W,
        Item::Week => WEEK_W,
        Item::Open => OPEN_W,
        Item::Balance => BALANCE_W,
        Item::Outlook => OUTLOOK_W,
        Item::Equity => EQUITY_W,
        Item::Margin => MARGIN_W,
    }
}

/// The window width every item needs: the items, the gaps between them and the strip's margins.
fn full_width() -> f32 {
    let fixed = [BRAND_W, PRICE_W, CHANGE_W, TODAY_W, TODAY_PL_W, GUARD_W, DIVIDER_W, DIVIDER_W, DIVIDER_W];
    let all: f32 = fixed.iter().sum::<f32>() + HIDE_ORDER.iter().map(|i| item_width(*i)).sum::<f32>();
    all + GAP * (fixed.len() + HIDE_ORDER.len() - 1) as f32 + STRIP_MARGIN
}

/// The items hidden in a window `width` wide: none from `FULL_WIDTH` up; below it, items in
/// `HIDE_ORDER` (at least one) until the rest and the "More" button fit. Width decides, never data.
pub fn hidden_items(width: f32) -> Vec<Item> {
    if width >= FULL_WIDTH {
        return Vec::new();
    }
    let mut need = full_width() + GAP + MORE_W;
    let mut hidden = Vec::new();
    for item in HIDE_ORDER {
        if !hidden.is_empty() && need <= width {
            break;
        }
        need -= item_width(item) + GAP;
        hidden.push(item);
    }
    hidden
}

/// Draws the strip. `span` is the chart's shaded span, which the Today and Week cells toggle;
/// `dock_tab` is for the Open card's link to the Orders dock.
pub fn render_top_strip(
    ui: &mut egui::Ui,
    engine: &Arc<Engine>,
    snap: &LiveSnapshot,
    active_tab: &mut DeskTab,
    dock_tab: &mut DockTab,
    span: &mut Option<ChartSpan>,
    now: i64,
) {
    let h = ui.max_rect().height();
    let hidden = hidden_items(ui.ctx().screen_rect().width());
    let shown = |i: Item| !hidden.contains(&i);
    let tz = snap.config.timezone_offset_mins;
    let view = account::account_view(snap);
    ui.spacing_mut().item_spacing.x = GAP;
    ui.horizontal(|ui| {
        slot(ui, "top.brand", Vec2::new(BRAND_W, h), |ui| brand(ui, snap.tick_live));
        slot(ui, "top.price", Vec2::new(PRICE_W, h), |ui| price(ui, engine, snap));
        slot(ui, "top.24h", Vec2::new(CHANGE_W, h), |ui| change_24h(ui, snap));
        slot(ui, "top.today", Vec2::new(TODAY_W, h), |ui| period(ui, snap, span, Period::Today, now, tz));
        if shown(Item::Week) {
            slot(ui, "top.week", Vec2::new(WEEK_W, h), |ui| period(ui, snap, span, Period::Week, now, tz));
        }
        // The first hairline only when market items follow it; else the account's stands alone.
        if [Item::Pressure, Item::Traders, Item::Outlook, Item::Countdown].into_iter().any(shown) {
            slot(ui, "top.divider1", Vec2::new(DIVIDER_W, h), divider);
        }
        if shown(Item::Pressure) {
            slot(ui, "top.pressure", Vec2::new(PRESSURE_W, h), |ui| pressure_cell(ui, snap));
        }
        if shown(Item::Traders) {
            slot(ui, "top.traders", Vec2::new(TRADERS_W, h), |ui| traders_cell(ui, snap));
        }
        // No second hairline when the market items have both moved into More.
        if shown(Item::Pressure) || shown(Item::Traders) {
            slot(ui, "top.divider2", Vec2::new(DIVIDER_W, h), divider);
        }
        if shown(Item::Outlook) {
            slot(ui, "top.outlook", Vec2::new(OUTLOOK_W, h), |ui| outlook_cell(ui, snap.outlook_4h.as_ref(), active_tab));
        }
        if shown(Item::Countdown) {
            slot(ui, "top.countdown", Vec2::new(COUNTDOWN_W, h), |ui| countdown_cell(ui, snap, now));
        }
        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
            slot(ui, "top.guard", Vec2::new(GUARD_W, h), |ui| guard_chip(ui, snap, active_tab));
            if shown(Item::Mcp) {
                slot(ui, "top.mcp", Vec2::new(MCP_W, h), |ui| mcp_cell(ui, snap, now));
            }
            if !hidden.is_empty() {
                slot(ui, "top.more", Vec2::new(MORE_W, h), |ui| more_cell(ui, snap, &view, &hidden, span, active_tab, dock_tab, now));
            }
            // The account, right to left: Open, Today P/L (never hides), Free margin, Equity,
            // Balance, and a hairline before them.
            if shown(Item::Open) {
                slot(ui, "top.open", Vec2::new(OPEN_W, h), |ui| account::top_cell(ui, &view, 4, dock_tab));
            }
            slot(ui, "top.todaypl", Vec2::new(TODAY_PL_W, h), |ui| account::top_cell(ui, &view, 3, dock_tab));
            if shown(Item::Margin) {
                slot(ui, "top.margin", Vec2::new(MARGIN_W, h), |ui| account::top_cell(ui, &view, 2, dock_tab));
            }
            if shown(Item::Equity) {
                slot(ui, "top.equity", Vec2::new(EQUITY_W, h), |ui| account::top_cell(ui, &view, 1, dock_tab));
            }
            if shown(Item::Balance) {
                slot(ui, "top.balance", Vec2::new(BALANCE_W, h), |ui| account::top_cell(ui, &view, 0, dock_tab));
            }
            slot(ui, "top.divider3", Vec2::new(DIVIDER_W, h), divider);
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Cells
// ---------------------------------------------------------------------------------------------

fn brand(ui: &mut egui::Ui, live: bool) {
    let rect = ui.max_rect();
    let cy = rect.center().y;
    let painter = ui.painter();
    widgets::diamond(painter, Pos2::new(rect.left() + 7.0, cy), 13.0, theme::GOLD);
    painter.text(Pos2::new(rect.left() + 20.0, cy), Align2::LEFT_CENTER, "Aurum", theme::font_semibold(theme::FONT_TITLE + 2.0), theme::GOLD);
    let dot = Pos2::new(rect.left() + 86.0, cy);
    painter.circle_filled(dot, 4.0, if live { theme::UP } else { theme::TEXT_MUTED });
    if live {
        painter.circle_stroke(dot, 6.0, Stroke::new(1.5_f32, theme::UP.gamma_multiply(0.35)));
    }
    let hover = Rect::from_center_size(dot, Vec2::splat(14.0));
    ui.interact(hover, ui.id().with("live_dot"), egui::Sense::hover())
        .on_hover_text(if live { "Live prices from MT5" } else { "Not connected to MT5" });
}

fn price(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot) {
    let last_close = snap.chart.bars.last().map(|b| b.close);
    if let Some(ref tick) = snap.tick {
        let rect = ui.max_rect();
        let painter = ui.painter_at(rect);
        let left = rect.left() + 2.0;
        // The last tick's direction, remembered between frames: the bridge sends only the newest.
        let id = egui::Id::new("top_price_dir");
        let (last, dir) = tick_dir(ui.data(|d| d.get_temp::<(f64, Option<bool>)>(id)), tick.bid);
        ui.data_mut(|d| d.insert_temp(id, (last, dir)));
        let p = painter.text(Pos2::new(left, rect.top() + 24.0), Align2::LEFT_CENTER, format!("${}", theme::fmt_price(tick.bid)), theme::font_numbers(theme::FONT_PRICE + 2.0), theme::TEXT);
        ui.interact(p, ui.id().with("price"), egui::Sense::hover()).on_hover_text("Gold price in US dollars per ounce, from your MetaTrader 5 broker");
        if let Some(up) = dir {
            widgets::triangle(&painter, Pos2::new(p.right() + 9.0, p.center().y + 2.0), up, if up { theme::UP } else { theme::DOWN });
        }
        // The ask and the spread; the spread's state word after it; a click opens the spread card.
        let y2 = rect.top() + 48.0;
        match snap.spread {
            Some(s) => {
                let r = painter.text(Pos2::new(left, y2), Align2::LEFT_CENTER, ask_line(tick.ask, s.ask - s.bid), theme::font_numbers(theme::FONT_SMALL), theme::TEXT_SECONDARY);
                let mut area = r;
                if let Some((word, color)) = spread_word(s.state) {
                    area = area.union(painter.text(Pos2::new(r.right() + 5.0, y2), Align2::LEFT_CENTER, word, theme::font_semibold(theme::FONT_SMALL), color));
                }
                let resp = ui.interact(area.expand(3.0), ui.id().with("spread"), egui::Sense::click()).on_hover_text("The spread: click for what it costs");
                if resp.clicked() {
                    widgets::toggle_popover(ui.ctx(), "spread");
                }
                widgets::popover(ui.ctx(), "spread", area, 300.0, |ui| spread_card(ui, &s, snap));
            }
            None => {
                painter.text(Pos2::new(left, y2), Align2::LEFT_CENTER, format!("Ask {}", theme::fmt_price(tick.ask)), theme::font_numbers(theme::FONT_SMALL), theme::TEXT_SECONDARY);
            }
        }
        return;
    }
    ui.with_layout(Layout::left_to_right(egui::Align::Center), |ui| {
        if let Some(ref setup_msg) = snap.bootstrap_status {
            widgets::pill(ui, setup_msg, theme::GOLD, theme::GOLD_BG);
        } else {
            ui.vertical(|ui| {
                ui.add_space(6.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                let shown = last_close.map(|p| format!("${}", theme::fmt_price(p))).unwrap_or_else(|| theme::PLACEHOLDER.into());
                ui.label(RichText::new(shown).font(theme::font_numbers(theme::FONT_PRICE)).color(theme::TEXT_MUTED));
                if ui.add(egui::Button::new(RichText::new("Open MT5").size(theme::FONT_SMALL).color(theme::GOLD)).frame(false))
                    .on_hover_text("MT5 is offline. Launch the MetaTrader 5 terminal")
                    .clicked()
                {
                    let _ = engine.launch_mt5_terminal();
                }
            });
        }
    });
}

/// Which way a change points: up, down, or none when flat or unknown.
pub fn change_arrow(change: Option<f64>) -> Option<bool> {
    change.filter(|c| *c != 0.0).map(|c| c > 0.0)
}

/// The line under the price: the ask and the spread.
pub fn ask_line(ask: f64, spread: f64) -> String {
    format!("Ask {} \u{b7} spread {spread:.3}", theme::fmt_price(ask))
}

/// The report pill: "US Inflation in 2m 48s".
pub fn countdown_text(name: &str, secs: i64) -> String {
    format!("{name} in {}", theme::fmt_duration(secs))
}

/// The price arrow's memory: the last price seen and which way the last move went. A new price
/// that differs sets the direction; the same price keeps it.
pub fn tick_dir(last: Option<(f64, Option<bool>)>, bid: f64) -> (f64, Option<bool>) {
    match last {
        Some((p, dir)) if (bid - p).abs() < 1e-9 => (bid, dir),
        Some((p, _)) => (bid, Some(bid > p)),
        None => (bid, None),
    }
}

/// "$12.34" for a 24h change either way (B1.3); its arrow says which way.
pub fn change_text(change: f64) -> String {
    theme::fmt_money(change.abs())
}

/// A two-line cell whose value has a direction arrow in front of it (24h, Today, Week).
fn arrow_cell(ui: &mut egui::Ui, label: &str, value: &str, color: Color32, dir: Option<bool>) -> egui::Response {
    let size = ui.available_size();
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let painter = ui.painter_at(rect);
    if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_S), theme::BG_CARD);
    }
    let left = rect.left() + theme::SPACE_S;
    painter.text(Pos2::new(left, rect.center().y - 1.0), Align2::LEFT_BOTTOM, label, theme::font(TOP_LABEL), theme::TEXT_MUTED);
    let vy = rect.center().y + 2.0;
    let mut x = left;
    if let Some(up) = dir {
        let g = painter.layout_no_wrap(value.to_string(), theme::font_numbers(TOP_VALUE), color);
        widgets::triangle(&painter, Pos2::new(x + 4.0, vy + g.size().y / 2.0), up, color);
        x += 12.0;
    }
    painter.text(Pos2::new(x, vy), Align2::LEFT_TOP, value, theme::font_numbers(TOP_VALUE), color);
    resp
}

/// A hairline between groups of the strip.
fn divider(ui: &mut egui::Ui) {
    let rect = ui.max_rect();
    ui.painter().vline(rect.center().x, rect.center().y - 18.0..=rect.center().y + 18.0, Stroke::new(1.0_f32, theme::BORDER));
}

fn sign_color(v: Option<f64>) -> Color32 {
    match v {
        Some(v) if v > 0.0 => theme::UP,
        Some(v) if v < 0.0 => theme::DOWN,
        _ => theme::TEXT_MUTED,
    }
}

fn change_24h(ui: &mut egui::Ui, snap: &LiveSnapshot) {
    let c = snap.anchors.change_24h;
    let text = c.map(change_text).unwrap_or_else(|| theme::PLACEHOLDER.into());
    arrow_cell(ui, "24h", &text, sign_color(c), change_arrow(c)).on_hover_text("Change compared with 24 hours ago");
}

#[derive(Clone, Copy, PartialEq)]
enum Period {
    Today,
    Week,
}

fn period(ui: &mut egui::Ui, snap: &LiveSnapshot, span: &mut Option<ChartSpan>, which: Period, now: i64, tz: i32) {
    let price = snap.tick.as_ref().map(|t| t.bid).or_else(|| snap.chart.bars.last().map(|b| b.close));
    let (label, change, make, tip): (&str, Option<f64>, fn(i64, i32) -> ChartSpan, &str) = match which {
        Period::Today => ("Today", price.and_then(|p| snap.anchors.today_change(p)), ChartSpan::today, "Since local midnight. Click to shade today on the chart."),
        Period::Week => ("Week", price.and_then(|p| snap.anchors.week_change(p)), ChartSpan::this_week, "Since Monday. Click to shade this week on the chart."),
    };
    let wanted = make(now, tz);
    let on = span.as_ref().is_some_and(|s| s.label == wanted.label && s.start == wanted.start);
    let text = change.map(theme::fmt_signed_money).unwrap_or_else(|| theme::PLACEHOLDER.into());
    let resp = arrow_cell(ui, label, &text, sign_color(change), change_arrow(change)).on_hover_text(tip);
    if on {
        ui.painter().rect_stroke(resp.rect.shrink(1.0), CornerRadius::same(theme::RADIUS_S), Stroke::new(1.0_f32, theme::GOLD), StrokeKind::Inside);
    }
    if resp.clicked() {
        *span = if on { None } else { Some(wanted) };
    }
}

// ---------------------------------------------------------------------------------------------
// Spread (B1.6)
// ---------------------------------------------------------------------------------------------

pub fn spread_read(state: SpreadState) -> &'static str {
    match state {
        SpreadState::Wide => "The spread is much wider than usual. Expect worse fills and targets that need extra room.",
        SpreadState::Wider => "The spread is a bit wider than usual.",
        SpreadState::Normal => "The spread is normal right now.",
    }
}

fn spread_word(state: SpreadState) -> Option<(&'static str, Color32)> {
    match state {
        SpreadState::Wide => Some(("wide", theme::DOWN)),
        SpreadState::Wider => Some(("wider", theme::WARNING)),
        SpreadState::Normal => None,
    }
}

fn spread_card(ui: &mut egui::Ui, s: &SpreadView, snap: &LiveSnapshot) {
    let spread = s.ask - s.bid;
    let per_lot = snap.desk.as_ref().and_then(|d| d.spec.as_ref()).map_or(100.0, |sp| sp.value_per_lot);
    card_title(ui, "Spread");
    card_read(ui, spread_read(s.state));
    rows(ui, "spread_rows", &[
        ("Sell price (bid)", format!("{:.3}", s.bid)),
        ("Buy price (ask)", format!("{:.3}", s.ask)),
        ("Spread now", format!("${spread:.3}")),
        ("Usual since Aurum started", s.median.map(|m| format!("${m:.3}")).unwrap_or_else(|| theme::PLACEHOLDER.into())),
        ("Cost on 0.01 lot", theme::fmt_money(spread * per_lot * 0.01)),
        ("Cost on 0.10 lot", theme::fmt_money(spread * per_lot * 0.10)),
    ]);
    card_note(ui, "The gap between the buy price and the sell price. Every trade starts this much in the loss. The chart draws the bid. A buy opens at the ask and closes at the bid. A sell opens at the bid and closes at the ask, so its target needs the ask to get there.");
    card_tip(ui, "On a sell, set the target at least one spread past the level you expect, because the candle can touch it while the ask is still short. The spread widens around big news and at the daily rollover (about 7 AM your time). Avoid opening trades then.");
}

// ---------------------------------------------------------------------------------------------
// Pressure 5m (B1.9a) and Traders (B1.9b)
// ---------------------------------------------------------------------------------------------

/// The pace of the last 5 minutes against the last hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    Busy,
    Normal,
    Quiet,
}

pub fn pace(activity: f64) -> Pace {
    if activity >= 1.5 {
        Pace::Busy
    } else if activity <= 0.6 {
        Pace::Quiet
    } else {
        Pace::Normal
    }
}

pub fn pressure_read(buy_pct: f64, activity: Option<f64>) -> String {
    let lean = buy_pct - 50.0;
    if lean.abs() < 6.0 {
        return "Buyers and sellers are about even. Price is more likely to drift sideways than run.".into();
    }
    let who = if lean > 0.0 { "Buyers" } else { "Sellers" };
    let how = if lean.abs() < 12.0 { "slightly" } else { "clearly" };
    let weight = match activity.map(pace) {
        Some(Pace::Busy) => " Activity is high, so the push has weight behind it.",
        Some(Pace::Quiet) => " Activity is low, so the push is light.",
        _ => "",
    };
    format!("{who} are {how} in control of the last 5 minutes.{weight}")
}

pub fn traders_read(long_pct: f64) -> &'static str {
    if long_pct >= 70.0 {
        "Most traders are long. Crowded longs often get shaken out, so watch for drops."
    } else if long_pct <= 30.0 {
        "Most traders are short. Crowded shorts often get squeezed, so watch for spikes up."
    } else if long_pct >= 58.0 {
        "The crowd leans long, but not to an extreme."
    } else if long_pct <= 42.0 {
        "The crowd leans short, but not to an extreme."
    } else {
        "The crowd is split. This says little about direction right now."
    }
}

/// Under a cell's label: both numbers on one line, and under them a bar split at `left_pct`,
/// green on the left and red on the right.
fn split_bar(ui: &egui::Ui, rect: Rect, left: &str, left_pct: f64, right: &str) {
    let painter = ui.painter_at(rect);
    let small = theme::font_numbers(TOP_LABEL);
    let numbers_y = rect.center().y + 3.0;
    painter.text(Pos2::new(rect.left(), numbers_y), Align2::LEFT_CENTER, left, small.clone(), theme::UP);
    painter.text(Pos2::new(rect.right(), numbers_y), Align2::RIGHT_CENTER, right, small, theme::DOWN);
    let frac = (left_pct / 100.0).clamp(0.0, 1.0) as f32;
    let bar = Rect::from_min_size(Pos2::new(rect.left(), rect.bottom() - 4.0), Vec2::new(rect.width(), 4.0));
    let split = bar.left() + bar.width() * frac;
    painter.rect_filled(Rect::from_min_max(bar.min, Pos2::new(split, bar.bottom())), CornerRadius::same(2), theme::UP);
    painter.rect_filled(Rect::from_min_max(Pos2::new(split, bar.top()), bar.max), CornerRadius::same(2), theme::DOWN);
}

fn pressure_cell(ui: &mut egui::Ui, snap: &LiveSnapshot) {
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click());
    let inner = rect.shrink2(Vec2::new(theme::SPACE_S, 10.0));
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_S), theme::BG_CARD);
    }
    let Some(flow) = snap.flow.as_ref().filter(|f| f.up + f.down > 0) else {
        ui.painter().text(inner.left_top(), Align2::LEFT_TOP, "Pressure 5m", theme::font(TOP_LABEL), theme::TEXT_MUTED);
        ui.painter().text(inner.left_bottom(), Align2::LEFT_BOTTOM, theme::PLACEHOLDER, theme::font(TOP_VALUE), theme::TEXT_MUTED);
        return;
    };
    let label = ui.painter().text(inner.left_top(), Align2::LEFT_TOP, "Pressure 5m", theme::font(TOP_LABEL), theme::TEXT_MUTED);
    if let Some(a) = flow.activity {
        // The pace pill: busy in amber, quiet in grey (B1.9a).
        let (word, color) = match pace(a) {
            Pace::Busy => ("busy", theme::WARNING),
            Pace::Normal => ("normal", theme::TEXT_SECONDARY),
            Pace::Quiet => ("quiet", theme::TEXT_MUTED),
        };
        ui.painter().text(Pos2::new(label.right() + 6.0, label.top()), Align2::LEFT_TOP, format!("{word} {a:.1}×"), theme::font_semibold(TOP_LABEL), color);
    }
    let buy = flow.buy_pct;
    split_bar(ui, inner, &format!("Buy {buy:.0}%"), buy, &format!("{:.0}% Sell", 100.0 - buy));
    if resp.clicked() {
        widgets::toggle_popover(ui.ctx(), "pressure");
    }
    let flow = flow.clone();
    widgets::popover(ui.ctx(), "pressure", rect, 300.0, |ui| pressure_card(ui, &flow));
}

fn pressure_card(ui: &mut egui::Ui, flow: &TickFlow) {
    card_title(ui, "Buy vs sell pressure");
    card_read(ui, &pressure_read(flow.buy_pct, flow.activity));
    rows(ui, "pressure_rows", &[
        ("Price moved up", format!("{} times", flow.up)),
        ("Price moved down", format!("{} times", flow.down)),
        ("Net move", theme::fmt_signed_money(flow.moved)),
        ("Ticks a minute now", format!("{:.1}", flow.per_min)),
        ("Ticks a minute last hour", format!("{:.1}", flow.typical_per_min)),
    ]);
    card_note(ui, "Counted from every price tick in the last 5 minutes from MetaTrader 5. A tick up means buyers paid more; a tick down means sellers accepted less. Your broker shares price changes only, so this shows who is pushing, and the order sizes stay hidden.");
    card_tip(ui, "Strong pressure (60% or more one way) during a busy market often means a move is underway. Near 50% the price usually chops. Confirm it on the chart before acting.");
}

fn traders_cell(ui: &mut egui::Ui, snap: &LiveSnapshot) {
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click());
    let inner = rect.shrink2(Vec2::new(theme::SPACE_S, 10.0));
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_S), theme::BG_CARD);
    }
    ui.painter().text(inner.left_top(), Align2::LEFT_TOP, "Traders", theme::font(TOP_LABEL), theme::TEXT_MUTED);
    let Some(r) = snap.retail.clone() else {
        ui.painter().text(inner.left_bottom(), Align2::LEFT_BOTTOM, theme::PLACEHOLDER, theme::font(TOP_VALUE), theme::TEXT_MUTED);
        return;
    };
    split_bar(ui, inner, &format!("Long {:.0}%", r.long_pct), r.long_pct, &format!("{:.0}% Short", r.short_pct));
    if resp.clicked() {
        widgets::toggle_popover(ui.ctx(), "traders");
    }
    let tz = snap.config.timezone_offset_mins;
    widgets::popover(ui.ctx(), "traders", rect, 300.0, |ui| traders_card(ui, &r, tz));
}

fn traders_card(ui: &mut egui::Ui, r: &RetailSentiment, tz: i32) {
    card_title(ui, "Retail traders on gold");
    card_read(ui, traders_read(r.long_pct));
    let mut brokers = r.brokers.clone();
    brokers.sort_by(|a, b| b.1.total_cmp(&a.1));
    let rows_: Vec<(&str, String)> = brokers.iter().map(|(name, pct)| (name.as_str(), format!("{pct:.0}% long"))).collect();
    rows(ui, "traders_rows", &rows_);
    let updated = if r.formed_utc > 0 { format!(" Updated {}.", clock(r.formed_utc, tz)) } else { String::new() };
    card_note(ui, &format!(
        "Share of retail traders holding gold long (betting up) vs short (betting down), averaged by {} across {} brokers.{updated}",
        r.source,
        r.brokers.len(),
    ));
    card_tip(ui, "The crowd is often wrong at extremes. Above 70% long, price tends to fall and shake them out. Above 70% short, it tends to rise. Treat it as a warning sign, and keep it out of the entry signal.");
}

// ---------------------------------------------------------------------------------------------
// Outlook (B1.10), next big report, MCP (B1.11), Guard, More
// ---------------------------------------------------------------------------------------------

fn outlook_cell(ui: &mut egui::Ui, o: Option<&SwingEstimate>, active_tab: &mut DeskTab) {
    let value = o
        .map(|o| format!("${} \u{2013} ${}", theme::fmt_price(o.likely_low).trim_end_matches(".00"), theme::fmt_price(o.likely_high).trim_end_matches(".00")))
        .unwrap_or_else(|| theme::PLACEHOLDER.into());
    let resp = arrow_cell(ui, "Next 4 hours likely", &value, if o.is_some() { theme::GOLD } else { theme::TEXT_MUTED }, None);
    if resp.on_hover_text("Click for an explanation").clicked() {
        *active_tab = DeskTab::Market;
    }
}

fn countdown_cell(ui: &mut egui::Ui, snap: &LiveSnapshot, now: i64) {
    let next = snap.news.upcoming(now).into_iter().find(|e| e.event.importance >= 3 && e.event.time_utc >= now);
    let rect = ui.max_rect();
    let pill = Rect::from_center_size(rect.center(), Vec2::new(rect.width() - 4.0, theme::CONTROL_H + 4.0));
    let painter = ui.painter_at(rect);
    let (text, color, tip) = match &next {
        Some(e) => (countdown_text(&crate::explain::short_name(&e.plain_name), e.event.time_utc - now), theme::NEWS_BIG, format!("Next big report: {}", e.plain_name)),
        None => ("No big report this week".to_string(), theme::TEXT_MUTED, "No high-impact report is due this week".to_string()),
    };
    painter.rect_filled(pill, CornerRadius::same(theme::RADIUS_S), if next.is_some() { color.gamma_multiply(0.16) } else { theme::BG_CARD });
    // A clock: a ring and two hands.
    let c = Pos2::new(pill.left() + 14.0, pill.center().y);
    let s = Stroke::new(1.2_f32, color);
    painter.circle_stroke(c, 5.0, s);
    painter.line_segment([c, c + Vec2::new(0.0, -3.0)], s);
    painter.line_segment([c, c + Vec2::new(2.5, 0.0)], s);
    painter.with_clip_rect(pill.shrink(2.0)).text(Pos2::new(pill.left() + 26.0, pill.center().y), Align2::LEFT_CENTER, text, theme::font(TOP_LABEL), color);
    ui.interact(pill, ui.id().with("countdown"), egui::Sense::hover()).on_hover_text(tip);
}

pub fn mcp_text(connected: bool) -> (&'static str, &'static str) {
    if connected {
        ("Connected", "An AI client has the Aurum data server open, so an AI chat can read prices and news from here.")
    } else {
        ("Not connected", "No AI client has the Aurum data server open. Add Aurum's MCP config (Settings tab) to your AI client, then start a chat that can use it.")
    }
}

fn mcp_cell(ui: &mut egui::Ui, snap: &LiveSnapshot, now: i64) {
    let connected = mcp_connected(snap.mcp_seen_utc, now);
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click());
    let fill = if resp.hovered() { theme::BG_CARD } else { Color32::TRANSPARENT };
    let chip = Rect::from_center_size(rect.center(), Vec2::new(rect.width() - 4.0, theme::CONTROL_H));
    ui.painter().rect_filled(chip, CornerRadius::same(theme::RADIUS_S), fill);
    let dot = Pos2::new(chip.left() + 12.0, chip.center().y);
    ui.painter().circle_filled(dot, 4.0, if connected { theme::UP } else { theme::TEXT_MUTED });
    ui.painter().text(Pos2::new(dot.x + 9.0, dot.y), Align2::LEFT_CENTER, "MCP", theme::font_semibold(TOP_LABEL), if connected { theme::UP } else { theme::TEXT_SECONDARY });
    let resp = resp.on_hover_text(if connected { "The AI data connection is live" } else { "The AI data connection is not running" });
    if resp.clicked() {
        widgets::toggle_popover(ui.ctx(), "mcp");
    }
    let tz = snap.config.timezone_offset_mins;
    let seen = snap.mcp_seen_utc;
    widgets::popover(ui.ctx(), "mcp", rect, 280.0, |ui| {
        let (head, text) = mcp_text(connected);
        card_title(ui, head);
        card_read(ui, text);
        if let Some(t) = seen {
            card_note(ui, &format!("Last seen {}", clock(t, tz)));
        }
    });
}

fn guard_chip(ui: &mut egui::Ui, snap: &LiveSnapshot, active_tab: &mut DeskTab) {
    let Some(ref g) = snap.guard else { return };
    let (label, fg, bg) = match g.state {
        GuardStateKind::Open => (
            match g.peak_lock_floor {
                Some(fl) => {
                    let v = fl.get();
                    let amt = if v < 0.0 { format!("\u{2212}${:.0}", -v) } else { format!("+${v:.0}") };
                    format!("GUARD \u{b7} Floor {amt}")
                }
                None => "GUARD OPEN".into(),
            },
            theme::UP,
            theme::UP_BG,
        ),
        GuardStateKind::TargetReached => (format!("TARGET HIT (+${:.0})", g.realized_today), theme::GOLD, theme::GOLD_BG),
        GuardStateKind::Cooldown => (format!("COOLDOWN {}", theme::fmt_duration(g.cooldown_remaining_secs)), theme::WARNING, theme::WARNING_BG),
        GuardStateKind::Locked => ("LOCKED TODAY".into(), theme::DOWN, theme::DOWN_BG),
    };
    let _ = bg;
    // Outlined in the state's colour, with the Guard's shield before the words.
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click());
    let chip = Rect::from_center_size(rect.center(), Vec2::new(rect.width() - 2.0, theme::CONTROL_H + 4.0));
    let painter = ui.painter_at(rect);
    let fill = if resp.hovered() { fg.gamma_multiply(0.12) } else { Color32::TRANSPARENT };
    painter.rect(chip, CornerRadius::same(theme::RADIUS_S), fill, Stroke::new(1.0_f32, fg), StrokeKind::Inside);
    let font = theme::font_semibold(TOP_LABEL);
    let w = painter.layout_no_wrap(label.clone(), font.clone(), fg).size().x + 16.0;
    let x = chip.center().x - w / 2.0;
    widgets::shield(&painter, Pos2::new(x + 5.0, chip.center().y), fg);
    painter.text(Pos2::new(x + 16.0, chip.center().y), Align2::LEFT_CENTER, label, font, fg);
    if resp.on_hover_text("Open the Guard tab").clicked() {
        *active_tab = DeskTab::Guard;
    }
}

#[allow(clippy::too_many_arguments)]
fn more_cell(ui: &mut egui::Ui, snap: &LiveSnapshot, view: &account::AccountView, hidden: &[Item], span: &mut Option<ChartSpan>, active_tab: &mut DeskTab, dock_tab: &mut DockTab, now: i64) {
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click());
    let chip = Rect::from_center_size(rect.center(), Vec2::new(rect.width() - 4.0, theme::CONTROL_H + 4.0));
    ui.painter().rect(chip, CornerRadius::same(theme::RADIUS_S), if resp.hovered() { theme::BG_RAISED } else { theme::BG_CARD }, Stroke::new(1.0_f32, theme::BORDER), StrokeKind::Inside);
    ui.painter().text(chip.center(), Align2::CENTER_CENTER, "More", theme::font_semibold(TOP_LABEL), theme::TEXT_SECONDARY);
    if resp.clicked() {
        widgets::toggle_popover(ui.ctx(), "more");
    }
    let tz = snap.config.timezone_offset_mins;
    // Anchored on the button itself; the card is kept on screen, so it opens leftwards.
    widgets::popover(ui.ctx(), "more", rect, 240.0, |ui| {
        // The hidden items, in strip order, each in a row of the strip's height.
        let order = [
            Item::Week,
            Item::Pressure,
            Item::Traders,
            Item::Outlook,
            Item::Countdown,
            Item::Balance,
            Item::Equity,
            Item::Margin,
            Item::Open,
            Item::Mcp,
        ];
        let max_h = (ui.ctx().screen_rect().height() - 96.0).max(200.0);
        egui::ScrollArea::vertical().id_salt("more_popover_scroll").max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
            for item in order.into_iter().filter(|i| hidden.contains(i)) {
                let size = Vec2::new(240.0, theme::TOP_STRIP_H);
                ui.allocate_ui(size, |ui| {
                    ui.set_min_size(size);
                    match item {
                        Item::Week => period(ui, snap, span, Period::Week, now, tz),
                        Item::Pressure => pressure_cell(ui, snap),
                        Item::Traders => traders_cell(ui, snap),
                        Item::Outlook => outlook_cell(ui, snap.outlook_4h.as_ref(), active_tab),
                        Item::Countdown => countdown_cell(ui, snap, now),
                        Item::Mcp => mcp_cell(ui, snap, now),
                        Item::Balance => account::top_cell(ui, view, 0, dock_tab),
                        Item::Equity => account::top_cell(ui, view, 1, dock_tab),
                        Item::Margin => account::top_cell(ui, view, 2, dock_tab),
                        Item::Open => account::top_cell(ui, view, 4, dock_tab),
                    }
                });
            }
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Pop-over card parts (B1.7: title, read sentence, rows, note, tip)
// ---------------------------------------------------------------------------------------------

fn card_title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::font_semibold(theme::FONT_TITLE)).color(theme::TEXT));
    ui.add_space(4.0);
}

fn card_read(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(theme::FONT_BODY).color(theme::TEXT));
    ui.add_space(8.0);
}

fn rows(ui: &mut egui::Ui, id: &str, rows: &[(&str, String)]) {
    egui::Grid::new(id).num_columns(2).spacing([theme::SPACE_M, 6.0]).show(ui, |ui| {
        for (k, v) in rows {
            ui.label(RichText::new(*k).color(theme::TEXT_SECONDARY));
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(v).font(theme::font_numbers(theme::FONT_BODY)));
            });
            ui.end_row();
        }
    });
    ui.add_space(8.0);
}

fn card_note(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
    ui.add_space(4.0);
}

fn card_tip(ui: &mut egui::Ui, text: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(RichText::new("Tip").strong().size(theme::FONT_SMALL).color(theme::GOLD));
        ui.label(RichText::new(text).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY));
    });
}

/// `HH:MM` at the configured offset.
fn clock(utc: i64, tz_offset_mins: i32) -> String {
    let off = FixedOffset::east_opt(tz_offset_mins * 60).unwrap_or(FixedOffset::east_opt(0).unwrap());
    off.timestamp_opt(utc, 0).single().map_or_else(|| theme::PLACEHOLDER.into(), |d| d.format("%H:%M").to_string())
}

/// A toggle chip for the chart toolbar.
pub fn toggle_chip(ui: &mut egui::Ui, label: &str, flag: &mut bool, accent: Color32) {
    // Outlined in its colour while on; a dashed outline and muted words while off (the dock's
    // look for a control that is not acting, Mulla's pick for the chart, 2026-12-11).
    let on = *flag;
    let btn = egui::Button::new(RichText::new(label).color(if on { accent } else { theme::TEXT_MUTED }))
        .fill(Color32::TRANSPARENT)
        .stroke(if on { Stroke::new(1.0_f32, accent) } else { Stroke::NONE });
    let resp = ui.add(btn);
    if !on {
        let r = resp.rect.shrink(0.5);
        let points = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        crate::ui::chart::overlays::draw::dashed_polyline(ui.painter(), &points, 4.0, 3.0, Stroke::new(1.0_f32, theme::BORDER_POPOVER));
    }
    if resp.clicked() {
        *flag = !*flag;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_price_line_and_the_report_pill_read_plainly() {
        assert_eq!(ask_line(3773.6, 0.14), "Ask 3,773.60 \u{b7} spread 0.140");
        assert_eq!(countdown_text("US Inflation", 168), "US Inflation in 2m 48s");
    }

    #[test]
    fn the_price_arrow_follows_the_last_tick_that_moved() {
        // The first price has no direction; a rise points up; the same price keeps the last
        // direction; a fall points down.
        let a = tick_dir(None, 3773.46);
        assert_eq!(a, (3773.46, None));
        let b = tick_dir(Some(a), 3773.50);
        assert_eq!(b, (3773.50, Some(true)));
        assert_eq!(tick_dir(Some(b), 3773.50), (3773.50, Some(true)));
        assert_eq!(tick_dir(Some(b), 3773.41), (3773.41, Some(false)));
    }

    #[test]
    fn every_item_fits_at_full_width() {
        assert!(full_width() <= FULL_WIDTH, "the strip needs {} px", full_width());
        assert!(hidden_items(FULL_WIDTH).is_empty());
        // Mulla's window shows everything.
        assert!(hidden_items(2560.0).is_empty());
    }

    #[test]
    fn items_hide_in_the_fixed_order_and_today_pl_never_hides() {
        // Just below full width one hides, Traders first.
        assert_eq!(hidden_items(FULL_WIDTH - 1.0), [Item::Traders]);
        // The market items go before the account's; the order never changes.
        assert_eq!(HIDE_ORDER[..5], [Item::Traders, Item::Pressure, Item::Countdown, Item::Mcp, Item::Week]);
        for w in (1100..FULL_WIDTH as i32).step_by(7) {
            let h = hidden_items(w as f32);
            assert_eq!(h[..], HIDE_ORDER[..h.len()], "at {w} px");
        }
        // Today P/L has no place in the order: it shows at every width.
        assert!(HIDE_ORDER.iter().all(|i| item_width(*i) > 0.0));
        assert_eq!(HIDE_ORDER.len(), 10);
    }

    #[test]
    fn what_hides_leaves_room_for_the_rest() {
        for w in (1100..FULL_WIDTH as i32).step_by(7) {
            let hidden = hidden_items(w as f32);
            let used = full_width() + GAP + MORE_W - hidden.iter().map(|i| item_width(*i) + GAP).sum::<f32>();
            assert!(used <= w as f32, "at {w} px the strip needs {used}");
        }
    }

    #[test]
    fn spread_reads_by_state() {
        assert_eq!(spread_read(SpreadState::Normal), "The spread is normal right now.");
        assert_eq!(spread_read(SpreadState::Wider), "The spread is a bit wider than usual.");
        assert!(spread_read(SpreadState::Wide).starts_with("The spread is much wider than usual."));
        assert_eq!(spread_word(SpreadState::Wide).map(|w| w.0), Some("wide"));
        assert_eq!(spread_word(SpreadState::Normal), None);
    }

    #[test]
    fn pressure_reads_at_its_thresholds() {
        // Within 6 points of even.
        assert!(pressure_read(55.9, Some(1.0)).starts_with("Buyers and sellers are about even."));
        assert!(pressure_read(44.1, Some(2.0)).starts_with("Buyers and sellers are about even."));
        // 6 to 12 points: slightly; 12 and more: clearly.
        assert_eq!(pressure_read(56.0, Some(1.0)), "Buyers are slightly in control of the last 5 minutes.");
        assert_eq!(pressure_read(38.0, Some(1.0)), "Sellers are clearly in control of the last 5 minutes.");
        // Pace: busy from 1.5, quiet up to 0.6.
        assert!(pressure_read(70.0, Some(1.5)).ends_with("Activity is high, so the push has weight behind it."));
        assert!(pressure_read(70.0, Some(0.6)).ends_with("Activity is low, so the push is light."));
        assert!(pressure_read(70.0, Some(0.61)).ends_with("of the last 5 minutes."));
        assert_eq!((pace(1.49), pace(1.5), pace(0.6), pace(0.61)), (Pace::Normal, Pace::Busy, Pace::Quiet, Pace::Normal));
    }

    #[test]
    fn traders_read_at_their_thresholds() {
        assert!(traders_read(70.0).starts_with("Most traders are long."));
        assert!(traders_read(69.9).starts_with("The crowd leans long"));
        assert!(traders_read(58.0).starts_with("The crowd leans long"));
        assert!(traders_read(57.9).starts_with("The crowd is split."));
        assert!(traders_read(42.1).starts_with("The crowd is split."));
        assert!(traders_read(42.0).starts_with("The crowd leans short"));
        assert!(traders_read(30.1).starts_with("The crowd leans short"));
        assert!(traders_read(30.0).starts_with("Most traders are short."));
    }

    #[test]
    fn the_24h_text_and_the_mcp_words() {
        // The arrow says up or down (Mulla's mix, 2026-12-11), so the 24h text is the amount.
        assert_eq!(change_text(12.34), "$12.34");
        assert_eq!(change_text(-1.2), "$1.20");
        assert_eq!((change_arrow(Some(0.5)), change_arrow(Some(-0.5)), change_arrow(Some(0.0)), change_arrow(None)), (Some(true), Some(false), None, None));
        assert_eq!(mcp_text(true).0, "Connected");
        assert_eq!(mcp_text(false).0, "Not connected");
    }
}
