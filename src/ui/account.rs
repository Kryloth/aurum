//! The account's figures (design "Account strip", parity B1.8a-e): Balance | Equity | Free
//! margin | Today P/L | Open, each a fixed cell that opens its card. Since Mulla's pick "B"
//! (2026-12-12) they sit in the top strip as plain columns, Today P/L as an edged tile.
//! Figures follow the live tick (B1.8): equity, floating and free margin shift by the difference
//! between the tick-computed profit and the server's, and the margin level is recomputed.
//! Account figures use the account's currency; gold moves stay in `$`.

use crate::engine::LiveSnapshot;
use crate::model::{AccountInfo, AccountTrade, Price};
use crate::ui::chart::overlays::order_lines::live_profit;
use crate::ui::shell::DockTab;
use crate::ui::theme;
use crate::ui::widgets;
use egui::{Align2, Color32, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Vec2};

/// Pop-over ids of the account strip cells, in order.
pub const ACCOUNT_POPOVERS: [&str; 5] = ["balance", "equity", "margin", "today", "open"];

/// The account as of the live tick.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveAccount {
    pub balance: f64,
    pub equity: f64,
    pub floating: f64,
    pub margin_free: f64,
    pub margin_used: f64,
    /// Equity over used margin, in percent, one decimal; `None` with no margin in use.
    pub margin_level: Option<f64>,
}

/// `a` moved to the live quote: each position on `symbol` is valued at the quote (the same figure
/// as its row and its chart line), and the difference from the server's figure moves floating,
/// equity and free margin together. Without a quote or a value per lot, the server's figures.
pub fn live_account(a: &AccountInfo, positions: &[AccountTrade], symbol: &str, quote: Option<(Price, Price)>, value_per_lot: Option<f64>) -> LiveAccount {
    let diff: f64 = match (quote, value_per_lot.filter(|v| v.is_finite() && *v > 0.0)) {
        (Some(_), Some(value_per_lot)) => positions
            .iter()
            .filter(|p| p.symbol == symbol && p.profit.is_some())
            .map(|p| live_profit(p, quote, value_per_lot).get() - (p.profit.unwrap_or(0.0) + p.swap))
            .sum(),
        _ => 0.0,
    };
    let equity = a.equity + diff;
    LiveAccount {
        balance: a.balance,
        equity,
        floating: a.floating + diff,
        margin_free: a.margin_free + diff,
        margin_used: a.margin_used,
        margin_level: (a.margin_used > 0.0).then(|| (equity / a.margin_used * 1000.0).round() / 10.0),
    }
}

/// Margin level colours: red below 150%, amber below 300% (B1.8c).
pub fn margin_tone(level: Option<f64>) -> Color32 {
    match level {
        Some(l) if l < 150.0 => theme::DOWN,
        Some(l) if l < 300.0 => theme::WARNING,
        _ => theme::TEXT,
    }
}

/// The edge of a tile whose figure carries no direction (Balance, a flat or unknown value).
pub const TILE_NEUTRAL: Color32 = theme::BORDER_POPOVER;

/// A tile's edge colour from its value's colour (Mulla's pick, "Edged tiles", 2026-12-11): up and
/// down keep theirs; Free margin (`margin`) shows green when safe and keeps its warnings.
pub fn tile_edge(value_color: Color32, margin: bool) -> Color32 {
    match value_color {
        c if c == theme::UP || c == theme::DOWN || c == theme::WARNING => c,
        c if margin && c == theme::TEXT => theme::UP,
        _ => TILE_NEUTRAL,
    }
}

/// The broker's stop-out sentence (B1.8c), exact when it uses percent levels.
pub fn stop_text(a: &AccountInfo) -> String {
    if a.stop_mode_pct != Some(true) {
        return "If the margin level falls to your broker's stop-out level, it starts closing trades automatically.".into();
    }
    let out = if a.stop_out > 0.0 {
        format!("at {:.0}% it starts closing your trades automatically", a.stop_out)
    } else {
        "at 0% it closes your trades automatically, which means equity is used up".into()
    };
    format!("Your broker warns at {:.0}% margin level (margin call), and {out}.", a.margin_call)
}

/// Equity at the margin call (used margin x call %), the room left to it, and whether it is
/// reached; only for a broker with percent levels and margin in use.
pub fn margin_call_estimate(a: &AccountInfo, live: &LiveAccount) -> Option<(f64, f64, bool)> {
    if a.stop_mode_pct != Some(true) || live.margin_used <= 0.0 {
        return None;
    }
    let at_call = live.margin_used * a.margin_call / 100.0;
    Some((at_call, (live.equity - at_call).max(0.0), live.equity <= at_call))
}

/// A margin level as the strip shows it: `4,230%`.
pub fn level_text(level: f64) -> String {
    format!("{}%", theme::fmt_count(level.round() as i64))
}

/// Open profit as a share of equity now, in percent.
pub fn open_pct(live: &LiveAccount) -> Option<f64> {
    (live.equity > 0.0).then(|| live.floating / live.equity * 100.0)
}

/// Money in the account's currency: `$1,234.56` for dollars, `1,234.56 EUR` otherwise.
pub fn cash(v: f64, cur: &str) -> String {
    if cur.is_empty() || cur == "USD" {
        theme::fmt_money(v)
    } else {
        format!("{} {cur}", theme::fmt_price(v))
    }
}

pub fn signed_cash(v: f64, cur: &str) -> String {
    if cur.is_empty() || cur == "USD" {
        theme::fmt_signed_money(v)
    } else {
        format!("{} {cur}", theme::fmt_signed(v))
    }
}

fn signed_pct(v: f64) -> String {
    format!("{}%", theme::fmt_signed(v))
}

fn tone(v: f64) -> Color32 {
    if v > 0.0 {
        theme::UP
    } else if v < 0.0 {
        theme::DOWN
    } else {
        theme::TEXT
    }
}

/// The rows of the Today card (B1.8d): the midnight figures only when known, deposits only when
/// there were any.
pub fn today_rows(a: &AccountInfo, live: &LiveAccount) -> Vec<(&'static str, String)> {
    let cur = a.currency.as_str();
    let mut rows = vec![
        ("Closed trades", signed_cash(a.realized_today, cur)),
        ("Floating now", signed_cash(live.floating, cur)),
        ("Floating at midnight", a.floating_at_start.map_or_else(|| theme::PLACEHOLDER.into(), |f| signed_cash(f, cur))),
    ];
    if let Some(start) = a.start_equity {
        rows.push(("Account at midnight", cash(start, cur)));
    }
    if a.moved_cash_today != 0.0 {
        rows.push(("Deposits / withdrawals", signed_cash(a.moved_cash_today, cur)));
    }
    rows
}

/// The Open card's counts (B1.8e): sells and buys with their lots, and waiting orders.
pub fn open_rows(positions: &[AccountTrade], pending: usize) -> Vec<(&'static str, String)> {
    let side = |sell: bool| {
        let list: Vec<&AccountTrade> = positions.iter().filter(|p| p.side.starts_with("sell") == sell).collect();
        let lots: f64 = list.iter().map(|p| p.volume.get()).sum();
        format!("{} · {lots:.2} lots", list.len())
    };
    vec![("Sells", side(true)), ("Buys", side(false)), ("Waiting orders", pending.to_string())]
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// One account figure: its label, its value and colour, and a small figure after it.
pub struct Figure {
    pub label: String,
    pub value: String,
    pub color: Color32,
    pub extra: Option<(String, Color32)>,
}

/// The account as the top strip shows it, worked out once a frame.
pub struct AccountView<'a> {
    acct: Option<&'a AccountInfo>,
    live: Option<LiveAccount>,
    positions: &'a [AccountTrade],
    pending: usize,
    pub figures: [Figure; 5],
}

pub fn account_view(snap: &LiveSnapshot) -> AccountView<'_> {
    let desk = snap.desk.as_ref();
    let acct = desk.and_then(|d| d.account.as_ref());
    let positions: &[AccountTrade] = desk.map_or(&[], |d| &d.positions);
    let pending = desk.map_or(0, |d| d.orders.len());
    let quote = snap.tick.as_ref().map(|t| (Price::new(t.bid), Price::new(t.ask)));
    let symbol = desk.map_or("", |d| d.symbol.as_str());
    let per_lot = desk.and_then(|d| d.spec.as_ref()).map(|s| s.value_per_lot);
    let live = acct.map(|a| live_account(a, positions, symbol, quote, per_lot));
    let cur = acct.map_or("", |a| a.currency.as_str());
    let fig = |label: &str, value: String, color: Color32, extra: Option<(String, Color32)>| Figure { label: label.into(), value, color, extra };
    let none = |label: &str| fig(label, theme::PLACEHOLDER.into(), theme::TEXT_MUTED, None);
    // The Open cell names its count in the label ("Open 3"), so the floating total fits under it.
    let figures = match (acct, &live) {
        (Some(a), Some(l)) => [
            fig("Balance", cash(l.balance, cur), theme::TEXT, None),
            fig("Equity", cash(l.equity, cur), tone(l.equity - l.balance), None),
            fig("Free margin", cash(l.margin_free, cur), margin_tone(l.margin_level), l.margin_level.map(|m| (level_text(m), margin_tone(Some(m))))),
            fig("Today P/L", signed_cash(a.realized_today, cur), tone(a.realized_today), a.today_pct.map(|p| (signed_pct(p), tone(p)))),
            if positions.is_empty() {
                fig(&format!("Open {}", positions.len()), "No trades".into(), theme::TEXT_MUTED, None)
            } else {
                fig(&format!("Open {}", positions.len()), signed_cash(l.floating, cur), tone(l.floating), open_pct(l).map(|p| (signed_pct(p), tone(p))))
            },
        ],
        _ => [none("Balance"), none("Equity"), none("Free margin"), none("Today P/L"), none("Open")],
    };
    AccountView { acct, live, positions, pending, figures }
}

/// Figure `i` of `view` in the top strip: a plain column like the market's, Today P/L (3) alone
/// as a dark tile with its colour edge; a click opens its card.
pub fn top_cell(ui: &mut egui::Ui, view: &AccountView, i: usize, dock_tab: &mut DockTab) {
    use crate::ui::topbar::{TOP_LABEL, TOP_VALUE};
    let f = &view.figures[i];
    let id = ACCOUNT_POPOVERS[i];
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click());
    let painter = ui.painter_at(rect);
    let tiled = i == 3;
    let body = if tiled { rect.shrink2(Vec2::new(1.0, 9.0)) } else { rect };
    if tiled {
        let edge = if f.color == theme::UP || f.color == theme::DOWN { f.color } else { TILE_NEUTRAL };
        painter.rect_filled(body, CornerRadius { nw: 0, sw: 0, ne: 6, se: 6 }, if resp.hovered() { theme::BG_CARD } else { theme::BG_BASE });
        painter.rect_filled(Rect::from_min_size(body.min, Vec2::new(3.0, body.height())), CornerRadius::ZERO, edge);
    } else if resp.hovered() {
        painter.rect_filled(body, CornerRadius::same(theme::RADIUS_S), theme::BG_CARD);
    }
    let left = body.left() + if tiled { 12.0 } else { theme::SPACE_S };
    painter.text(Pos2::new(left, rect.center().y - 1.0), Align2::LEFT_BOTTOM, &f.label, theme::font(TOP_LABEL), theme::TEXT_MUTED);
    let v = painter.text(Pos2::new(left, rect.center().y + 2.0), Align2::LEFT_TOP, &f.value, theme::font_numbers(TOP_VALUE), f.color);
    // Today's percent beside its figure; the other cells keep theirs in the card.
    if let (true, Some((text, c))) = (tiled, &f.extra) {
        painter.text(Pos2::new(v.right() + 6.0, v.bottom() - 1.0), Align2::LEFT_BOTTOM, text, theme::font_numbers(theme::FONT_SMALL), *c);
    }
    if resp.clicked() {
        widgets::toggle_popover(ui.ctx(), id);
    }
    widgets::popover(ui.ctx(), id, resp.rect, 280.0, |ui| match (view.acct, &view.live) {
        (Some(a), Some(l)) => card(ui, id, a, l, view.positions, view.pending, dock_tab),
        _ => {
            ui.label(RichText::new("Not connected to MT5, so there is no account to show.").color(theme::TEXT_MUTED));
        }
    });
}

fn card(ui: &mut egui::Ui, id: &str, a: &AccountInfo, l: &LiveAccount, positions: &[AccountTrade], pending: usize, dock_tab: &mut DockTab) {
    let cur = a.currency.as_str();
    let level = || l.margin_level.map_or_else(|| "No trades open".to_string(), level_text);
    match id {
        "balance" => {
            title(ui, "Account");
            rows(ui, id, &[
                ("Balance", cash(l.balance, cur), theme::TEXT),
                ("Equity", cash(l.equity, cur), theme::TEXT),
                ("Open trades", signed_cash(l.floating, cur), tone(l.floating)),
                ("Free margin", cash(l.margin_free, cur), theme::TEXT),
                ("Margin level", level(), theme::TEXT),
            ]);
            note(ui, "Balance is the cash in the account from closed trades. Equity is the balance plus whatever your open trades are worth right now.");
            tip(ui, &format!("Watch equity more than balance while trades are open. {}", stop_text(a)));
        }
        "equity" => {
            title(ui, "Equity");
            rows(ui, id, &[
                ("Balance", cash(l.balance, cur), theme::TEXT),
                ("Open trades", signed_cash(l.floating, cur), tone(l.floating)),
                ("Equity", cash(l.equity, cur), theme::TEXT),
            ]);
            note(ui, "Equity is what the account is worth if you closed every trade right now: balance plus the open trades. It turns red while open trades are losing.");
            tip(ui, "Equity is the number that matters for margin. A big gap below balance means your open trades carry real risk.");
        }
        "margin" => {
            title(ui, "Free margin");
            let mut r = vec![
                ("Equity", cash(l.equity, cur), theme::TEXT),
                ("Used margin", cash(l.margin_used, cur), theme::TEXT),
                ("Free margin", cash(l.margin_free, cur), theme::TEXT),
                ("Margin level", level(), margin_tone(l.margin_level)),
            ];
            let estimate = margin_call_estimate(a, l);
            if a.stop_mode_pct == Some(true) {
                r.push(("Broker margin call", format!("{:.0}%", a.margin_call), theme::TEXT));
            }
            if let Some((at_call, room, reached)) = estimate {
                r.push(("Equity at margin call", cash(at_call, cur), theme::TEXT));
                r.push(if reached {
                    ("Loss room to margin call", "Threshold reached".into(), theme::DOWN)
                } else {
                    ("Loss room to margin call", cash(room, cur), theme::WARNING)
                });
            }
            if a.stop_mode_pct == Some(true) {
                r.push(("Broker stop out", format!("{:.0}%", a.stop_out), theme::TEXT));
            }
            rows(ui, id, &r);
            note(ui, "Free margin is the money still available to open new trades. Margin level is equity divided by the margin your trades use. Here it turns amber below 300% and red below 150% as an early warning.");
            if estimate.is_some() {
                note(ui, &format!(
                    "The estimate uses: used margin × {:.0}%. Loss room is how much more equity can fall before the margin call. It changes when used margin, trading costs, or open positions change.",
                    a.margin_call
                ));
            }
            tip(ui, &format!("{} Keep free margin comfortable so one bad move can't force a close.", stop_text(a)));
        }
        "today" => {
            title(ui, "Today since midnight");
            // Results by sign, as the old app; the account at midnight in plain text.
            let signed = |k: &str| matches!(k, "Closed trades" | "Floating now" | "Floating at midnight" | "Deposits / withdrawals");
            let value = |k: &str| match k {
                "Closed trades" => Some(a.realized_today),
                "Floating now" => Some(l.floating),
                "Floating at midnight" => a.floating_at_start,
                "Deposits / withdrawals" => Some(a.moved_cash_today),
                _ => None,
            };
            let r: Vec<(&str, String, Color32)> = today_rows(a, l)
                .into_iter()
                .map(|(k, v)| (k, v, if signed(k) { value(k).map_or(theme::TEXT_MUTED, tone) } else { theme::TEXT }))
                .collect();
            rows(ui, id, &r);
            note(ui, "Today is the result of trades closed since local midnight, the same number as History. Floating is what open trades are worth, now and at midnight, and it is not included. The percent is against the account value at midnight.");
            tip(ui, "Set a daily loss limit, for example 2% to 3%. When Today reaches it, stop for the day.");
        }
        _ => {
            title(ui, "Open trades");
            let mut r: Vec<(&str, String, Color32)> = open_rows(positions, pending).into_iter().map(|(k, v)| (k, v, theme::TEXT)).collect();
            r.push(("Worth now", signed_cash(l.floating, cur), tone(l.floating)));
            if let Some(p) = open_pct(l) {
                r.push(("Of equity now", signed_pct(p), tone(p)));
            }
            rows(ui, id, &r);
            tip(ui, "Positions on the same side add up. Five 0.10 sells move like one 0.50 sell, so size each new trade with the total in mind.");
            ui.add_space(6.0);
            if ui.button("Show in Orders").clicked() {
                *dock_tab = DockTab::Orders;
                widgets::set_open_popover(ui.ctx(), None);
            }
        }
    }
}

fn title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::font_semibold(theme::FONT_TITLE)).color(theme::TEXT));
    ui.add_space(6.0);
}

fn rows(ui: &mut egui::Ui, id: &str, rows: &[(&str, String, Color32)]) {
    egui::Grid::new(("account_rows", id)).num_columns(2).spacing([theme::SPACE_M, 6.0]).show(ui, |ui| {
        for (k, v, c) in rows {
            ui.label(RichText::new(*k).color(theme::TEXT_SECONDARY));
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(v).font(theme::font_numbers(theme::FONT_BODY)).color(*c));
            });
            ui.end_row();
        }
    });
    ui.add_space(8.0);
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(theme::FONT_SMALL).color(theme::TEXT_MUTED));
    ui.add_space(4.0);
}

fn tip(ui: &mut egui::Ui, text: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(RichText::new("Tip").strong().size(theme::FONT_SMALL).color(theme::GOLD));
        ui.label(RichText::new(text).size(theme::FONT_SMALL).color(theme::TEXT_SECONDARY));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Lots;
    use crate::ui::chart::overlays::order_lines::tests::trade;

    fn account() -> AccountInfo {
        serde_json::from_value(serde_json::json!({
            "connected": true, "login": 1, "server": "s", "currency": "USD", "trade_allowed": true,
            "balance": 1000.0, "equity": 1020.0, "floating": 20.0, "margin_free": 900.0, "margin_used": 120.0,
            "margin_level": 850.0, "margin_call": 100.0, "stop_out": 50.0, "realized_today": 12.5,
            "moved_cash_today": 0.0, "start_balance": 987.5, "today_pct": 1.25, "closed_count_today": 1,
            "wins_today": 1, "losses_today": 0, "last_loss_utc": 0, "consecutive_losses": 0, "intraday_curve": [],
            "stop_mode_pct": true
        }))
        .unwrap()
    }

    #[test]
    fn the_account_follows_the_live_tick() {
        // A buy of 0.05 at 3,770.20 the server last valued at +$15.00; at the bid 3,773.46 it is
        // worth (3,773.46 - 3,770.20) x 0.05 x 100 = $16.30, so everything moves up $1.30.
        let mut p = trade(1, "buy", "position", 0.05, 3770.20, 0.0, 0.0);
        p.profit = Some(15.0);
        let quote = Some((Price::new(3773.46), Price::new(3773.60)));
        let l = live_account(&account(), &[p.clone()], "XAUUSD247", quote, Some(100.0));
        assert!((l.equity - 1021.30).abs() < 1e-9 && (l.floating - 21.30).abs() < 1e-9 && (l.margin_free - 901.30).abs() < 1e-9, "{l:?}");
        // Margin level: 1,021.30 / 120 = 851.08%, to one decimal 851.1.
        assert_eq!(l.margin_level, Some(851.1));
        // Another symbol, or no quote: the server's figures.
        let mut other = p.clone();
        other.symbol = "EURUSD".into();
        assert_eq!(live_account(&account(), &[other], "XAUUSD247", quote, Some(100.0)).equity, 1020.0);
        assert_eq!(live_account(&account(), &[p.clone()], "XAUUSD247", None, Some(100.0)).equity, 1020.0);
        // No value per lot (no symbol spec yet): no shift, as the old app.
        assert_eq!(live_account(&account(), &[p], "XAUUSD247", quote, None).equity, 1020.0);
        // No margin in use: no level.
        let mut flat = account();
        flat.margin_used = 0.0;
        assert_eq!(live_account(&flat, &[], "XAUUSD247", quote, Some(100.0)).margin_level, None);
    }

    #[test]
    fn margin_levels_have_thousands_separators() {
        assert_eq!(level_text(4230.4), "4,230%");
        assert_eq!(level_text(851.1), "851%");
    }

    #[test]
    fn each_tile_edge_says_how_its_cell_stands() {
        // Up and down keep their colours; a flat or unknown value gets the neutral edge.
        assert_eq!(tile_edge(theme::UP, false), theme::UP);
        assert_eq!(tile_edge(theme::DOWN, false), theme::DOWN);
        assert_eq!(tile_edge(theme::TEXT, false), TILE_NEUTRAL);
        assert_eq!(tile_edge(theme::TEXT_MUTED, false), TILE_NEUTRAL);
        // Free margin: safe is green, its warnings keep their amber and red; no account, neutral.
        assert_eq!(tile_edge(margin_tone(Some(4230.0)), true), theme::UP);
        assert_eq!(tile_edge(margin_tone(Some(200.0)), true), theme::WARNING);
        assert_eq!(tile_edge(margin_tone(Some(120.0)), true), theme::DOWN);
        assert_eq!(tile_edge(theme::TEXT_MUTED, true), TILE_NEUTRAL);
    }

    #[test]
    fn margin_colours_at_their_thresholds() {
        assert_eq!(margin_tone(Some(149.9)), theme::DOWN);
        assert_eq!(margin_tone(Some(150.0)), theme::WARNING);
        assert_eq!(margin_tone(Some(299.9)), theme::WARNING);
        assert_eq!(margin_tone(Some(300.0)), theme::TEXT);
        assert_eq!(margin_tone(None), theme::TEXT);
    }

    #[test]
    fn the_stop_out_sentence_and_the_margin_call_estimate() {
        let a = account();
        assert_eq!(stop_text(&a), "Your broker warns at 100% margin level (margin call), and at 50% it starts closing your trades automatically.");
        let mut zero = a.clone();
        zero.stop_out = 0.0;
        assert!(stop_text(&zero).ends_with("at 0% it closes your trades automatically, which means equity is used up."));
        let mut unknown = a.clone();
        unknown.stop_mode_pct = None;
        assert!(stop_text(&unknown).starts_with("If the margin level falls to your broker's stop-out level"));
        assert_eq!(margin_call_estimate(&unknown, &live_account(&unknown, &[], "", None, None)), None);
        // Used margin 120 at a 100% call: equity at the call is 120, so 1,020 leaves 900 of room.
        let l = live_account(&a, &[], "", None, None);
        assert_eq!(margin_call_estimate(&a, &l), Some((120.0, 900.0, false)));
        let under = LiveAccount { equity: 100.0, ..l };
        assert_eq!(margin_call_estimate(&a, &under), Some((120.0, 0.0, true)));
    }

    #[test]
    fn the_today_card_shows_what_is_known() {
        let mut a = account();
        let l = live_account(&a, &[], "", None, None);
        fn keys(rows: Vec<(&'static str, String)>) -> Vec<&'static str> {
            rows.into_iter().map(|r| r.0).collect()
        }
        // Midnight figures unknown, no deposits: only the first three rows, midnight shown as "-".
        assert_eq!(keys(today_rows(&a, &l)), ["Closed trades", "Floating now", "Floating at midnight"]);
        assert_eq!(today_rows(&a, &l)[2].1, "-");
        a.floating_at_start = Some(-4.2);
        a.start_equity = Some(983.3);
        a.moved_cash_today = 250.0;
        let rows = today_rows(&a, &l);
        assert_eq!(keys(rows.clone()), ["Closed trades", "Floating now", "Floating at midnight", "Account at midnight", "Deposits / withdrawals"]);
        assert_eq!((rows[2].1.as_str(), rows[3].1.as_str(), rows[4].1.as_str()), ("\u{2212}$4.20", "$983.30", "+$250.00"));
    }

    #[test]
    fn the_open_card_counts_each_side() {
        let mut big = trade(2, "buy", "position", 0.05, 3771.0, 0.0, 0.0);
        big.volume = Lots::new(0.10);
        let positions = [trade(1, "sell", "position", 0.03, 3779.85, 0.0, 0.0), trade(3, "sell", "position", 0.02, 3779.0, 0.0, 0.0), big];
        assert_eq!(open_rows(&positions, 1), [("Sells", "2 · 0.05 lots".to_string()), ("Buys", "1 · 0.10 lots".to_string()), ("Waiting orders", "1".to_string())]);
    }

    #[test]
    fn money_in_the_account_currency() {
        assert_eq!(cash(1234.5, "USD"), "$1,234.50");
        assert_eq!(cash(1234.5, "EUR"), "1,234.50 EUR");
        assert_eq!(signed_cash(-3.0, "EUR"), "\u{2212}3.00 EUR");
        assert_eq!(open_pct(&LiveAccount { balance: 0.0, equity: 0.0, floating: 1.0, margin_free: 0.0, margin_used: 0.0, margin_level: None }), None);
    }
}
