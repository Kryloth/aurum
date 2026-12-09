pub mod scale;
pub mod ticks;
use crate::config::ChartOverlays;
use crate::db::Candle;
use crate::engine::LiveSnapshot;
use crate::indicators::ema_series;
use crate::ui::theme;
use chrono::{Datelike, FixedOffset, TimeZone, Timelike, Utc};
use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2};

pub struct ChartState {
    pub tf: String,
    pub bar_px: f32,
    pub right_offset_bars: f32,
    pub overlays: ChartOverlays,
}

impl Default for ChartState {
    fn default() -> Self {
        Self {
            tf: "M1".to_string(),
            bar_px: 9.0,
            right_offset_bars: 10.0,
            overlays: ChartOverlays::default(),
        }
    }
}

fn tf_seconds(tf: &str) -> i64 {
    match tf {
        "M1" => 60,
        "M5" => 300,
        "M15" => 900,
        "M30" => 1800,
        "H1" => 3600,
        "H4" => 14400,
        _ => 86400,
    }
}

fn draw_dashed_hline(painter: &egui::Painter, x0: f32, x1: f32, y: f32, dash: f32, gap: f32, stroke: Stroke) {
    let mut x = x0;
    while x < x1 {
        let end = (x + dash).min(x1);
        painter.line_segment([Pos2::new(x, y), Pos2::new(end, y)], stroke);
        x += dash + gap;
    }
}

fn draw_dashed_polyline(painter: &egui::Painter, pts: &[Pos2], stroke: Stroke) {
    for pair in pts.chunks(2) {
        if pair.len() == 2 {
            painter.line_segment([pair[0], pair[1]], stroke);
        }
    }
}

#[derive(Debug, Clone)]
pub struct OrderPreview {
    pub side_buy: bool,
    pub lots: f64,
    pub tp_pts: Option<f64>,
    pub sl_pts: Option<f64>,
}

pub fn render_chart(
    ui: &mut egui::Ui,
    chart: &mut ChartState,
    snap: &LiveSnapshot,
    preview: Option<&OrderPreview>,
) {
    let available = ui.available_size();
    let (full_rect, resp) = ui.allocate_exact_size(available, Sense::click_and_drag());
    let painter = ui.painter_at(full_rect);

    // Background
    painter.rect_filled(full_rect, 0.0, theme::BG_BASE);

    let axis_right_w = 72.0;
    let axis_bottom_h = 24.0;
    let plot = Rect::from_min_max(
        full_rect.min,
        Pos2::new(
            (full_rect.max.x - axis_right_w).max(full_rect.min.x + 120.0),
            (full_rect.max.y - axis_bottom_h).max(full_rect.min.y + 120.0),
        ),
    );

    // Axis borders
    painter.line_segment(
        [Pos2::new(plot.max.x, full_rect.min.y), Pos2::new(plot.max.x, full_rect.max.y)],
        Stroke::new(1.0_f32, theme::BORDER),
    );
    painter.line_segment(
        [Pos2::new(full_rect.min.x, plot.max.y), Pos2::new(full_rect.max.x, plot.max.y)],
        Stroke::new(1.0_f32, theme::BORDER),
    );

    // Build candles + merge live tick onto forming candle
    let step = tf_seconds(&chart.tf);
    let mut bars: Vec<Candle> = snap
        .candles
        .get(&chart.tf)
        .cloned()
        .unwrap_or_default();

    if let Some(ref tick) = snap.tick {
        let bar_t = (tick.time_utc / step) * step;
        if let Some(last) = bars.last_mut() {
            if bar_t == last.time {
                last.high = last.high.max(tick.bid);
                last.low = last.low.min(tick.bid);
                last.close = tick.bid;
            } else if bar_t > last.time {
                let prev_c = last.close;
                bars.push(Candle {
                    time: bar_t,
                    open: prev_c,
                    high: prev_c.max(tick.bid),
                    low: prev_c.min(tick.bid),
                    close: tick.bid,
                    tick_volume: 1,
                    spread: ((tick.ask - tick.bid) * 1000.0) as i64,
                });
            }
        }
    }

    if bars.is_empty() {
        painter.text(
            plot.center(),
            Align2::CENTER_CENTER,
            "Waiting for MetaTrader 5 candles…\nOpen MetaTrader 5 and log in to start streaming.",
            theme::font(theme::FONT_TITLE),
            theme::TEXT_MUTED,
        );
        return;
    }

    // Handle pan & zoom interactions
    if resp.dragged() {
        let dx = resp.drag_delta().x;
        chart.right_offset_bars = (chart.right_offset_bars - dx / chart.bar_px)
            .clamp(-100.0, (bars.len() as f32) + 30.0);
    }
    if resp.double_clicked() {
        chart.reset_view();
    }
    if resp.hovered() {
        let scroll_y = ui.input(|i| i.raw_scroll_delta.y);
        if scroll_y.abs() > 0.1 {
            let factor = if scroll_y > 0.0 { 1.12 } else { 1.0 / 1.12 };
            chart.bar_px = (chart.bar_px * factor).clamp(3.0, 28.0);
        }
    }

    let n = bars.len();
    let visible_slots = (plot.width() / chart.bar_px).ceil() as isize + 2;
    let right_idx = (n as f32 - 1.0 + chart.right_offset_bars).round() as isize;
    let left_idx = right_idx - visible_slots;
    let start_i = left_idx.max(0) as usize;
    let end_i = right_idx.clamp(0, (n as isize) - 1) as usize;
    if start_i > end_i {
        chart.right_offset_bars = 10.0;
        return;
    }

    let x_of = |idx: isize| -> f32 {
        plot.max.x - ((right_idx - idx) as f32 + 0.5) * chart.bar_px
    };

    // Compute visible Y price range
    let mut hi = f64::NEG_INFINITY;
    let mut lo = f64::INFINITY;
    let mut max_vol: i64 = 1;
    for b in &bars[start_i..=end_i] {
        hi = hi.max(b.high);
        lo = lo.min(b.low);
        max_vol = max_vol.max(b.tick_volume);
    }
    if let Some(ref tick) = snap.tick {
        if end_i + 1 >= n {
            hi = hi.max(tick.ask);
            lo = lo.min(tick.bid);
        }
    }
    if !hi.is_finite() || !lo.is_finite() || (hi - lo).abs() < 0.05 {
        hi += 2.0;
        lo -= 2.0;
    }
    let pad = (hi - lo) * 0.14;
    let y_hi = hi + pad;
    let y_lo = lo - pad * 1.15;
    let y_span = (y_hi - y_lo).max(0.05);

    let y_of = |price: f64| -> f32 {
        let frac = ((y_hi - price) / y_span) as f32;
        plot.min.y + frac * plot.height()
    };
    let price_of_y = |y: f32| -> f64 {
        let frac = ((y - plot.min.y) / plot.height()) as f64;
        y_hi - frac * y_span
    };

    let plot_painter = painter.with_clip_rect(plot);

    // 1. Session shading (London / NY / Asia)
    if chart.overlays.show_sessions && step <= 3600 {
        for i in start_i..=end_i {
            let utc = Utc.timestamp_opt(bars[i].time, 0).single();
            let Some(dt) = utc else { continue };
            if matches!(dt.weekday(), chrono::Weekday::Sat | chrono::Weekday::Sun) {
                continue;
            }
            let h = dt.hour();
            let tint = if (12..16).contains(&h) {
                // London-NY overlap
                Some(Color32::from_rgba_unmultiplied(245, 196, 81, 8))
            } else if (7..12).contains(&h) {
                // London
                Some(Color32::from_rgba_unmultiplied(200, 30, 60, 7))
            } else if (16..21).contains(&h) {
                // NY
                Some(Color32::from_rgba_unmultiplied(59, 130, 246, 8))
            } else if h < 7 {
                // Asia
                Some(Color32::from_rgba_unmultiplied(45, 212, 191, 5))
            } else {
                None
            };
            if let Some(col) = tint {
                let x = x_of(i as isize);
                let r = Rect::from_min_max(
                    Pos2::new(x - chart.bar_px * 0.5, plot.min.y),
                    Pos2::new(x + chart.bar_px * 0.5, plot.max.y),
                );
                plot_painter.rect_filled(r, 0.0, col);
            }
        }
    }

    // 2. Horizontal price grid + right-axis price labels
    let nice_step = {
        let raw = y_span / 8.0;
        let candidates = [0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];
        *candidates
            .iter()
            .find(|&&s| s >= raw)
            .unwrap_or(&100.0)
    };
    let first_grid = (y_lo / nice_step).ceil() * nice_step;
    let mut g = first_grid;
    while g <= y_hi {
        let y = y_of(g);
        plot_painter.line_segment(
            [Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)],
            Stroke::new(1.0_f32, theme::CHART_GRID),
        );
        painter.text(
            Pos2::new(plot.max.x + 6.0, y),
            Align2::LEFT_CENTER,
            format!("{g:.2}"),
            theme::font_numbers(theme::FONT_SMALL),
            theme::TEXT_MUTED,
        );
        g += nice_step;
    }

    // Bottom time labels
    let tz_off = FixedOffset::east_opt(snap.config.timezone_offset_mins * 60)
        .unwrap_or_else(|| FixedOffset::east_opt(7 * 3600).unwrap());
    let label_every = ((84.0 / chart.bar_px).ceil() as usize).max(1);
    for i in (start_i..=end_i).step_by(label_every) {
        let x = x_of(i as isize);
        plot_painter.line_segment(
            [Pos2::new(x, plot.min.y), Pos2::new(x, plot.max.y)],
            Stroke::new(1.0_f32, theme::CHART_GRID),
        );
        if let Some(dt) = tz_off.timestamp_opt(bars[i].time, 0).single() {
            let txt = if step >= 86400 {
                dt.format("%b %d").to_string()
            } else {
                dt.format("%H:%M").to_string()
            };
            painter.text(
                Pos2::new(x, plot.max.y + axis_bottom_h * 0.5),
                Align2::CENTER_CENTER,
                txt,
                theme::font_numbers(theme::FONT_SMALL),
                theme::TEXT_MUTED,
            );
        }
    }

    // 3. Volume bars (bottom 14%)
    let vol_h = plot.height() * 0.14;
    let body_w = (chart.bar_px * 0.66).clamp(1.5, 18.0);
    for i in start_i..=end_i {
        let b = &bars[i];
        let x = x_of(i as isize);
        let h = (b.tick_volume as f32 / max_vol as f32) * vol_h;
        let col = if b.close >= b.open {
            Color32::from_rgba_unmultiplied(34, 197, 94, 42)
        } else {
            Color32::from_rgba_unmultiplied(239, 68, 68, 42)
        };
        plot_painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(x - body_w * 0.5, plot.max.y - h),
                Pos2::new(x + body_w * 0.5, plot.max.y),
            ),
            0.0,
            col,
        );
    }

    // 4. Key levels (Yesterday & Today H/L)
    if chart.overlays.show_levels {
        if let Some(ref radar) = snap.radar {
            let levels: [(&str, Option<f64>, Color32); 4] = [
                ("YH", radar.yesterday_high, Color32::from_rgba_unmultiplied(251, 113, 133, 150)),
                ("YL", radar.yesterday_low, Color32::from_rgba_unmultiplied(74, 222, 128, 150)),
                ("TH", radar.today_high, Color32::from_rgba_unmultiplied(245, 196, 81, 130)),
                ("TL", radar.today_low, Color32::from_rgba_unmultiplied(56, 189, 248, 130)),
            ];
            for (tag, lvl, col) in levels {
                if let Some(p) = lvl {
                    if p >= y_lo && p <= y_hi {
                        let y = y_of(p);
                        draw_dashed_hline(&plot_painter, plot.min.x, plot.max.x, y, 5.0, 5.0, Stroke::new(1.0_f32, col));
                        plot_painter.text(
                            Pos2::new(plot.min.x + 6.0, y - 2.0),
                            Align2::LEFT_BOTTOM,
                            format!("{tag} {p:.2}"),
                            theme::font_numbers(theme::FONT_SMALL),
                            col,
                        );
                    }
                }
            }
        }
    }

    // 5. Candlesticks
    for i in start_i..=end_i {
        let b = &bars[i];
        let x = x_of(i as isize);
        let up = b.close >= b.open;
        let col = if up { theme::UP } else { theme::DOWN };
        let y_h = y_of(b.high);
        let y_l = y_of(b.low);
        let y_o = y_of(b.open);
        let y_c = y_of(b.close);

        plot_painter.line_segment(
            [Pos2::new(x, y_h), Pos2::new(x, y_l)],
            Stroke::new(1.2_f32, col),
        );
        let top = y_o.min(y_c);
        let bot = y_o.max(y_c).max(top + 1.2);
        plot_painter.rect_filled(
            Rect::from_min_max(Pos2::new(x - body_w * 0.5, top), Pos2::new(x + body_w * 0.5, bot)),
            1.0,
            col,
        );
    }

    // 6. EMA 20 / EMA 50 (solid)
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let e20 = ema_series(&closes, 20);
    let e50 = ema_series(&closes, 50);
    if chart.overlays.show_ema {
        let pts20: Vec<Pos2> = (start_i..=end_i)
            .map(|i| Pos2::new(x_of(i as isize), y_of(e20[i])))
            .collect();
        let pts50: Vec<Pos2> = (start_i..=end_i)
            .map(|i| Pos2::new(x_of(i as isize), y_of(e50[i])))
            .collect();
        if pts20.len() >= 2 {
            plot_painter.add(egui::Shape::line(pts20, Stroke::new(1.8_f32, theme::EMA20)));
        }
        if pts50.len() >= 2 {
            plot_painter.add(egui::Shape::line(pts50, Stroke::new(1.8_f32, theme::EMA50)));
        }
    }

    // 7. Higher-TF 15m EMA 20 / 50 (dashed on M1 / M5!)
    if chart.overlays.show_m15_ema && (chart.tf == "M1" || chart.tf == "M5") {
        if let Some(m15) = snap.candles.get("M15") {
            if m15.len() >= 20 {
                let mut m15_closes: Vec<f64> = m15.iter().map(|c| c.close).collect();
                if let Some(ref tick) = snap.tick {
                    if let Some(last) = m15_closes.last_mut() {
                        *last = tick.bid;
                    }
                }
                let me20 = ema_series(&m15_closes, 20);
                let me50 = ema_series(&m15_closes, 50);
                let mut p20 = Vec::new();
                let mut p50 = Vec::new();
                let mut j = 0usize;
                for i in start_i..=end_i {
                    let bucket = (bars[i].time / 900) * 900;
                    while j + 1 < m15.len() && m15[j + 1].time <= bucket {
                        j += 1;
                    }
                    if m15[j].time <= bucket {
                        let x = x_of(i as isize);
                        p20.push(Pos2::new(x, y_of(me20[j])));
                        p50.push(Pos2::new(x, y_of(me50[j])));
                    }
                }
                draw_dashed_polyline(
                    &plot_painter,
                    &p20,
                    Stroke::new(1.3_f32, theme::EMA20.gamma_multiply(0.7)),
                );
                draw_dashed_polyline(
                    &plot_painter,
                    &p50,
                    Stroke::new(1.3_f32, theme::EMA50.gamma_multiply(0.7)),
                );
            }
        }
    }

    // 8. Intraday Session VWAP
    if chart.overlays.show_vwap && step <= 3600 {
        let now = Utc::now().timestamp();
        let (_, day_start) =
            crate::discipline::local_day_bounds(now, snap.config.timezone_offset_mins);
        let mut pv = 0.0;
        let mut vol = 0.0;
        let mut vwap_pts = Vec::new();
        for i in 0..=end_i {
            if bars[i].time < day_start {
                continue;
            }
            let tp = (bars[i].high + bars[i].low + bars[i].close) / 3.0;
            let v = bars[i].tick_volume.max(1) as f64;
            pv += tp * v;
            vol += v;
            if i >= start_i && vol > 0.0 {
                vwap_pts.push(Pos2::new(x_of(i as isize), y_of(pv / vol)));
            }
        }
        if vwap_pts.len() >= 2 {
            plot_painter.add(egui::Shape::line(
                vwap_pts,
                Stroke::new(1.4_f32, theme::VWAP),
            ));
        }
    }

    // 9. Open positions (Entry, TP, SL, Combined Breakeven)
    if let Some(ref desk) = snap.desk {
        let sym_pos: Vec<_> = desk
            .positions
            .iter()
            .filter(|p| p.symbol == desk.symbol)
            .collect();
        for p in &sym_pos {
            let sell = p.side.starts_with("sell");
            let col = if sell { theme::DOWN } else { theme::UP };
            if p.price >= y_lo && p.price <= y_hi {
                let y = y_of(p.price);
                plot_painter.line_segment(
                    [Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)],
                    Stroke::new(1.5_f32, col),
                );
                let live_pl = p.profit.unwrap_or(0.0);
                let lbl = format!(
                    "{} {:.2} {}",
                    if sell { "SELL" } else { "BUY" },
                    p.volume,
                    theme::fmt_signed_money(live_pl)
                );
                let badge = Rect::from_min_size(Pos2::new(plot.max.x - 134.0, y - 9.0), Vec2::new(130.0, 17.0));
                plot_painter.rect_filled(badge, 3.0, if sell { theme::DOWN_BG } else { theme::UP_BG });
                plot_painter.text(badge.center(), Align2::CENTER_CENTER, lbl, theme::font_numbers(theme::FONT_SMALL), col);
            }
            if p.tp > 0.0 && p.tp >= y_lo && p.tp <= y_hi {
                let y = y_of(p.tp);
                draw_dashed_hline(&plot_painter, plot.min.x, plot.max.x, y, 4.0, 4.0, Stroke::new(1.2_f32, theme::EMA20));
                plot_painter.text(
                    Pos2::new(plot.max.x - 6.0, y - 2.0),
                    Align2::RIGHT_BOTTOM,
                    format!("TP {:.2}", p.tp),
                    theme::font_numbers(theme::FONT_SMALL),
                    theme::EMA20,
                );
            }
            if p.sl > 0.0 && p.sl >= y_lo && p.sl <= y_hi {
                let y = y_of(p.sl);
                draw_dashed_hline(&plot_painter, plot.min.x, plot.max.x, y, 4.0, 4.0, Stroke::new(1.2_f32, theme::WARNING));
                plot_painter.text(
                    Pos2::new(plot.max.x - 6.0, y - 2.0),
                    Align2::RIGHT_BOTTOM,
                    format!("SL {:.2}", p.sl),
                    theme::font_numbers(theme::FONT_SMALL),
                    theme::WARNING,
                );
            }
        }
        // Combined Breakeven line when >= 2 positions on same side!
        if sym_pos.len() >= 2 {
            let total_vol: f64 = sym_pos.iter().map(|p| p.volume).sum();
            let same_side = sym_pos.iter().all(|p| p.side == sym_pos[0].side);
            if same_side && total_vol > 0.0 {
                let avg_entry: f64 = sym_pos.iter().map(|p| p.price * p.volume).sum::<f64>() / total_vol;
                if avg_entry >= y_lo && avg_entry <= y_hi {
                    let y = y_of(avg_entry);
                    draw_dashed_hline(&plot_painter, plot.min.x, plot.max.x, y, 7.0, 4.0, Stroke::new(1.5_f32, theme::GOLD));
                    plot_painter.text(
                        Pos2::new(plot.min.x + 8.0, y - 3.0),
                        Align2::LEFT_BOTTOM,
                        format!("COMBINED BE {:.2} ({:.2}L)", avg_entry, total_vol),
                        theme::font_numbers(theme::FONT_SMALL),
                        theme::GOLD,
                    );
                }
            }
        }
    }

    // 9b. Armed Order Preview Lines (TP & SL before clicking Buy/Sell)
    if let Some(prev) = preview {
        let ref_px = if prev.side_buy {
            snap.tick.as_ref().map(|t| t.ask).unwrap_or_else(|| bars.last().unwrap().close)
        } else {
            snap.tick.as_ref().map(|t| t.bid).unwrap_or_else(|| bars.last().unwrap().close)
        };
        if let Some(tp_pts) = prev.tp_pts.filter(|&v| v > 0.0) {
            let tp_px = if prev.side_buy { ref_px + tp_pts } else { ref_px - tp_pts };
            if tp_px >= y_lo && tp_px <= y_hi {
                let y = y_of(tp_px);
                let col = Color32::from_rgba_unmultiplied(56, 189, 248, 170);
                draw_dashed_hline(&plot_painter, plot.min.x, plot.max.x, y, 6.0, 4.0, Stroke::new(1.2_f32, col));
                plot_painter.text(
                    Pos2::new(plot.min.x + 8.0, y - 2.0),
                    Align2::LEFT_BOTTOM,
                    format!("PREVIEW TP {:.2} (+${:.0})", tp_px, tp_pts * 100.0 * prev.lots),
                    theme::font_numbers(theme::FONT_SMALL),
                    theme::EMA20,
                );
            }
        }
        if let Some(sl_pts) = prev.sl_pts.filter(|&v| v > 0.0) {
            let sl_px = if prev.side_buy { ref_px - sl_pts } else { ref_px + sl_pts };
            if sl_px >= y_lo && sl_px <= y_hi {
                let y = y_of(sl_px);
                let col = Color32::from_rgba_unmultiplied(245, 158, 11, 170);
                draw_dashed_hline(&plot_painter, plot.min.x, plot.max.x, y, 6.0, 4.0, Stroke::new(1.2_f32, col));
                plot_painter.text(
                    Pos2::new(plot.min.x + 8.0, y - 2.0),
                    Align2::LEFT_BOTTOM,
                    format!("PREVIEW SL {:.2} (-${:.0})", sl_px, sl_pts * 100.0 * prev.lots),
                    theme::font_numbers(theme::FONT_SMALL),
                    theme::WARNING,
                );
            }
        }
    }

    // 10. Live Bid & Ask lines + right-axis live price badges
    let last_px = snap.tick.as_ref().map(|t| t.bid).unwrap_or_else(|| bars.last().unwrap().close);
    let y_bid = y_of(last_px);
    if y_bid >= plot.min.y && y_bid <= plot.max.y {
        draw_dashed_hline(
            &plot_painter,
            plot.min.x,
            plot.max.x,
            y_bid,
            3.0,
            3.0,
            Stroke::new(1.1_f32, theme::GOLD),
        );
        let tag = Rect::from_min_size(Pos2::new(plot.max.x + 2.0, y_bid - 9.0), Vec2::new(axis_right_w - 4.0, 18.0));
        painter.rect_filled(tag, 3.0, theme::GOLD);
        painter.text(
            tag.center(),
            Align2::CENTER_CENTER,
            format!("{last_px:.2}"),
            theme::font_numbers(theme::FONT_SMALL),
            Color32::BLACK,
        );
    }
    if let Some(ref tick) = snap.tick {
        let y_ask = y_of(tick.ask);
        if y_ask >= plot.min.y && y_ask <= plot.max.y {
            draw_dashed_hline(
                &plot_painter,
                plot.min.x,
                plot.max.x,
                y_ask,
                2.0,
                3.0,
                Stroke::new(1.0_f32, theme::UP),
            );
        }
    }

    // 11. News upcoming warning banner + on-chart event markers
    let now = Utc::now().timestamp();
    if chart.overlays.show_news {
        let t_min = bars[start_i].time;
        let t_max = bars[end_i].time + step;
        let mut last_marker_x = f32::NEG_INFINITY;
        for u in &snap.upcoming {
            let ev = &u.event;
            if ev.importance < 2 || ev.time_utc < t_min || ev.time_utc > t_max {
                continue;
            }
            if let Ok(idx) = bars.binary_search_by_key(&((ev.time_utc / step) * step), |b| b.time) {
                if idx >= start_i && idx <= end_i {
                    let x = x_of(idx as isize);
                    if (x - last_marker_x).abs() < 36.0 {
                        continue;
                    }
                    last_marker_x = x;
                    let col = if ev.importance >= 3 {
                        theme::DOWN
                    } else {
                        theme::WARNING
                    };
                    plot_painter.line_segment(
                        [Pos2::new(x, plot.min.y + 30.0), Pos2::new(x, plot.max.y - 16.0)],
                        Stroke::new(1.0_f32, col.gamma_multiply(0.45)),
                    );
                    let badge = Rect::from_center_size(
                        Pos2::new(x, plot.max.y - 9.0),
                        Vec2::new(34.0, 14.0),
                    );
                    plot_painter.rect_filled(badge, 3.0, if ev.importance >= 3 { theme::DOWN_BG } else { theme::WARNING_BG });
                    plot_painter.text(badge.center(), Align2::CENTER_CENTER, &ev.currency, theme::font_numbers(theme::FONT_SMALL), col);
                }
            }
        }
        if let Some(soon) = snap.upcoming.iter().find(|u| {
            u.event.importance >= 3 && u.event.time_utc > now && (u.event.time_utc - now) <= 1800
        }) {
            let mins = (soon.event.time_utc - now) / 60;
            let secs = (soon.event.time_utc - now) % 60;
            let warn = format!(
                "HIGH-IMPACT NEWS IN {}m {:02}s · {} ({})",
                mins, secs, soon.event.name, soon.event.currency
            );
            let pill_rect = Rect::from_center_size(
                Pos2::new(plot.center().x, plot.min.y + 18.0),
                Vec2::new(430.0_f32.min(plot.width() - 24.0), 24.0),
            );
            plot_painter.rect_filled(pill_rect, 6.0, theme::WARNING_BG);
            plot_painter.rect_stroke(pill_rect, 6.0, Stroke::new(1.0_f32, theme::WARNING), egui::StrokeKind::Inside);
            plot_painter.text(
                pill_rect.center(),
                Align2::CENTER_CENTER,
                warn,
                theme::font(theme::FONT_SMALL),
                theme::GOLD,
            );
        }
    }

    // 12. Interactive Crosshair + Top-left OHLCV readout
    let mut hud_idx = end_i;
    if let Some(pos) = resp.hover_pos() {
        if plot.contains(pos) {
            let c_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(148, 163, 184, 90));
            draw_dashed_hline(&plot_painter, plot.min.x, plot.max.x, pos.y, 4.0, 4.0, c_stroke);
            plot_painter.line_segment(
                [Pos2::new(pos.x, plot.min.y), Pos2::new(pos.x, plot.max.y)],
                c_stroke,
            );
            let hp = price_of_y(pos.y);
            let p_tag = Rect::from_min_size(Pos2::new(plot.max.x + 2.0, pos.y - 9.0), Vec2::new(axis_right_w - 4.0, 18.0));
            painter.rect_filled(p_tag, 3.0, theme::BG_RAISED);
            painter.text(p_tag.center(), Align2::CENTER_CENTER, format!("{hp:.2}"), theme::font_numbers(theme::FONT_SMALL), theme::TEXT);

            let approx_idx = (right_idx as f32 - (plot.max.x - pos.x) / chart.bar_px).round() as isize;
            if approx_idx >= start_i as isize && approx_idx <= end_i as isize {
                hud_idx = approx_idx as usize;
                if let Some(dt) = tz_off.timestamp_opt(bars[hud_idx].time, 0).single() {
                    let t_tag = Rect::from_center_size(
                        Pos2::new(pos.x.clamp(plot.min.x + 48.0, plot.max.x - 48.0), plot.max.y + axis_bottom_h * 0.5),
                        Vec2::new(92.0, 18.0),
                    );
                    painter.rect_filled(t_tag, 3.0, theme::BG_RAISED);
                    painter.text(
                        t_tag.center(),
                        Align2::CENTER_CENTER,
                        dt.format("%m-%d %H:%M").to_string(),
                        theme::font_numbers(theme::FONT_SMALL),
                        theme::TEXT,
                    );
                }
            }
        }
    }

    // Top-left OHLC + EMA HUD (auto-measured width so values never clip)
    let hb = &bars[hud_idx];
    let hud_text = format!(
        "{} {}  O {:.2}  H {:.2}  L {:.2}  C {:.2}   EMA20 {:.2}  EMA50 {:.2}",
        snap.config.symbol,
        chart.tf,
        hb.open,
        hb.high,
        hb.low,
        hb.close,
        e20[hud_idx],
        e50[hud_idx]
    );
    let galley = plot_painter.layout_no_wrap(hud_text, theme::font_numbers(theme::FONT_SMALL), theme::TEXT);
    let hud_w = (galley.size().x + 16.0).min(plot.width() - 16.0);
    let hud_bg = Rect::from_min_size(Pos2::new(plot.min.x + 8.0, plot.min.y + 6.0), Vec2::new(hud_w, 22.0));
    plot_painter.rect_filled(hud_bg, 4.0, Color32::from_rgba_unmultiplied(8, 10, 15, 215));
    plot_painter.galley(
        Pos2::new(hud_bg.min.x + 8.0, hud_bg.center().y - galley.size().y * 0.5),
        galley,
        theme::TEXT,
    );
}

impl ChartState {
    /// Back to the latest bars at the default zoom (R, double-click, "Go to latest").
    pub fn reset_view(&mut self) {
        self.right_offset_bars = 10.0;
        self.bar_px = 9.0;
    }
}

/// Timeframe labels, in toolbar order.
pub const TIMEFRAME_LABELS: [(&str, &str); 7] =
    [("M1", "1m"), ("M5", "5m"), ("M15", "15m"), ("M30", "30m"), ("H1", "1h"), ("H4", "4h"), ("D1", "1D")];

/// The chart toolbar (40 px): "Each candle =" timeframes, overlay toggles, "Go to latest".
/// Phase 2 rebuilds it (EMA menu, legend toggle).
pub fn render_toolbar(ui: &mut egui::Ui, chart: &mut ChartState) {
    use crate::ui::topbar::toggle_chip;
    use egui::RichText;
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(RichText::new("Each candle =").color(theme::TEXT_MUTED));
        for (tf, label) in TIMEFRAME_LABELS {
            let selected = chart.tf == tf;
            let text = RichText::new(label).color(if selected { theme::TEXT_ON_ACCENT } else { theme::TEXT_SECONDARY });
            let btn = egui::Button::new(text).fill(if selected { theme::GOLD } else { theme::BG_RAISED });
            if ui.add(btn).clicked() {
                chart.tf = tf.to_string();
            }
        }
        ui.add_space(theme::SPACE_M);
        let o = &mut chart.overlays;
        toggle_chip(ui, "EMA", &mut o.show_ema, theme::EMA20);
        toggle_chip(ui, "15m EMA", &mut o.show_m15_ema, theme::EMA50);
        toggle_chip(ui, "VWAP", &mut o.show_vwap, theme::VWAP);
        toggle_chip(ui, "Levels", &mut o.show_levels, theme::UP);
        toggle_chip(ui, "Sessions", &mut o.show_sessions, theme::GOLD);
        toggle_chip(ui, "News", &mut o.show_news, theme::NEWS_BIG);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Go to latest").on_hover_text("Back to the newest candles (R)").clicked() {
                chart.reset_view();
            }
        });
    });
}
