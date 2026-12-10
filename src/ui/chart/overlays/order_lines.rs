//! Which order lines the chart draws, as pure data (C2.20-C2.23 and the Aurum additions): entry
//! lines, merged target and stop lines with counts and sums, "Avg entry", the selected order's
//! potential ladder, a closed trade's open and close, the armed ticket's preview, and a line
//! being dragged. `orders.rs` paints them and handles the grips.

use crate::model::{AccountTrade, ClosedTrade};
use crate::order_math::{amount_at, level_for_amount, snap_to_tick, Level};
use crate::ui::theme;
use egui::Color32;

/// How a line is stroked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Solid,
    Dashed,
    Dotted,
}

/// What dragging a line's tag moves.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Grip {
    /// The target or stop of these open positions (all on one merged line).
    Positions { level: Level, tickets: Vec<i64> },
    /// The armed ticket's target or stop amount.
    Preview(Level),
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderLine {
    pub price: f64,
    pub label: String,
    pub color: Color32,
    pub style: Style,
    /// 1 or 2 px (2 for the selected order and a focused closed trade).
    pub width: f32,
    pub grip: Option<Grip>,
}

/// The armed ticket (design "Order preview"): side, lots, and the dollar amounts of the target
/// and stop it would place.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderPreview {
    pub buy: bool,
    pub lots: f64,
    pub target_usd: Option<f64>,
    pub stop_usd: Option<f64>,
}

/// The book as the chart sees it.
pub struct Book<'a> {
    /// Positions and pending orders on the chart's symbol.
    pub trades: &'a [AccountTrade],
    /// Account-currency gain per $1 move per lot.
    pub value_per_lot: f64,
    pub tick_size: f64,
    /// Live bid and ask.
    pub quote: Option<(f64, f64)>,
}

/// What the dock or History selected (resolved to its data).
#[derive(Clone, Copy)]
pub enum Focused<'a> {
    Nothing,
    Order(&'a AccountTrade),
    Closed(&'a ClosedTrade),
}

pub fn is_buy(side: &str) -> bool {
    !side.starts_with("sell")
}

pub fn is_position(t: &AccountTrade) -> bool {
    t.kind == "position"
}

/// A position's P/L at the live price, the same figure the Orders dock shows: the move to
/// the closing price (bid for a buy, ask for a sell) in cents, plus swap. Without a quote, the
/// broker's last figure.
pub fn live_profit(t: &AccountTrade, quote: Option<(f64, f64)>, value_per_lot: f64) -> f64 {
    let moved = match quote {
        Some((bid, ask)) => {
            let buy = is_buy(&t.side);
            (amount_at(buy, t.volume, t.price, if buy { bid } else { ask }, value_per_lot) * 100.0).round() / 100.0
        }
        None => t.profit.unwrap_or(0.0),
    };
    moved + t.swap
}

/// "Buy 0.05", "Sell limit 0.02".
fn side_title(side: &str, lots: f64) -> String {
    let mut s = side.to_string();
    if let Some(first) = s.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    format!("{s} {lots:.2}")
}

/// The whole-dollar step that puts at most 8 ladder lines across `span` dollars.
fn dollar_step(span: f64) -> f64 {
    [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0].into_iter().find(|s| (span / s).ceil() <= 8.0).unwrap_or(500.0)
}

/// Whole-dollar prices on the profit side of `entry` inside `lo..hi`, nearest first, at most 8
/// (C2.21).
pub fn potential_prices(entry: f64, buy: bool, lo: f64, hi: f64) -> Vec<f64> {
    let (side_lo, side_hi) = if buy { (entry, hi) } else { (lo, entry) };
    let span = side_hi - side_lo;
    if span <= 0.05 {
        return Vec::new();
    }
    let step = dollar_step(span);
    let mut out = Vec::new();
    if buy {
        let mut p = ((entry + 1e-6) / step).ceil() * step;
        while p <= side_hi + 1e-6 && out.len() < 8 {
            out.push(p);
            p += step;
        }
    } else {
        let mut p = ((entry - 1e-6) / step).floor() * step;
        while p >= side_lo - 1e-6 && out.len() < 8 {
            out.push(p);
            p -= step;
        }
    }
    out
}

/// What `t` gains moving from its entry to `to`, in cents. A target with a broker-priced
/// potential calibrates it (the account currency may not be dollars); otherwise the move times
/// lots times the value per lot.
pub fn move_profit(t: &AccountTrade, to: f64, value_per_lot: f64) -> f64 {
    let buy = is_buy(&t.side);
    let raw = match t.potential {
        Some(potential) if t.tp > 0.0 && (t.tp - t.price).abs() > 1e-9 => {
            potential * (amount_at(buy, 1.0, t.price, to, 1.0) / amount_at(buy, 1.0, t.price, t.tp, 1.0))
        }
        _ => amount_at(buy, t.volume, t.price, to, value_per_lot),
    };
    (raw * 100.0).round() / 100.0
}

/// The ticket amount a preview line dragged to `price` stands for: whole dollars, at least $1
/// (the stepper's unit and minimum).
pub fn preview_amount(p: &OrderPreview, entry: f64, level: Level, price: f64, value_per_lot: f64) -> f64 {
    let gain = amount_at(p.buy, p.lots, entry, price, value_per_lot);
    let dollars = match level {
        Level::Target => gain,
        Level::Stop => -gain,
    };
    dollars.round().max(1.0)
}

/// Where the ticket's target or stop of `dollars` would go (entry: ask for a buy, bid for a
/// sell).
pub fn preview_level(p: &OrderPreview, entry: f64, level: Level, dollars: f64, book: &Book) -> f64 {
    level_for_amount(p.buy, p.lots, entry, dollars, level, book.value_per_lot, book.tick_size)
}

/// The entry an order from the ticket would fill at.
pub fn preview_entry(p: &OrderPreview, quote: Option<(f64, f64)>) -> Option<f64> {
    quote.map(|(bid, ask)| if p.buy { ask } else { bid })
}

/// A trade's target or stop price (0 when it has none).
pub fn level_price(t: &AccountTrade, level: Level) -> f64 {
    match level {
        Level::Target => t.tp,
        Level::Stop => t.sl,
    }
}

/// A level key: equal at 3 decimals means one line (C2.20).
fn key(price: f64) -> i64 {
    (price * 1000.0).round() as i64
}

/// Every line to draw, in painting order. `visible` is the price range on screen (for the
/// ladder); `drag` is a grip being dragged and the price under the pointer.
pub fn order_lines(book: &Book, focus: Focused, preview: Option<&OrderPreview>, drag: Option<(&Grip, f64)>, visible: (f64, f64)) -> Vec<OrderLine> {
    let mut lines = Vec::new();
    let focused_ticket = match focus {
        Focused::Order(t) => Some(t.ticket),
        _ => None,
    };

    // Entry lines: positions solid, pending orders dashed.
    for t in book.trades {
        let buy = is_buy(&t.side);
        let label = if is_position(t) {
            format!("{} {}", side_title(&t.side, t.volume), theme::fmt_signed_money(live_profit(t, book.quote, book.value_per_lot)))
        } else {
            side_title(&t.side, t.volume)
        };
        lines.push(OrderLine {
            price: t.price,
            label,
            color: if buy { theme::UP } else { theme::DOWN },
            style: if is_position(t) { Style::Solid } else { Style::Dashed },
            width: if focused_ticket == Some(t.ticket) { 2.0 } else { 1.0 },
            grip: None,
        });
    }

    // Targets and stops, merged by level: count, sum, and the positions a drag moves. The
    // focused order is left out of the merge: its own target and stop follow, as lines that
    // move only it.
    for level in [Level::Target, Level::Stop] {
        let mut merged: Vec<(i64, f64, usize, Option<f64>, Vec<i64>)> = Vec::new();
        for t in book.trades.iter().filter(|t| focused_ticket != Some(t.ticket)) {
            let price = level_price(t, level);
            if price <= 0.0 {
                continue;
            }
            let amount = match level {
                Level::Target => t.potential,
                Level::Stop => t.risk,
            };
            let entry = match merged.iter_mut().find(|m| m.0 == key(price)) {
                Some(m) => m,
                None => {
                    merged.push((key(price), price, 0, Some(0.0), Vec::new()));
                    merged.last_mut().unwrap()
                }
            };
            entry.2 += 1;
            entry.3 = entry.3.zip(amount).map(|(a, b)| a + b);
            if is_position(t) {
                entry.4.push(t.ticket);
            }
        }
        for (_, price, count, sum, tickets) in merged {
            let name = if count > 1 { format!("{} ×{count}", level.short()) } else { level.short().to_string() };
            lines.push(OrderLine {
                price,
                label: match sum {
                    Some(s) => format!("{name} {}", theme::fmt_signed_money(s)),
                    None => name,
                },
                color: match level {
                    Level::Target => theme::TARGET,
                    Level::Stop => theme::WARNING,
                },
                style: Style::Dotted,
                width: 1.0,
                grip: (!tickets.is_empty()).then(|| Grip::Positions { level, tickets }),
            });
        }
        // The selected order's own level, 2 px; its target gold with its own potential (C2.21).
        if let Focused::Order(t) = focus {
            let price = level_price(t, level);
            if price > 0.0 {
                let amount = match level {
                    Level::Target => t.potential,
                    Level::Stop => t.risk,
                };
                lines.push(OrderLine {
                    price,
                    label: format!("{} {}", level.short(), theme::fmt_signed_money(amount.unwrap_or_else(|| move_profit(t, price, book.value_per_lot)))),
                    color: match level {
                        Level::Target => theme::GOLD,
                        Level::Stop => theme::WARNING,
                    },
                    style: Style::Dotted,
                    width: 2.0,
                    grip: is_position(t).then(|| Grip::Positions { level, tickets: vec![t.ticket] }),
                });
            }
        }
    }

    // Avg entry: two or more positions on one side (Aurum's combined breakeven, renamed).
    for buy in [true, false] {
        let side: Vec<&AccountTrade> = book.trades.iter().filter(|t| is_position(t) && is_buy(&t.side) == buy).collect();
        let lots: f64 = side.iter().map(|t| t.volume).sum();
        if side.len() >= 2 && lots > 0.0 {
            let avg = side.iter().map(|t| t.price * t.volume).sum::<f64>() / lots;
            lines.push(OrderLine {
                price: avg,
                label: format!("Avg entry {} · {lots:.2} lots", if buy { "buy" } else { "sell" }),
                color: theme::GOLD,
                style: Style::Dashed,
                width: 1.0,
                grip: None,
            });
        }
    }

    match focus {
        // The potential ladder: what the order makes at each whole-dollar price on its profit
        // side, skipping prices that already carry a line.
        Focused::Order(t) => {
            let taken: Vec<f64> = lines.iter().map(|l| l.price).collect();
            for p in potential_prices(t.price, is_buy(&t.side), visible.0.min(visible.1), visible.0.max(visible.1)) {
                if taken.iter().any(|q| (q - p).abs() < 0.05) {
                    continue;
                }
                lines.push(OrderLine {
                    price: p,
                    label: theme::fmt_signed_money(move_profit(t, p, book.value_per_lot)),
                    color: theme::GOLD,
                    style: Style::Dotted,
                    width: 1.0,
                    grip: None,
                });
            }
        }
        Focused::Closed(c) => {
            lines.push(OrderLine {
                price: c.open_price,
                label: side_title(&c.side, c.volume),
                color: if is_buy(&c.side) { theme::UP } else { theme::DOWN },
                style: Style::Solid,
                width: 2.0,
                grip: None,
            });
            lines.push(OrderLine {
                price: c.close_price,
                label: format!("Closed {}", theme::fmt_signed_money(c.net)),
                color: if c.net >= 0.0 { theme::UP } else { theme::DOWN },
                style: Style::Dashed,
                width: 2.0,
                grip: None,
            });
        }
        Focused::Nothing => {}
    }

    // The armed ticket's preview, where its target and stop will actually be.
    if let (Some(p), Some(entry)) = (preview, preview.and_then(|p| preview_entry(p, book.quote))) {
        for (level, dollars) in [(Level::Target, p.target_usd), (Level::Stop, p.stop_usd)] {
            let Some(dollars) = dollars.filter(|d| *d > 0.0) else { continue };
            let price = preview_level(p, entry, level, dollars, book);
            let signed = match level {
                Level::Target => dollars,
                Level::Stop => -dollars,
            };
            lines.push(OrderLine {
                price,
                label: format!("Preview {} {} · {}", level.short(), theme::fmt_level(price), theme::fmt_signed_money(signed)),
                color: match level {
                    Level::Target => theme::TARGET,
                    Level::Stop => theme::WARNING,
                },
                style: Style::Dashed,
                width: 1.0,
                grip: Some(Grip::Preview(level)),
            });
        }
    }

    if let Some((grip, at)) = drag {
        apply_drag(&mut lines, book, preview, grip, at);
    }
    lines
}

/// Moves the dragged line to where it would land if dropped now, labelled with the new price
/// and its "if hit" amount.
fn apply_drag(lines: &mut [OrderLine], book: &Book, preview: Option<&OrderPreview>, grip: &Grip, at: f64) {
    let Some(line) = lines.iter_mut().find(|l| l.grip.as_ref() == Some(grip)) else { return };
    match grip {
        Grip::Positions { level, tickets } => {
            let price = snap_to_tick(at, book.tick_size);
            let hit: f64 = book
                .trades
                .iter()
                .filter(|t| tickets.contains(&t.ticket))
                .map(|t| amount_at(is_buy(&t.side), t.volume, t.price, price, book.value_per_lot))
                .sum();
            line.price = price;
            line.label = format!("{} {} · if hit {}", level.short(), theme::fmt_level(price), theme::fmt_signed_money(hit));
        }
        Grip::Preview(level) => {
            let (Some(p), Some(entry)) = (preview, preview.and_then(|p| preview_entry(p, book.quote))) else { return };
            let dollars = preview_amount(p, entry, *level, at, book.value_per_lot);
            let price = preview_level(p, entry, *level, dollars, book);
            let signed = if *level == Level::Target { dollars } else { -dollars };
            line.price = price;
            line.label = format!("Preview {} {} · if hit {}", level.short(), theme::fmt_level(price), theme::fmt_signed_money(signed));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn trade(ticket: i64, side: &str, kind: &str, volume: f64, price: f64, sl: f64, tp: f64) -> AccountTrade {
        let at = |level: f64| (level > 0.0).then(|| (amount_at(is_buy(side), volume, price, level, 100.0) * 100.0).round() / 100.0);
        AccountTrade {
            ticket,
            symbol: "XAUUSD247".into(),
            side: side.into(),
            kind: kind.into(),
            volume,
            price,
            sl,
            tp,
            profit: Some(0.0),
            potential: at(tp),
            risk: at(sl),
            swap: 0.0,
            time_utc: 0,
            comment: String::new(),
            magic: 0,
            source: "aurum".into(),
            source_name: "Aurum".into(),
        }
    }

    /// Two buys from one batch (same levels), a sell without a stop, a pending buy limit.
    fn sample() -> Vec<AccountTrade> {
        vec![
            trade(1, "buy", "position", 0.05, 3770.20, 3763.20, 3775.20),
            trade(2, "buy", "position", 0.05, 3771.00, 3763.20, 3775.20),
            trade(3, "sell", "position", 0.03, 3779.85, 0.0, 3769.85),
            trade(9, "buy limit", "order", 0.05, 3760.00, 3753.00, 3765.00),
        ]
    }

    fn book(trades: &[AccountTrade]) -> Book<'_> {
        Book { trades, value_per_lot: 100.0, tick_size: 0.01, quote: Some((3773.46, 3773.60)) }
    }

    fn find<'a>(lines: &'a [OrderLine], label_start: &str) -> Vec<&'a OrderLine> {
        lines.iter().filter(|l| l.label.starts_with(label_start)).collect()
    }

    #[test]
    fn entries_targets_and_stops_merge_by_level_with_counts_and_sums() {
        let trades = sample();
        let lines = order_lines(&book(&trades), Focused::Nothing, None, None, (3750.0, 3790.0));
        let labels: Vec<&str> = lines.iter().map(|l| l.label.as_str()).collect();
        // Live P/L at bid 3,773.46 / ask 3,773.60: (3,773.46 - 3,770.20) x 0.05 x 100 = 16.30;
        // (3,773.46 - 3,771.00) x 5 = 12.30; the sell (3,779.85 - 3,773.60) x 3 = 18.75.
        assert_eq!(
            labels,
            vec![
                "Buy 0.05 +$16.30",
                "Buy 0.05 +$12.30",
                "Sell 0.03 +$18.75",
                "Buy limit 0.05",
                // Targets: both buys at 3,775.20 ($25.00 + $21.00), the sell's, the limit's.
                "TP ×2 +$46.00",
                "TP +$30.00",
                "TP +$25.00",
                // Stops: the buys share 3,763.20 (−$35.00 − $39.00); the sell has none.
                "SL ×2 \u{2212}$74.00",
                "SL \u{2212}$35.00",
                // 0.10 lots at (3,770.20 + 3,771.00) / 2.
                "Avg entry buy · 0.10 lots",
            ]
        );
        assert!((find(&lines, "Avg entry")[0].price - 3770.60).abs() < 1e-9);
        assert_eq!(find(&lines, "Buy limit")[0].style, Style::Dashed);
        assert_eq!(find(&lines, "Sell 0.03")[0].style, Style::Solid);
        // The merged lines move the open positions on them, never the pending order.
        assert_eq!(find(&lines, "TP ×2")[0].grip, Some(Grip::Positions { level: Level::Target, tickets: vec![1, 2] }));
        assert_eq!(lines.iter().find(|l| l.price == 3765.0).unwrap().grip, None, "a pending order's target");
        assert!(find(&lines, "Buy 0.05").iter().all(|l| l.grip.is_none()), "entries do not move");
    }

    #[test]
    fn the_ladder_is_whole_dollars_on_the_profit_side() {
        // Buy at 3,770.20 with 3,790 at the top: $19.80 of room, $5 steps (4 lines).
        assert_eq!(potential_prices(3770.20, true, 3760.0, 3790.0), vec![3775.0, 3780.0, 3785.0, 3790.0]);
        // Sell at 3,779.85 down to 3,760: $19.85, $5 steps.
        assert_eq!(potential_prices(3779.85, false, 3760.0, 3790.0), vec![3775.0, 3770.0, 3765.0, 3760.0]);
        // $7 of room: $1 steps, 7 lines.
        assert_eq!(potential_prices(3770.00, true, 3700.0, 3777.0).len(), 7);
        assert_eq!(potential_prices(3770.00, true, 3700.0, 3770.04), Vec::<f64>::new(), "no room");
    }

    #[test]
    fn the_ladder_is_calibrated_by_the_target_when_there_is_one() {
        let mut t = trade(1, "buy", "position", 0.05, 3770.20, 0.0, 3775.20);
        // Moving 9.80 is 1.96 targets: 1.96 x $25 = $49.00.
        assert_eq!(move_profit(&t, 3780.0, 100.0), 49.0);
        // A potential the broker priced in another currency scales the same way.
        t.potential = Some(24.5);
        assert_eq!(move_profit(&t, 3780.0, 100.0), 48.02);
        // No target: lots x value per lot.
        t.tp = 0.0;
        assert_eq!(move_profit(&t, 3780.0, 100.0), 49.0);
    }

    #[test]
    fn a_focused_order_has_its_own_target_and_stop_and_the_others_stay_merged() {
        let trades = sample();
        let grips = |lines: &[OrderLine], price: f64| -> Vec<(String, Grip)> {
            lines.iter().filter(|l| l.price == price && l.grip.is_some()).map(|l| (l.label.clone(), l.grip.clone().unwrap())).collect()
        };
        let g = |level, tickets: Vec<i64>| Grip::Positions { level, tickets };
        // Unfocused: one line per level, "×2", moving both positions.
        let lines = order_lines(&book(&trades), Focused::Nothing, None, None, (3750.0, 3790.0));
        assert_eq!(grips(&lines, 3775.20), vec![("TP ×2 +$46.00".to_string(), g(Level::Target, vec![1, 2]))]);
        assert_eq!(grips(&lines, 3763.20), vec![("SL ×2 \u{2212}$74.00".to_string(), g(Level::Stop, vec![1, 2]))]);
        // Position 1 focused: its own target ($25) and stop (−$35) move only it; position 2's
        // stay a line of their own ((3,775.20 − 3,771.00) x 5 = $21; (3,763.20 − 3,771.00) x 5).
        let lines = order_lines(&book(&trades), Focused::Order(&trades[0]), None, None, (3750.0, 3790.0));
        assert_eq!(
            grips(&lines, 3775.20),
            vec![("TP +$21.00".to_string(), g(Level::Target, vec![2])), ("TP +$25.00".to_string(), g(Level::Target, vec![1]))]
        );
        assert_eq!(
            grips(&lines, 3763.20),
            vec![("SL \u{2212}$39.00".to_string(), g(Level::Stop, vec![2])), ("SL \u{2212}$35.00".to_string(), g(Level::Stop, vec![1]))]
        );
        let own_sl = lines.iter().find(|l| l.price == 3763.20 && l.label =="SL \u{2212}$35.00").unwrap();
        assert_eq!((own_sl.color, own_sl.width), (theme::WARNING, 2.0));
    }

    #[test]
    fn the_selected_order_gets_a_gold_target_and_its_ladder() {
        let trades = sample();
        let lines = order_lines(&book(&trades), Focused::Order(&trades[0]), None, None, (3750.0, 3790.0));
        let tp = lines.iter().find(|l| l.price == 3775.20 && l.color == theme::GOLD).unwrap();
        assert_eq!((tp.label.as_str(), tp.color, tp.width), ("TP +$25.00", theme::GOLD, 2.0));
        assert_eq!(lines[0].width, 2.0, "its entry line is thicker");
        let ladder: Vec<(f64, &str)> =
            lines.iter().filter(|l| l.color == theme::GOLD && l.style == Style::Dotted && l.width == 1.0).map(|l| (l.price, l.label.as_str())).collect();
        // $5 steps from 3,775 to 3,790; 3,775 is within $0.05 of nothing (3,775.20 is $0.20
        // away), so it stays. Calibrated by the $25 target over $5.
        assert_eq!(ladder, vec![(3775.0, "+$24.00"), (3780.0, "+$49.00"), (3785.0, "+$74.00"), (3790.0, "+$99.00")]);
    }

    #[test]
    fn a_closed_trade_shows_its_open_and_close() {
        let c = ClosedTrade {
            position: 7,
            symbol: "XAUUSD247".into(),
            side: "sell".into(),
            volume: 0.10,
            open_price: 3780.0,
            close_price: 3776.5,
            open_utc: 0,
            close_utc: 600,
            net: 34.65,
            costs: -0.35,
            reason: "target".into(),
            closes: 1,
            source: "aurum".into(),
            source_name: "Aurum".into(),
        };
        let lines = order_lines(&book(&[]), Focused::Closed(&c), None, None, (3750.0, 3790.0));
        let got: Vec<(f64, &str, Style, f32)> = lines.iter().map(|l| (l.price, l.label.as_str(), l.style, l.width)).collect();
        assert_eq!(got, vec![(3780.0, "Sell 0.10", Style::Solid, 2.0), (3776.5, "Closed +$34.65", Style::Dashed, 2.0)]);
        assert_eq!(lines[0].color, theme::DOWN);
        assert_eq!(lines[1].color, theme::UP);
    }

    #[test]
    fn the_preview_lines_sit_where_the_orders_levels_will_be() {
        // Mulla's report: 0.05 lots, $25 target, buy at the ask 3,773.60 -> 3,778.600.
        let p = OrderPreview { buy: true, lots: 0.05, target_usd: Some(25.0), stop_usd: Some(35.0) };
        let lines = order_lines(&book(&[]), Focused::Nothing, Some(&p), None, (3750.0, 3790.0));
        let got: Vec<(f64, &str)> = lines.iter().map(|l| (l.price, l.label.as_str())).collect();
        assert_eq!(got, vec![(3778.60, "Preview TP 3,778.600 · +$25.00"), (3766.60, "Preview SL 3,766.600 · \u{2212}$35.00")]);
        // A sell enters at the bid.
        let s = OrderPreview { buy: false, lots: 0.10, target_usd: Some(25.0), stop_usd: None };
        let lines = order_lines(&book(&[]), Focused::Nothing, Some(&s), None, (3750.0, 3790.0));
        assert_eq!(lines.iter().map(|l| l.price).collect::<Vec<_>>(), vec![3770.96]);
        // No quote, no preview.
        let mut b = book(&[]);
        b.quote = None;
        assert!(order_lines(&b, Focused::Nothing, Some(&p), None, (3750.0, 3790.0)).is_empty());
    }

    #[test]
    fn dragging_a_merged_target_shows_the_new_price_and_what_it_makes() {
        let trades = sample();
        let grip = Grip::Positions { level: Level::Target, tickets: vec![1, 2] };
        let lines = order_lines(&book(&trades), Focused::Nothing, None, Some((&grip, 3778.004)), (3750.0, 3790.0));
        let tp = lines.iter().find(|l| l.grip.as_ref() == Some(&grip)).unwrap();
        // Snapped to 3,778.00: (7.80 + 7.00) x 0.05 x 100 = $74.00.
        assert_eq!(tp.price, 3778.0);
        assert_eq!(tp.label, "TP 3,778.000 · if hit +$74.00");
    }

    #[test]
    fn dragging_a_preview_line_lands_on_whole_dollars() {
        let p = OrderPreview { buy: true, lots: 0.05, target_usd: Some(25.0), stop_usd: Some(35.0) };
        // To 3,776.10: $12.50 rounds to $13, which sits at 3,773.60 + 13 / 5 = 3,776.20.
        assert_eq!(preview_amount(&p, 3773.60, Level::Target, 3776.10, 100.0), 13.0);
        let grip = Grip::Preview(Level::Target);
        let lines = order_lines(&book(&[]), Focused::Nothing, Some(&p), Some((&grip, 3776.10)), (3750.0, 3790.0));
        assert_eq!((lines[0].price, lines[0].label.as_str()), (3776.20, "Preview TP 3,776.200 · if hit +$13.00"));
        // A stop dragged to 3,770.00 is $18; a target dragged below the entry is the $1 minimum.
        assert_eq!(preview_amount(&p, 3773.60, Level::Stop, 3770.00, 100.0), 18.0);
        assert_eq!(preview_amount(&p, 3773.60, Level::Target, 3760.00, 100.0), 1.0);
    }

    #[test]
    fn live_profit_matches_the_dock() {
        let mut t = trade(1, "sell", "position", 0.03, 3779.85, 0.0, 0.0);
        t.swap = -0.42;
        assert_eq!(live_profit(&t, Some((3773.46, 3773.60)), 100.0), 18.75 - 0.42);
        t.profit = Some(5.0);
        assert_eq!(live_profit(&t, None, 100.0), 5.0 - 0.42);
    }
}
