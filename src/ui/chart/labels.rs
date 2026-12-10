//! Where the chart's tags and labels go in one frame, so none covers another.
//!
//! - `stack`: one column of tags (the price axis, the order tags at the plot's right edge),
//!   each kept as near its own price as the others allow.
//! - `Labels`: the frame's board. Fixed furniture (HUD, "Now" chip, readout card) and placed
//!   tags reserve their rects; an in-plot label then takes the first free place among its
//!   candidates, or is left out. Price-axis tags are collected here from every overlay and the
//!   chart (bid, ask, crosshair, order lines, levels, ladder) and resolved as one column, painted
//!   above the grid's price labels; a grid label under a tag is skipped.

use crate::ui::chart::frame::{tag_rect, TAG_H};
use crate::ui::theme;
use egui::{Align2, Color32, CornerRadius, Painter, Pos2, Rect, Vec2};
use std::cell::RefCell;

/// One tag in a column: where its top would be on its own, its height, and how strongly it
/// keeps that place against its neighbours (the live price and the crosshair barely move).
#[derive(Debug, Clone, Copy)]
pub struct Slot {
    pub top: f32,
    pub h: f32,
    pub weight: f32,
}

/// Weights: the live price barely moves, a dragged line and the crosshair stay under the
/// pointer; the rest make room.
pub const WEIGHT_TAG: f32 = 1.0;
pub const WEIGHT_PRICE: f32 = 8.0;
pub const WEIGHT_HELD: f32 = 20.0;
pub const WEIGHT_POINTER: f32 = 200.0;

/// The tops of `items` (in their order) stacked inside `lo..hi` with at least `gap` between
/// neighbours: tags that would overlap form a block placed where it moves its members least
/// (weighted), kept inside the column; a block that meets another joins it.
pub fn stack(items: &[Slot], lo: f32, hi: f32, gap: f32) -> Vec<f32> {
    struct Block {
        members: Vec<usize>,
        top: f32,
        h: f32,
    }
    // The top that moves the members least (weighted least squares), inside the column.
    let settle = |b: &mut Block| {
        let (mut offset, mut weights, mut sum) = (0.0, 0.0, 0.0);
        for &i in &b.members {
            weights += items[i].weight;
            sum += items[i].weight * (items[i].top - offset);
            offset += items[i].h + gap;
        }
        b.h = offset - gap;
        b.top = (sum / weights).min(hi - b.h).max(lo);
    };
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| items[a].top.total_cmp(&items[b].top));
    let mut blocks: Vec<Block> = Vec::new();
    for i in order {
        let mut block = Block { members: vec![i], top: 0.0, h: 0.0 };
        settle(&mut block);
        blocks.push(block);
        while let [.., above, below] = blocks.as_slice() {
            if above.top + above.h + gap <= below.top + 1e-3 {
                break;
            }
            let below = blocks.pop().expect("two blocks");
            let above = blocks.last_mut().expect("two blocks");
            above.members.extend(below.members);
            settle(above);
        }
    }
    let mut tops = vec![0.0; items.len()];
    for b in blocks {
        let mut y = b.top;
        for i in b.members {
            tops[i] = y;
            y += items[i].h + gap;
        }
    }
    tops
}

/// A price tag on the axis: `text` centred on `y` (the price's height), an optional second line
/// under it (the bar countdown under the last price).
#[derive(Debug, Clone, PartialEq)]
pub struct AxisTag {
    pub y: f32,
    pub text: String,
    pub second: Option<String>,
    pub bg: Color32,
    pub fg: Color32,
    pub weight: f32,
}

impl AxisTag {
    pub fn new(y: f32, text: String, bg: Color32, fg: Color32) -> Self {
        AxisTag { y, text, second: None, bg, fg, weight: WEIGHT_TAG }
    }

    fn height(&self) -> f32 {
        if self.second.is_some() {
            TAG_H * 2.0 - 2.0
        } else {
            TAG_H
        }
    }
}

/// The frame's label board (see the module comment). Overlays get it through `ChartFrame`.
#[derive(Default)]
pub struct Labels {
    taken: RefCell<Vec<Rect>>,
    axis: RefCell<Vec<AxisTag>>,
}

impl Labels {
    /// Marks `rect` as used (furniture, a placed tag).
    pub fn reserve(&self, rect: Rect) {
        self.taken.borrow_mut().push(rect);
    }

    pub fn is_free(&self, rect: Rect) -> bool {
        !self.taken.borrow().iter().any(|r| r.intersects(rect))
    }

    /// The first free candidate, reserved; `None` when every one is taken.
    pub fn place(&self, candidates: impl IntoIterator<Item = Rect>) -> Option<Rect> {
        let rect = candidates.into_iter().find(|r| self.is_free(*r))?;
        self.reserve(rect);
        Some(rect)
    }

    /// A `size` rect with its top at `top`, as far left as possible from `from_x`, sliding right
    /// past whatever is in the way, but not past `to_x`; reserved.
    pub fn place_along(&self, size: Vec2, top: f32, from_x: f32, to_x: f32) -> Option<Rect> {
        let mut x = from_x;
        while x + size.x <= to_x {
            let rect = Rect::from_min_size(Pos2::new(x, top), size);
            let blocker = self.taken.borrow().iter().filter(|r| r.intersects(rect)).map(|r| r.right()).reduce(f32::max);
            match blocker {
                None => {
                    self.reserve(rect);
                    return Some(rect);
                }
                Some(right) => x = right + 4.0,
            }
        }
        None
    }

    /// The parts of the horizontal segment `from..to` at `y` that no reserved rect covers.
    pub fn free_spans(&self, y: f32, from: f32, to: f32) -> Vec<(f32, f32)> {
        let mut cuts: Vec<(f32, f32)> =
            self.taken.borrow().iter().filter(|r| r.y_range().contains(y)).map(|r| (r.left(), r.right())).collect();
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Vec::new();
        let mut x = from;
        for (l, r) in cuts {
            if l > x {
                out.push((x, l.min(to)));
            }
            x = x.max(r);
            if x >= to {
                break;
            }
        }
        if x < to {
            out.push((x, to));
        }
        out.retain(|(a, b)| b > a);
        out
    }

    /// Adds a price tag to the axis column (painted by `paint_axis`).
    pub fn axis_tag(&self, tag: AxisTag) {
        self.axis.borrow_mut().push(tag);
    }

    /// Every axis tag with its rect in `axis`, stacked without overlap.
    pub fn resolve_axis(&self, axis: Rect) -> Vec<(AxisTag, Rect)> {
        let tags = self.axis.borrow();
        let slots: Vec<Slot> = tags.iter().map(|t| Slot { top: t.y - TAG_H * 0.5, h: t.height(), weight: t.weight }).collect();
        let tops = stack(&slots, axis.top(), axis.bottom(), 1.0);
        tags.iter()
            .zip(tops)
            .map(|(t, top)| {
                let rect = tag_rect(axis, top + t.height() * 0.5, t.height());
                (t.clone(), rect)
            })
            .collect()
    }
}

/// Paints resolved axis tags.
pub fn paint_axis(painter: &Painter, tags: &[(AxisTag, Rect)]) {
    let font = theme::font_numbers(theme::FONT_SMALL);
    for (t, rect) in tags {
        painter.rect_filled(*rect, CornerRadius::same(3), t.bg);
        painter.text(Pos2::new(rect.center().x, rect.top() + TAG_H * 0.5), Align2::CENTER_CENTER, &t.text, font.clone(), t.fg);
        if let Some(second) = &t.second {
            painter.text(Pos2::new(rect.center().x, rect.top() + TAG_H * 1.5 - 2.0), Align2::CENTER_CENTER, second, font.clone(), t.fg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(top: f32) -> Slot {
        Slot { top, h: 10.0, weight: 1.0 }
    }

    fn close(got: Vec<f32>, want: &[f32]) {
        assert!(got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3), "{got:?} vs {want:?}");
    }

    #[test]
    fn tags_apart_stay_where_they_are() {
        close(stack(&[slot(0.0), slot(50.0)], 0.0, 100.0, 0.0), &[0.0, 50.0]);
    }

    #[test]
    fn overlapping_tags_share_the_move() {
        // 40 and 45: a block of two, its top at the mean of 40 and 45 - 10 = 37.5.
        close(stack(&[slot(45.0), slot(40.0)], 0.0, 100.0, 0.0), &[47.5, 37.5]);
        // Weighted 9 to 1, the heavy tag hardly moves: (9 x 40 + 35) / 10 = 39.5.
        let heavy = Slot { weight: 9.0, ..slot(40.0) };
        close(stack(&[heavy, slot(45.0)], 0.0, 100.0, 0.0), &[39.5, 49.5]);
        // A 1 px gap: offsets 0 and 11, (40 + 34) / 2 = 37.
        close(stack(&[slot(40.0), slot(45.0)], 0.0, 100.0, 1.0), &[37.0, 48.0]);
    }

    #[test]
    fn a_block_that_meets_the_next_tag_takes_it_in() {
        // 10 and 12 make [6, 16], whose bottom (26) passes 24: all three, (10 + 2 + 4) / 3.
        close(stack(&[slot(10.0), slot(12.0), slot(24.0)], 0.0, 100.0, 0.0), &[5.333, 15.333, 25.333]);
        // 10, 15 make [7.5, 17.5], ending at 27.5, clear of 30.
        close(stack(&[slot(10.0), slot(15.0), slot(30.0)], 0.0, 100.0, 0.0), &[7.5, 17.5, 30.0]);
    }

    #[test]
    fn blocks_stay_inside_the_column() {
        // 95 and 96 at the bottom of 0..100: the block of 20 ends at 100.
        close(stack(&[slot(95.0), slot(96.0)], 0.0, 100.0, 0.0), &[80.0, 90.0]);
        // Above the top: pinned to it, the next one under it.
        close(stack(&[slot(-30.0), slot(2.0)], 0.0, 100.0, 0.0), &[0.0, 10.0]);
    }

    #[test]
    fn labels_take_the_first_free_place_or_none() {
        let board = Labels::default();
        board.reserve(Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(100.0, 20.0)));
        let size = Vec2::new(40.0, 10.0);
        // Slides past the reserved rect: 100 + 4.
        assert_eq!(board.place_along(size, 5.0, 8.0, 300.0), Some(Rect::from_min_size(Pos2::new(104.0, 5.0), size)));
        // Now that one is taken too: past it, 148.
        assert_eq!(board.place_along(size, 5.0, 8.0, 300.0).map(|r| r.left()), Some(148.0));
        assert_eq!(board.place_along(size, 5.0, 8.0, 180.0), None, "no room before 180");
        // A rule along y = 10 from 0 to 250 is cut by the three rects.
        assert_eq!(board.free_spans(10.0, 0.0, 250.0), vec![(100.0, 104.0), (144.0, 148.0), (188.0, 250.0)]);
    }

    #[test]
    fn axis_tags_resolve_as_one_column() {
        let board = Labels::default();
        let axis = Rect::from_min_max(Pos2::new(900.0, 0.0), Pos2::new(972.0, 400.0));
        board.axis_tag(AxisTag { weight: WEIGHT_PRICE, ..AxisTag::new(200.0, "bid".into(), Color32::RED, Color32::WHITE) });
        board.axis_tag(AxisTag::new(205.0, "TP".into(), Color32::RED, Color32::WHITE));
        let got = board.resolve_axis(axis);
        let (bid, tp) = (got[0].1, got[1].1);
        assert!(!bid.intersects(tp), "{bid:?} {tp:?}");
        // The bid moves 1/9 of the 14 px the pair must open up (18 + 1 gap - 5).
        assert!((bid.center().y - (200.0 - 14.0 / 9.0)).abs() < 1e-3, "{bid:?}");
    }

    /// A small deterministic generator, so the property tests need no crate.
    struct Lcg(u64);

    impl Lcg {
        fn unit(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        }
        fn pick<T: Copy>(&mut self, from: &[T]) -> T {
            from[((self.unit() * from.len() as f32) as usize).min(from.len() - 1)]
        }
    }

    /// The pile-up the Phase 3 review found: whatever the prices, weights and two-line tags, axis
    /// tags that have room never overlap (1 px apart, less `stack`'s 1e-3 merge slack) and stay
    /// inside the axis. With more tags than the axis holds they cannot all fit; that case is
    /// left out.
    #[test]
    fn axis_tags_that_fit_never_overlap_and_stay_on_the_axis() {
        let mut rng = Lcg(7);
        let weights = [WEIGHT_TAG, WEIGHT_PRICE, WEIGHT_HELD, WEIGHT_POINTER];
        let mut fitted = 0;
        for case in 0..1000 {
            let height = 200.0 + rng.unit() * 700.0;
            let axis = Rect::from_min_max(Pos2::new(900.0, 30.0), Pos2::new(972.0, 30.0 + height));
            let board = Labels::default();
            let count = 1 + (rng.unit() * 12.0) as usize;
            for _ in 0..count {
                // Mostly on the axis, some just past either end (dragged lines pinned there).
                let y = axis.top() - 20.0 + rng.unit() * (height + 40.0);
                let second = (rng.unit() < 0.2).then(|| "00:26".to_string());
                board.axis_tag(AxisTag { second, weight: rng.pick(&weights), ..AxisTag::new(y, "3,773.460".into(), Color32::RED, Color32::WHITE) });
            }
            let mut rects: Vec<Rect> = board.resolve_axis(axis).into_iter().map(|(_, r)| r).collect();
            let needed: f32 = rects.iter().map(|r| r.height()).sum::<f32>() + (rects.len() - 1) as f32;
            if needed > axis.height() {
                continue;
            }
            fitted += 1;
            rects.sort_by(|a, b| a.top().total_cmp(&b.top()));
            for pair in rects.windows(2) {
                assert!(pair[1].top() - pair[0].bottom() >= 0.999, "case {case}: {:?} and {:?} overlap", pair[0], pair[1]);
            }
            for r in &rects {
                assert!(r.top() >= axis.top() - 1e-3 && r.bottom() <= axis.bottom() + 1e-3, "case {case}: {r:?} leaves {axis:?}");
            }
        }
        assert!(fitted > 800, "only {fitted} of 1000 cases fitted");
    }
}
