//! Trading sessions on the chart (C2.17 and Mulla's request "so i can see the current session,
//! overlap session, future session on the chart"): each city's hours as a 12% band behind the
//! candles, overlaps as diagonal stripes of both colours at 20%, caption rows with end ticks,
//! and the "Now" chip. Bands run on into the future slots, so the next sessions show ahead of
//! price. The hours come from `crate::sessions` (city time zones with DST).

use crate::sessions::{self, Band, City};
use crate::ui::chart::frame::ChartFrame;
use crate::ui::theme;
use egui::{Color32, CornerRadius, Pos2, Rect, Shape, Stroke, Vec2};

/// Fill of a single session, and of each colour in an overlap (design).
const FILL: f32 = 0.12;
const STRIPE: f32 = 0.20;
/// Width of one stripe, measured along the time axis.
const STRIPE_W: f32 = 6.0;
/// The "Now" chip sits under the HUD, the caption rows under it, and cards (the day readout)
/// start at `BELOW_CAPTIONS`, all from the plot's top.
const NOW_CHIP_TOP: f32 = 36.0;
const CAPTION_TOP: f32 = 70.0;
const CAPTION_ROW: f32 = 16.0;
pub const BELOW_CAPTIONS: f32 = 100.0;

/// The heights (from the plot's top, before rounding to the pixel) of the two caption rules.
pub const CAPTION_RULES: [f32; 2] = [CAPTION_TOP, CAPTION_TOP + CAPTION_ROW];

pub fn color(city: City) -> Color32 {
    match city {
        City::Sydney => theme::SESSION_SYDNEY,
        City::Tokyo => theme::SESSION_TOKYO,
        City::London => theme::SESSION_LONDON,
        City::NewYork => theme::SESSION_NEW_YORK,
    }
}

fn shown(f: &ChartFrame) -> bool {
    // Every timeframe, as the old app: on 4h and 1D a session covers part of a candle.
    f.overlays.show_sessions && !f.bars.is_empty()
}

/// The sessions overlapping the visible stretch, future slots included.
fn visible_bands(f: &ChartFrame) -> Vec<Band> {
    let left = f.index_at(f.plot.left()).floor() as isize;
    let right = f.index_at(f.plot.right()).ceil() as isize + 1;
    sessions::bands(f.time_of_index(left), f.time_of_index(right))
}

/// Screen x range of `[start, end)`, cut to the plot; `None` when nothing of it shows (or it
/// falls in a gap without bars, such as a weekend). On intraday timeframes up to 1h (where every
/// session open/close falls on a candle open), shift by half a bar so the session edge and end
/// tick sit directly on the open candle's center/gridline/crosshair instead of half a bar left.
fn x_span(f: &ChartFrame, start: i64, end: i64) -> Option<(f32, f32, f32, f32)> {
    let shift = if f.bar_secs <= 3600 { f.bar_secs / 2 } else { 0 };
    let (x0, x1) = (f.x_of_time(start + shift), f.x_of_time(end + shift));
    let (l, r) = (x0.max(f.plot.left()), x1.min(f.plot.right()));
    (r - l >= 0.5).then_some((x0, x1, l, r))
}

/// Behind the candles: plain bands and striped overlaps.
pub fn paint_bands(f: &ChartFrame) {
    if !shown(f) {
        return;
    }
    for seg in sessions::segments(&visible_bands(f)) {
        let Some((_, _, l, r)) = x_span(f, seg.start, seg.end) else { continue };
        let rect = Rect::from_min_max(Pos2::new(l, f.plot.top()), Pos2::new(r, f.plot.bottom()));
        match seg.cities.as_slice() {
            [one] => {
                f.painter.rect_filled(rect, 0.0, color(*one).gamma_multiply(FILL));
            }
            many => stripes(f, rect, many),
        }
    }
}

/// Diagonal stripes, one colour after another, clipped to `rect`.
fn stripes(f: &ChartFrame, rect: Rect, cities: &[City]) {
    let painter = f.painter.with_clip_rect(rect.intersect(f.plot));
    let h = rect.height();
    let colors: Vec<Color32> = cities.iter().map(|c| color(*c).gamma_multiply(STRIPE)).collect();
    // Anchored to the segment's left edge, so the pattern holds still while the band is on
    // screen and only pans with it.
    let mut x = rect.left() - h;
    let mut k = 0usize;
    while x < rect.right() {
        let pts = vec![
            Pos2::new(x, rect.bottom()),
            Pos2::new(x + STRIPE_W, rect.bottom()),
            Pos2::new(x + STRIPE_W + h, rect.top()),
            Pos2::new(x + h, rect.top()),
        ];
        painter.add(Shape::convex_polygon(pts, colors[k % colors.len()], Stroke::NONE));
        x += STRIPE_W;
        k += 1;
    }
}

/// The labels pass: one caption row per pair of cities, each session a ruled line with its name
/// and a tick at each end. A name goes in the middle of its session, or the first free place
/// along it, or is left out; the rule breaks around the name and anything already placed in
/// the row (order tags, the card), so it never runs through a label.
pub fn paint_captions(f: &ChartFrame) {
    if !shown(f) {
        return;
    }
    let font = theme::font_semibold(theme::FONT_SMALL);
    for band in visible_bands(f) {
        let Some((x0, x1, l, r)) = x_span(f, band.start, band.end) else { continue };
        let galley = f.painter.layout_no_wrap(band.city.name().to_string(), font.clone(), color(band.city));
        // A session too narrow at this zoom to carry its name (4h, 1D) gets no caption: a row of
        // bare ticks says nothing the bands do not. Judged on the whole session, so one cut by
        // the plot's edge keeps its rule.
        if r - l < 4.0 || x1 - x0 < galley.size().x + 24.0 {
            continue;
        }
        let c = color(band.city);
        let line = Stroke::new(1.0_f32, c.gamma_multiply(0.75));
        let y = (f.plot.top() + CAPTION_RULES[band.city.row()]).round() + 0.5;
        // The name with 6 px of air either side, where the rule stops.
        let size = galley.size() + Vec2::new(12.0, 0.0);
        let top = y - size.y * 0.5;
        let mid = Rect::from_min_size(Pos2::new((l + r - size.x) * 0.5, top), size);
        let name = if r - l > size.x + 12.0 {
            f.labels.place([mid]).or_else(|| f.labels.place_along(size, top, l + 6.0, r - 6.0))
        } else {
            None
        };
        if let Some(rect) = name {
            f.painter.galley(rect.min + Vec2::new(6.0, 0.0), galley, c);
        }
        let spans = f.labels.free_spans(y, l, r);
        for (a, b) in &spans {
            f.painter.hline(*a..=*b, y, line);
        }
        for (x, edge) in [(x0, l), (x1, r)] {
            if x == edge && spans.iter().any(|(a, b)| *a <= x && x <= *b) {
                f.painter.vline(x.round() + 0.5, y - 4.0..=y + 4.0, line);
            }
        }
    }
}

/// Furniture, before any label: the "Now" chip under the HUD (its place is reserved).
pub fn paint_now_chip(f: &ChartFrame) {
    if shown(f) {
        now_chip(f, f.now);
    }
}

/// "Now London + New York · London closes 00:00 · Sydney opens 04:00", with a dot for each
/// open session.
fn now_chip(f: &ChartFrame, now: i64) {
    let text = sessions::now_text(now, f.tz_offset_secs);
    let open: Vec<City> =
        sessions::bands(now - 86_400, now + 86_400).into_iter().filter(|b| b.start <= now && now < b.end).map(|b| b.city).collect();
    let galley = f.painter.layout_no_wrap(text, theme::font(theme::FONT_SMALL), theme::TEXT_SECONDARY);
    let dots_w = open.len() as f32 * 10.0;
    let size = Vec2::new(galley.size().x + dots_w + 2.0 * theme::SPACE_S + 3.0, 22.0);
    let rect = Rect::from_min_size(Pos2::new(f.plot.left() + theme::SPACE_S, f.plot.top() + NOW_CHIP_TOP), size);
    f.labels.reserve(rect);
    // A dark tile with an edge in the first open session's colour (Mulla's pick, 2026-12-11).
    f.painter.rect_filled(rect, CornerRadius { nw: 0, sw: 0, ne: 6, se: 6 }, theme::BG_BASE.gamma_multiply(0.92));
    let edge = open.first().map_or(theme::BORDER, |c| color(*c));
    f.painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())), CornerRadius::ZERO, edge);
    let mut x = rect.left() + theme::SPACE_S + 3.0;
    for city in open {
        f.painter.circle_filled(Pos2::new(x + 3.0, rect.center().y), 3.5, color(city));
        x += 10.0;
    }
    f.painter.galley(Pos2::new(x, rect.center().y - galley.size().y * 0.5), galley, theme::TEXT_SECONDARY);
}
