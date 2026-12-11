//! Shared widgets for the rebuilt UI. Each one keeps the fixed-slot rule (design "Layout and the
//! fixed-slot rule"): its size comes from the caller, never from the data it shows.

use crate::ui::theme;
use egui::{
    Align2, Color32, CornerRadius, Id, Margin, Order, Painter, Pos2, Rect, Response, RichText,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};
use std::collections::BTreeMap;

// =============================================================================================
// Slots
// =============================================================================================

/// Named rects of every slot drawn this frame, kept in egui memory. The fixed-slot test renders
/// the app with different data and asserts these rects are identical.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SlotRegistry {
    rects: BTreeMap<String, Rect>,
}

impl SlotRegistry {
    fn id() -> Id {
        Id::new("aurum.slot_registry")
    }

    /// Forgets last frame's slots. Called once at the start of every frame.
    pub fn begin_frame(ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(Self::id(), SlotRegistry::default()));
    }

    /// Records a rect drawn by something other than `slot` (panels, the tab body).
    pub fn record(ctx: &egui::Context, name: &str, rect: Rect) {
        ctx.data_mut(|d| {
            let reg = d.get_temp_mut_or_default::<SlotRegistry>(Self::id());
            let previous = reg.rects.insert(name.to_string(), rect);
            debug_assert!(previous.is_none(), "slot {name:?} drawn twice in one frame");
        });
    }

    /// The slots drawn so far this frame.
    #[cfg_attr(not(test), expect(dead_code, reason = "toolkit for later phases; delete this line once used"))]
    pub fn current(ctx: &egui::Context) -> SlotRegistry {
        ctx.data(|d| d.get_temp::<SlotRegistry>(Self::id()).unwrap_or_default())
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "toolkit for later phases; delete this line once used"))]
    pub fn get(&self, name: &str) -> Option<Rect> {
        self.rects.get(name).copied()
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "toolkit for later phases; delete this line once used"))]
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.rects.keys().map(String::as_str)
    }
}

/// Allocates exactly `size` in `ui`, records it as slot `name`, and runs `add` inside it with a
/// clip rect of the slot, so content can never grow or move the slot.
pub fn slot<R>(ui: &mut Ui, name: &str, size: Vec2, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    SlotRegistry::record(ui.ctx(), name, rect);
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(*ui.layout()));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    add(&mut child)
}

// =============================================================================================
// Frames
// =============================================================================================

pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::BG_CARD)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(CornerRadius::same(theme::RADIUS_M))
        .inner_margin(Margin::same(theme::CARD_PADDING))
}

pub fn tinted_frame(fill: Color32, border: Color32) -> egui::Frame {
    card_frame().fill(fill).stroke(Stroke::new(1.0_f32, border))
}

/// A card: the card surface, border, 8 px corners and 14 px padding.
#[expect(dead_code, reason = "toolkit for later phases; delete this line once used")]
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_frame()
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

// =============================================================================================
// Pop-overs and Esc
// =============================================================================================

fn open_popovers_id() -> Id {
    Id::new("aurum.open_popovers")
}

fn popover_rects_id() -> Id {
    Id::new("aurum.popover_rects")
}

fn popover_parent_id() -> Id {
    Id::new("aurum.popover_parent")
}

fn popover_drawn_id() -> Id {
    Id::new("aurum.popover_drawn")
}

/// Closes every open pop-over that was not drawn this frame (its cell hid, or its data went
/// away), so none stays open unseen, swallowing Esc and coming back later. Call once a frame,
/// after everything is drawn.
pub fn close_undrawn_popovers(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    let drawn = ctx.data(|d| d.get_temp::<(u64, Vec<String>)>(popover_drawn_id())).filter(|(p, _)| *p == pass).map(|(_, ids)| ids).unwrap_or_default();
    let open = open_popovers(ctx);
    let kept: Vec<String> = open.iter().take_while(|id| drawn.contains(id)).cloned().collect();
    if kept.len() != open.len() {
        set_open_popovers(ctx, kept);
    }
}

/// The open pop-overs, outermost first: one, or a pop-over and those opened from inside it.
pub fn open_popovers(ctx: &egui::Context) -> Vec<String> {
    ctx.data(|d| d.get_temp::<Vec<String>>(open_popovers_id())).unwrap_or_default()
}

fn set_open_popovers(ctx: &egui::Context, ids: Vec<String>) {
    ctx.data_mut(|d| d.insert_temp(open_popovers_id(), ids));
}

/// The innermost open pop-over, if any.
#[cfg(test)]
pub fn open_popover(ctx: &egui::Context) -> Option<String> {
    open_popovers(ctx).pop()
}

/// Opens `id` alone, or closes every pop-over.
pub fn set_open_popover(ctx: &egui::Context, id: Option<&str>) {
    set_open_popovers(ctx, id.map(|i| vec![i.to_string()]).unwrap_or_default());
}

/// Where pop-over `id` was last drawn.
pub fn popover_rect(ctx: &egui::Context, id: &str) -> Option<Rect> {
    ctx.data(|d| d.get_temp::<std::collections::HashMap<String, Rect>>(popover_rects_id())).and_then(|m| m.get(id).copied())
}

/// Opens or closes `id`. Called while a pop-over's content is drawn (a chip inside "More"), it
/// opens `id` on top of that pop-over, which stays open; otherwise `id` replaces whatever was open.
/// Closing a pop-over closes the ones opened from inside it.
pub fn toggle_popover(ctx: &egui::Context, id: &str) {
    let mut open = open_popovers(ctx);
    if let Some(at) = open.iter().position(|o| o == id) {
        open.truncate(at);
    } else {
        let parent = ctx.data(|d| d.get_temp::<Option<String>>(popover_parent_id())).flatten();
        match parent.and_then(|p| open.iter().position(|o| *o == p)) {
            Some(at) => open.truncate(at + 1),
            None => open.clear(),
        }
        open.push(id.to_string());
    }
    set_open_popovers(ctx, open);
}

/// Shows pop-over `id` if it is open: a floating card anchored under `anchor` (it never pushes
/// content). A press outside it, its anchor and any pop-over opened from inside it closes it (and
/// those); Esc closes the innermost through `handle_escape`.
pub fn popover(ctx: &egui::Context, id: &str, anchor: Rect, width: f32, add: impl FnOnce(&mut Ui)) {
    let open = open_popovers(ctx);
    let Some(at) = open.iter().position(|o| o == id) else { return };
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let drawn = d.get_temp_mut_or_default::<(u64, Vec<String>)>(popover_drawn_id());
        if drawn.0 != pass {
            *drawn = (pass, Vec::new());
        }
        drawn.1.push(id.to_string());
    });
    let outer = ctx.data(|d| d.get_temp::<Option<String>>(popover_parent_id())).flatten();
    ctx.data_mut(|d| d.insert_temp(popover_parent_id(), Some(id.to_string())));
    let area = egui::Area::new(Id::new(("aurum.popover", id)))
        .order(Order::Foreground)
        .fixed_pos(anchor.left_bottom() + Vec2::new(0.0, theme::SPACE_XS))
        .constrain(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::BG_POPOVER)
                .stroke(Stroke::new(1.0_f32, theme::BORDER_POPOVER))
                .corner_radius(CornerRadius::same(theme::RADIUS_M))
                .inner_margin(Margin::same(theme::CARD_PADDING))
                .show(ui, |ui| {
                    ui.set_width(width);
                    add(ui)
                });
        });
    ctx.data_mut(|d| d.insert_temp(popover_parent_id(), outer));
    let rect = area.response.rect;
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<std::collections::HashMap<String, Rect>>(popover_rects_id())
            .insert(id.to_string(), rect)
    });
    // Pop-overs opened from inside this one count as inside it.
    let children: Vec<Rect> = open[at + 1..].iter().filter_map(|c| popover_rect(ctx, c)).collect();
    let pressed_outside = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !rect.contains(p) && !anchor.contains(p) && !children.iter().any(|c| c.contains(p)))
    });
    if pressed_outside {
        let mut now = open_popovers(ctx);
        if let Some(at) = now.iter().position(|o| o == id) {
            now.truncate(at);
            set_open_popovers(ctx, now);
        }
    }
}

/// What an Esc press did this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Escape {
    NotPressed,
    ClosedPopover,
    ClosedMenu,
    /// Nothing floating was open: the caller does its own Esc work (disarm, re-lock).
    Unhandled,
}

/// Esc order (design): the open pop-over first, then an open menu (egui popup), else unhandled.
/// Call once per frame before drawing; it consumes the key when it closes something.
pub fn handle_escape(ctx: &egui::Context) -> Escape {
    if !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        return Escape::NotPressed;
    }
    let consumed = || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let mut open = open_popovers(ctx);
    if open.pop().is_some() {
        set_open_popovers(ctx, open);
        consumed();
        Escape::ClosedPopover
    } else if ctx.memory(|m| m.any_popup_open()) {
        ctx.memory_mut(|m| m.close_popup());
        consumed();
        Escape::ClosedMenu
    } else {
        Escape::Unhandled
    }
}

// =============================================================================================
// Overlay
// =============================================================================================

/// Draws a scrim (~80%) over `rect` and `add`'s content on it, so the section underneath stays
/// laid out but receives no clicks, drags or hovers. It lives in the same layer as what it covers,
/// registered after it (the topmost widget takes the pointer), so wheel scrolling still reaches a
/// scroll area around it (Phase 1 review). Call it after drawing what it covers.
pub fn overlay<R>(ui: &mut Ui, id_salt: &str, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.interact(rect, ui.id().with(("aurum.overlay", id_salt)), Sense::click_and_drag());
    ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_M), theme::SCRIM);
    let mut inner = ui.new_child(UiBuilder::new().max_rect(rect.shrink(theme::SPACE_L)));
    add(&mut inner)
}

// =============================================================================================
// Controls
// =============================================================================================

/// A row of equal segments filling `size`; returns true when the selection changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, size: Vec2, value: &mut T, options: &[(T, &str)]) -> bool {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_S), theme::BG_BASE);
    painter.rect_stroke(rect, CornerRadius::same(theme::RADIUS_S), Stroke::new(1.0_f32, theme::BORDER), StrokeKind::Inside);
    let seg_w = rect.width() / options.len().max(1) as f32;
    let mut changed = false;
    for (i, (opt, label)) in options.iter().enumerate() {
        let seg = Rect::from_min_size(rect.min + Vec2::new(seg_w * i as f32, 0.0), Vec2::new(seg_w, rect.height()));
        let resp = ui.interact(seg, ui.id().with(("segment", i)), Sense::click());
        let selected = *value == *opt;
        if selected {
            painter.rect_filled(seg.shrink(2.0), CornerRadius::same(theme::RADIUS_S - 2), theme::BG_RAISED);
        } else if resp.hovered() {
            painter.rect_filled(seg.shrink(2.0), CornerRadius::same(theme::RADIUS_S - 2), theme::BG_CARD);
        }
        let color = if selected { theme::TEXT } else { theme::TEXT_SECONDARY };
        let font = if selected { theme::font_semibold(theme::FONT_BODY) } else { theme::font(theme::FONT_BODY) };
        painter.text(seg.center(), Align2::CENTER_CENTER, *label, font, color);
        if resp.clicked() && !selected {
            *value = *opt;
            changed = true;
        }
    }
    changed
}

/// An on/off switch (32 x 18); returns its response (`changed()` when flipped).
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(32.0, 18.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool(resp.id, *on);
    let track = if *on { theme::GOLD } else { theme::BG_RAISED };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(9), track);
    painter.rect_stroke(rect, CornerRadius::same(9), Stroke::new(1.0_f32, theme::BORDER_POPOVER), StrokeKind::Inside);
    let x = egui::lerp((rect.left() + 9.0)..=(rect.right() - 9.0), t);
    let knob = if *on { theme::TEXT_ON_ACCENT } else { theme::TEXT_SECONDARY };
    painter.circle_filled(Pos2::new(x, rect.center().y), 6.0, knob);
    resp
}

// ---------------------------------------------------------------------------------------------
// Stepper (Phase 6 "Stepper contract")
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StepUnit {
    Lots,
    Dollars,
    /// A whole number of orders.
    Count,
}

/// How a stepper moves a value: one step, and the clamp range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepRule {
    pub step: f64,
    pub min: f64,
    pub max: f64,
    pub unit: StepUnit,
}

impl StepRule {
    /// Lots: one step is the broker's `volume_step` (0.01 here, never a whole lot), clamped to
    /// the broker minimum and today's frozen Iron Guard per-order cap.
    pub fn lots(volume_step: f64, volume_min: f64, per_order_cap: f64) -> Self {
        let step = if volume_step > 0.0 { volume_step } else { 0.01 };
        let min = volume_min.max(step);
        StepRule { step, min, max: per_order_cap.max(min), unit: StepUnit::Lots }
    }

    /// A number of orders, 1 to 20 (D3.3 "Any").
    pub fn count() -> Self {
        StepRule { step: 1.0, min: 1.0, max: 20.0, unit: StepUnit::Count }
    }

    /// Take profit / stop loss in dollars: one step is $1, minimum $1.
    pub fn dollars() -> Self {
        StepRule { step: 1.0, min: 1.0, max: f64::INFINITY, unit: StepUnit::Dollars }
    }

    fn decimals(&self) -> usize {
        match self.unit {
            StepUnit::Lots => ((-self.step.log10()).ceil().max(0.0) as usize).min(4),
            StepUnit::Dollars | StepUnit::Count => 0,
        }
    }

    /// `value` moved by `steps` steps (snapped to the step grid), clamped.
    pub fn apply(&self, value: f64, steps: i32) -> f64 {
        let on_grid = (value / self.step).round();
        let moved = (on_grid + steps as f64) * self.step;
        ((moved.clamp(self.min, self.max)) * 1e8).round() / 1e8
    }

    /// The value as the stepper shows it: `0.05` lots, `$25`.
    pub fn format(&self, value: f64) -> String {
        match self.unit {
            StepUnit::Lots => format!("{:.*}", self.decimals(), value),
            StepUnit::Dollars if value.fract().abs() < 1e-9 => format!("${value:.0}"),
            StepUnit::Dollars => theme::fmt_money(value),
            StepUnit::Count => format!("{value:.0}"),
        }
    }

    /// The value as a text field holds it: `0.05` lots, `5` or `2.50` dollars, `3` orders.
    pub fn plain(&self, value: f64) -> String {
        match self.unit {
            StepUnit::Lots => format!("{:.*}", self.decimals(), value),
            StepUnit::Dollars if value.fract().abs() < 1e-9 => format!("{value:.0}"),
            StepUnit::Dollars => format!("{value:.2}"),
            StepUnit::Count => format!("{value:.0}"),
        }
    }

    /// A button's label: the amount it adds or takes off, "+0.01" lots, "\u{2212}$5".
    pub fn button_label(&self, steps: i32) -> String {
        let sign = if steps > 0 { '+' } else { theme::MINUS };
        let amount = self.step * steps.unsigned_abs() as f64;
        match self.unit {
            StepUnit::Lots => format!("{sign}{:.*}", self.decimals(), amount),
            StepUnit::Dollars => format!("{sign}${amount:.0}"),
            StepUnit::Count => format!("{sign}{amount:.0}"),
        }
    }

    /// Tooltip for a button: the exact amount it adds or takes off.
    pub fn describe(&self, steps: i32) -> String {
        let verb = if steps > 0 { "Add" } else { "Take off" };
        let amount = self.step * steps.unsigned_abs() as f64;
        match self.unit {
            StepUnit::Lots => format!("{verb} {:.*} lots", self.decimals(), amount),
            StepUnit::Dollars => format!("{verb} ${amount:.0}"),
            StepUnit::Count => format!("{verb} {amount:.0} orders"),
        }
    }
}

/// The buttons a stepper shows, in order around the value.
pub const STEPPER_STEPS: [i32; 4] = [-5, -1, 1, 5];
/// The step buttons' figures, a size under the small text so "+0.05" fits a narrow row.
const STEP_FONT: f32 = theme::FONT_SMALL - 1.0;

/// `−5 −1 [value] +1 +5`; returns true when a button was pressed (the value may stay the same
/// at a clamp; a TP/SL caller still turns its band on). Fixed size: buttons 30 px, the value
/// cell `value_width`, all `theme::CONTROL_H` high.
pub fn stepper(ui: &mut Ui, id_salt: &str, rule: &StepRule, value: &mut f64, value_width: f32) -> bool {
    let shown = rule.format(*value);
    let pressed = ui
        .push_id(id_salt, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let mut pressed = None;
                for (i, steps) in STEPPER_STEPS.into_iter().enumerate() {
                    if i == 2 {
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(value_width, theme::CONTROL_H), Sense::hover());
                        // A box of its own, which also reads on the ticket's dark tiles.
                        ui.painter().rect(rect, CornerRadius::same(theme::RADIUS_S), theme::BG_BASE, Stroke::new(1.0_f32, theme::BORDER), StrokeKind::Inside);
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            &shown,
                            theme::font_numbers(theme::FONT_BODY),
                            theme::TEXT,
                        );
                    }
                    // The button says what it adds: "+0.01" lots, "+$5" (Mulla, 2026-12-11).
                    let text = rule.button_label(steps);
                    let font = theme::font_numbers(STEP_FONT);
                    let w = (ui.painter().layout_no_wrap(text.clone(), font.clone(), theme::TEXT).size().x + 8.0).max(26.0);
                    let resp = ui
                        .add_sized([w, theme::CONTROL_H], egui::Button::new(RichText::new(text).font(font)))
                        .on_hover_text(rule.describe(steps));
                    if resp.clicked() {
                        pressed = Some(steps);
                    }
                }
                pressed
            })
            .inner
        })
        .inner;
    match pressed {
        Some(steps) => {
            *value = rule.apply(*value, steps);
            true
        }
        None => false,
    }
}

/// What a value box keeps of typed text: the digits and the first point.
pub fn numeric_text(typed: &str) -> String {
    let mut point = false;
    typed
        .chars()
        .filter(|c| match c {
            '0'..='9' => true,
            '.' if !point => {
                point = true;
                true
            }
            _ => false,
        })
        .collect()
}

/// A value box's text after `steps` steps of `rule`, from what is typed (from the rule's minimum
/// when it cannot be read).
pub fn step_text(rule: &StepRule, text: &str, steps: i32) -> String {
    let value = text.trim().parse::<f64>().ok().filter(|v| v.is_finite()).unwrap_or(rule.min);
    rule.plain(rule.apply(value, steps))
}

/// The value box's height.
pub const VALUE_BOX_H: f32 = 34.0;

/// A value to type by hand, with one step of `rule` on each side (Mulla's pick for the ticket,
/// "B", 2026-12-12): [\u{2212}] [ $5 ] [+]. The box is a text field holding `text`; `prefix`
/// ("$") is drawn before the figure. Returns true when the text changed, typed or stepped.
pub fn value_box(ui: &mut Ui, id_salt: &str, rule: &StepRule, text: &mut String, prefix: &str) -> bool {
    let mut changed = false;
    ui.push_id(id_salt, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let btn = Vec2::new(32.0, VALUE_BOX_H);
            let w = ui.available_width();
            let step = |ui: &mut Ui, steps: i32| {
                let word = if steps < 0 { theme::MINUS.to_string() } else { "+".into() };
                ui.add_sized(btn, egui::Button::new(RichText::new(word).font(theme::font_semibold(theme::FONT_TITLE))))
                    .on_hover_text(rule.describe(steps))
                    .clicked()
            };
            if step(ui, -1) {
                *text = step_text(rule, text, -1);
                changed = true;
            }
            let box_w = (w - 2.0 * btn.x - 12.0).max(40.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(box_w, VALUE_BOX_H), Sense::hover());
            let font = theme::font_numbers(theme::FONT_TITLE + 2.0);
            let edit = egui::TextEdit::singleline(text)
                .font(font.clone())
                .horizontal_align(egui::Align::Center)
                .vertical_align(egui::Align::Center)
                .frame(false)
                .char_limit(10)
                .margin(egui::Margin::symmetric(4, 0));
            let resp = ui.put(rect.shrink2(Vec2::new(prefix.len() as f32 * 6.0 + 4.0, 1.0)), edit);
            let focused = resp.has_focus();
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(theme::RADIUS_S),
                Stroke::new(1.0_f32, if focused { theme::GOLD } else if resp.hovered() { theme::TEXT_MUTED } else { theme::BORDER_POPOVER }),
                StrokeKind::Inside,
            );
            if !prefix.is_empty() {
                // The prefix sits just before the centred figure.
                let fig = ui.painter().layout_no_wrap(text.clone(), font.clone(), theme::TEXT).size().x;
                let x = rect.center().x - fig / 2.0 - 2.0;
                ui.painter().text(Pos2::new(x, rect.center().y), Align2::RIGHT_CENTER, prefix, font.clone(), theme::TEXT_SECONDARY);
            }
            if resp.changed() {
                let kept = numeric_text(text);
                if kept != *text {
                    *text = kept;
                }
                changed = true;
            }
            if resp.lost_focus() && text.trim().parse::<f64>().is_ok() {
                // Leaving the box tidies the figure onto the rule's grid and range.
                let tidy = step_text(rule, text, 0);
                if tidy != *text {
                    *text = tidy;
                    changed = true;
                }
            }
            if step(ui, 1) {
                *text = step_text(rule, text, 1);
                changed = true;
            }
        });
    });
    changed
}

/// A row of quick amounts as outlined chips, the one equal to `current` in gold; returns the
/// amount clicked.
pub fn amount_chips(ui: &mut Ui, id_salt: &str, rule: &StepRule, amounts: &[f64], current: Option<f64>, prefix: &str) -> Option<f64> {
    let mut picked = None;
    ui.push_id(id_salt, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            for &v in amounts {
                let on = current.is_some_and(|c| (c - v).abs() < 1e-9);
                let words = format!("{prefix}{}", rule.plain(v));
                let font = theme::font_numbers(theme::FONT_SMALL);
                let gw = ui.painter().layout_no_wrap(words.clone(), font.clone(), theme::TEXT).size().x;
                let (r, resp) = ui.allocate_exact_size(Vec2::new(gw + 18.0, 22.0), Sense::click());
                let color = if on { theme::GOLD } else if resp.hovered() { theme::TEXT } else { theme::TEXT_SECONDARY };
                let fill = if on { theme::GOLD.gamma_multiply(0.12) } else { Color32::TRANSPARENT };
                ui.painter().rect(r, CornerRadius::same(11), fill, Stroke::new(1.0_f32, if on { theme::GOLD } else { theme::BORDER_POPOVER }), StrokeKind::Inside);
                ui.painter().text(r.center(), Align2::CENTER_CENTER, words, font, color);
                if resp.clicked() {
                    picked = Some(v);
                }
            }
        });
    });
    picked
}

// ---------------------------------------------------------------------------------------------
// Two-step button
// ---------------------------------------------------------------------------------------------

/// A second click confirms within this window, else the button re-arms.
pub const CONFIRM_WINDOW_S: f64 = 3.0;
/// A second click this soon after arming is ignored (an accidental double-click).
pub const DOUBLE_CLICK_GUARD_S: f64 = 0.4;

/// One click on a two-step button armed at `armed_at`; returns the new arm time and whether
/// the action is confirmed.
pub fn two_step_click(armed_at: Option<f64>, now: f64) -> (Option<f64>, bool) {
    match armed_at {
        Some(at) if now - at > CONFIRM_WINDOW_S => (Some(now), false),
        Some(at) if now - at < DOUBLE_CLICK_GUARD_S => (Some(at), false),
        Some(_) => (None, true),
        None => (Some(now), false),
    }
}

pub fn two_step_is_armed(armed_at: Option<f64>, now: f64) -> bool {
    armed_at.is_some_and(|at| now - at <= CONFIRM_WINDOW_S)
}

/// A button that needs two clicks, drawn in `rect`: the first arms it (the caller shows its
/// confirm label when `button` is called with `true`), the second within 3 s (and not within
/// 400 ms) confirms. A disabled button forgets an armed click. Returns the button's response and
/// whether this click confirmed.
pub fn two_step_button<'a>(ui: &mut Ui, rect: Rect, id: Id, enabled: bool, button: impl FnOnce(bool) -> egui::Button<'a>) -> (Response, bool) {
    let now = ui.input(|i| i.time);
    let mut armed_at = ui.data(|d| d.get_temp::<Option<f64>>(id).flatten());
    if !enabled && armed_at.is_some() {
        armed_at = None;
        ui.data_mut(|d| d.insert_temp::<Option<f64>>(id, None));
    }
    let armed = two_step_is_armed(armed_at, now);
    let resp = ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| ui.add_enabled(enabled, button(armed).min_size(rect.size()))).inner;
    if !resp.clicked() {
        return (resp, false);
    }
    let (next, confirmed) = two_step_click(armed_at, now);
    ui.data_mut(|d| d.insert_temp(id, next));
    (resp, confirmed)
}

// =============================================================================================
// Display
// =============================================================================================

/// A pill painted in `rect` (a badge or a tag in a painted row).
pub fn pill_in(painter: &egui::Painter, rect: Rect, s: &str, fg: Color32, bg: Color32) {
    painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_S), bg);
    painter.text(rect.center(), Align2::CENTER_CENTER, s, theme::font_semibold(theme::FONT_SMALL), fg);
}

/// A right-pointing arrow painted as a shape, centred at `at` (design: arrows are shapes, not
/// font glyphs).
pub fn arrow_right(painter: &egui::Painter, at: Pos2, color: Color32) {
    let s = Stroke::new(1.2_f32, color);
    painter.line_segment([at - Vec2::new(6.0, 0.0), at + Vec2::new(5.0, 0.0)], s);
    painter.line_segment([at + Vec2::new(5.0, 0.0), at + Vec2::new(1.5, -3.5)], s);
    painter.line_segment([at + Vec2::new(5.0, 0.0), at + Vec2::new(1.5, 3.5)], s);
}

/// A fixed-size bar filled to `fraction` (0..1).
pub fn progress_bar(ui: &mut Ui, size: Vec2, fraction: f64, color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let radius = CornerRadius::same((size.y / 2.0).min(255.0) as u8);
    // The empty track a step above the darkest surface, so it shows on dark tiles and cards alike.
    ui.painter().rect_filled(rect, radius, theme::BG_RAISED);
    let w = rect.width() * (fraction as f32).clamp(0.0, 1.0);
    if w > 0.5 {
        ui.painter().rect_filled(Rect::from_min_size(rect.min, Vec2::new(w, rect.height())), radius, color);
    }
    resp
}

/// A small rounded label chip, exactly as big as its text plus padding (it never stretches to
/// the row it sits in).
pub fn pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), theme::font_semibold(theme::FONT_SMALL), fg);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + Vec2::new(16.0, 6.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(theme::RADIUS_S), bg);
    painter.rect_stroke(rect, CornerRadius::same(theme::RADIUS_S), Stroke::new(1.0_f32, fg.gamma_multiply(0.45)), StrokeKind::Inside);
    painter.galley(rect.center() - galley.size() / 2.0, galley, fg);
    resp
}

// ---------------------------------------------------------------------------------------------
// Painted shapes (▲ ▼ ◆ →), never font glyphs.
// ---------------------------------------------------------------------------------------------

/// ▲ centred on `center`, `size` wide.
pub fn triangle_up(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let h = size * 0.5;
    let pts = vec![
        Pos2::new(center.x, center.y - h),
        Pos2::new(center.x + h, center.y + h),
        Pos2::new(center.x - h, center.y + h),
    ];
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// ▼ centred on `center`, `size` wide.
pub fn triangle_down(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let h = size * 0.5;
    let pts = vec![
        Pos2::new(center.x - h, center.y - h),
        Pos2::new(center.x + h, center.y - h),
        Pos2::new(center.x, center.y + h),
    ];
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// ◆ centred on `center`, `size` across.
/// A shield with a small check inside, about 11 px tall, centred at `c` (the Guard's mark).
pub fn shield(painter: &Painter, c: Pos2, color: Color32) {
    let v = Vec2::new;
    let outline = [v(-4.5, -4.0), v(0.0, -5.5), v(4.5, -4.0), v(4.5, 0.0), v(0.0, 5.5), v(-4.5, 0.0)].map(|p| c + p);
    painter.add(egui::Shape::closed_line(outline.to_vec(), Stroke::new(1.3_f32, color)));
    painter.add(egui::Shape::line([v(-2.0, 0.0), v(-0.5, 1.6), v(2.2, -1.4)].map(|p| c + p).to_vec(), Stroke::new(1.2_f32, color)));
}

/// The points of an arc on a ring of radius `r` at `c`: clockwise from the top, `fraction` (0-1)
/// of the way round; none for nothing.
pub fn arc_points(c: Pos2, r: f32, fraction: f32) -> Vec<Pos2> {
    let f = fraction.clamp(0.0, 1.0);
    let steps = (f * 72.0).ceil() as usize;
    if steps == 0 {
        return Vec::new();
    }
    (0..=steps)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * f * i as f32 / steps as f32;
            Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect()
}

/// A ring: its track, and `fraction` of it in `color` from the top, clockwise.
pub fn ring(painter: &Painter, c: Pos2, r: f32, width: f32, fraction: f32, color: Color32) {
    painter.circle_stroke(c, r, Stroke::new(width, theme::BG_RAISED));
    let pts = arc_points(c, r, fraction);
    if pts.len() >= 2 {
        painter.add(egui::Shape::line(pts, Stroke::new(width, color)));
    }
}

/// A small filled triangle pointing up or down, centred at `c` (a price move's direction).
pub fn triangle(painter: &Painter, c: Pos2, up: bool, color: Color32) {
    let (tip, base) = if up { (-3.5, 3.0) } else { (3.5, -3.0) };
    let pts = vec![Pos2::new(c.x, c.y + tip), Pos2::new(c.x + 4.0, c.y + base), Pos2::new(c.x - 4.0, c.y + base)];
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

pub fn diamond(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let r = size * 0.5;
    let pts = vec![
        Pos2::new(center.x, center.y - r),
        Pos2::new(center.x + r, center.y),
        Pos2::new(center.x, center.y + r),
        Pos2::new(center.x - r, center.y),
    ];
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// → from `from` to `to` with a filled head.
#[expect(dead_code, reason = "toolkit for later phases; delete this line once used")]
pub fn arrow(painter: &Painter, from: Pos2, to: Pos2, stroke: Stroke) {
    let dir = (to - from).normalized();
    let head = (stroke.width * 3.0).max(5.0);
    let base = to - dir * head;
    painter.line_segment([from, base], stroke);
    let normal = Vec2::new(-dir.y, dir.x) * head * 0.6;
    painter.add(egui::Shape::convex_polygon(vec![to, base + normal, base - normal], stroke.color, Stroke::NONE));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_box_reads_and_steps_what_is_typed() {
        let lots = StepRule::lots(0.01, 0.01, 2.0);
        let usd = StepRule::dollars();
        assert_eq!(lots.plain(0.05), "0.05");
        assert_eq!(usd.plain(5.0), "5");
        assert_eq!(usd.plain(2.5), "2.50");
        // Typing keeps the digits and one point.
        assert_eq!(numeric_text("$1a2.3.4"), "12.34");
        assert_eq!(numeric_text(""), "");
        // − and + step from what is typed; text that cannot be read steps from the minimum.
        assert_eq!(step_text(&lots, "0.05", 1), "0.06");
        assert_eq!(step_text(&lots, "0.01", -1), "0.01");
        assert_eq!(step_text(&usd, "35", -1), "34");
        assert_eq!(step_text(&usd, "", 1), "2");
        // Inside the rule: lots stop at today's per-order cap.
        assert_eq!(step_text(&lots, "9", 1), "2.00");
    }
    use crate::ui::test_support::Harness;
    use egui::{Event, Modifiers};

    // --- Stepper contract (plan, Phase 6), expected values worked by hand. ---

    #[test]
    fn lots_step_in_broker_volume_steps_never_whole_lots() {
        let lots = StepRule::lots(0.01, 0.01, 2.0);
        assert_eq!(lots.apply(0.05, 5), 0.10);
        assert_eq!(lots.apply(0.05, 1), 0.06);
        assert_eq!(lots.apply(0.01, -5), 0.01, "clamped to the broker minimum");
        assert_eq!(lots.apply(1.98, 5), 2.0, "clamped to the per-order cap");
        assert_eq!(lots.describe(5), "Add 0.05 lots");
        assert_eq!(lots.describe(-1), "Take off 0.01 lots");
        assert_eq!(lots.format(0.1), "0.10");
    }

    #[test]
    fn dollars_step_by_one_with_a_one_dollar_floor() {
        let usd = StepRule::dollars();
        assert_eq!(usd.apply(25.0, 1), 26.0);
        assert_eq!(usd.apply(25.0, -5), 20.0);
        assert_eq!(usd.apply(3.0, -5), 1.0);
        assert_eq!(usd.describe(5), "Add $5");
        assert_eq!(usd.describe(-1), "Take off $1");
        assert_eq!(usd.format(26.0), "$26");
    }

    #[test]
    fn each_step_button_says_what_it_adds() {
        // Mulla: "make the increment button reflect the actual incremented value".
        let lots = StepRule::lots(0.01, 0.01, 2.0);
        let labels: Vec<String> = STEPPER_STEPS.iter().map(|s| lots.button_label(*s)).collect();
        assert_eq!(labels, ["\u{2212}0.05", "\u{2212}0.01", "+0.01", "+0.05"]);
        let usd = StepRule::dollars();
        let labels: Vec<String> = STEPPER_STEPS.iter().map(|s| usd.button_label(*s)).collect();
        assert_eq!(labels, ["\u{2212}$5", "\u{2212}$1", "+$1", "+$5"]);
        assert_eq!(StepRule::count().button_label(5), "+5");
        // A broker that steps in 0.1 lots says so.
        assert_eq!(StepRule::lots(0.1, 0.1, 5.0).button_label(-5), "\u{2212}0.5");
    }

    #[test]
    fn a_ring_arc_starts_at_the_top_and_runs_clockwise() {
        let c = Pos2::new(100.0, 100.0);
        let pts = arc_points(c, 10.0, 0.25);
        let (first, last) = (pts[0], *pts.last().unwrap());
        assert!((first - Pos2::new(100.0, 90.0)).length() < 1e-3, "starts at the top");
        assert!((last - Pos2::new(110.0, 100.0)).length() < 1e-3, "a quarter ends at the right");
        assert!(arc_points(c, 10.0, 0.0).is_empty());
        assert_eq!(arc_points(c, 10.0, 2.0).len(), arc_points(c, 10.0, 1.0).len(), "clamped to a full ring");
    }

    #[test]
    fn stepper_buttons_change_the_value() {
        let mut h = Harness::new(Vec2::new(400.0, 100.0));
        let lots = StepRule::lots(0.01, 0.01, 2.0);
        let mut value = 0.05;
        h.click_after(|ui| {
            let row = ui.scope(|ui| stepper(ui, "lots", &lots, &mut value, 60.0)).response.rect;
            // The +5 button ("+0.05") ends the row.
            Pos2::new(row.right() - 10.0, row.center().y)
        });
        assert_eq!(value, 0.10);
    }

    // --- Two-step button: port of the old guarded_confirm. ---

    #[test]
    fn two_step_needs_a_second_click_inside_the_window() {
        let (armed, ok) = two_step_click(None, 10.0);
        assert_eq!((armed, ok), (Some(10.0), false));
        assert!(two_step_is_armed(armed, 12.9));
        // A double-click 200 ms later is ignored and keeps the arm time.
        assert_eq!(two_step_click(armed, 10.2), (Some(10.0), false));
        // A second click 1 s later confirms and disarms.
        assert_eq!(two_step_click(armed, 11.0), (None, true));
        // After 3 s the arm has expired: the click re-arms instead.
        assert!(!two_step_is_armed(armed, 13.5));
        assert_eq!(two_step_click(armed, 13.5), (Some(13.5), false));
    }

    // --- Slot ---

    #[test]
    fn slot_allocates_exactly_its_size_whatever_the_content() {
        let mut h = Harness::new(Vec2::new(400.0, 300.0));
        for lines in [0, 40] {
            h.frame(|ui| {
                SlotRegistry::begin_frame(ui.ctx());
                slot(ui, "probe", Vec2::new(200.0, 50.0), |ui| {
                    for i in 0..lines {
                        ui.label(format!("line {i}"));
                    }
                    assert_eq!(ui.clip_rect().height(), 50.0);
                });
                slot(ui, "after", Vec2::new(200.0, 10.0), |_| {});
            });
            let reg = SlotRegistry::current(&h.ctx);
            assert_eq!(reg.get("probe").unwrap().size(), Vec2::new(200.0, 50.0));
            assert_eq!(reg.get("after").unwrap().top(), reg.get("probe").unwrap().bottom() + h.ctx.style().spacing.item_spacing.y);
        }
    }

    // --- Overlay ---

    #[test]
    fn overlay_blocks_clicks_to_what_is_under_it() {
        for covered in [false, true] {
            let mut h = Harness::new(Vec2::new(400.0, 300.0));
            let mut clicked = false;
            h.click_after(|ui| {
                let resp = ui.add_sized([120.0, 40.0], egui::Button::new("Buy"));
                clicked |= resp.clicked();
                if covered {
                    overlay(ui, "lock", resp.rect.expand(20.0), |ui| {
                        ui.label("Locked");
                    });
                }
                resp.rect.center()
            });
            assert_eq!(clicked, !covered, "covered = {covered}");
        }
    }

    #[test]
    fn wheel_scrolling_passes_through_an_overlay() {
        let mut h = Harness::new(Vec2::new(400.0, 300.0));
        let mut offset = 0.0;
        let draw = |ui: &mut Ui, offset: &mut f32| {
            let out = egui::ScrollArea::vertical().id_salt("tab").show(ui, |ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(300.0, 900.0), Sense::hover());
                overlay(ui, "lock", Rect::from_min_size(rect.min, Vec2::new(300.0, 250.0)), |ui| {
                    ui.label("Locked");
                });
            });
            *offset = out.state.offset.y;
        };
        h.frame(|ui| draw(ui, &mut offset));
        let wheel = vec![
            Event::PointerMoved(Pos2::new(100.0, 100.0)),
            Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -120.0), modifiers: Modifiers::NONE },
        ];
        for events in [wheel, vec![], vec![], vec![], vec![], vec![]] {
            h.frame_with(events, |ui| draw(ui, &mut offset));
        }
        assert!(offset > 0.0, "the tab scrolled under the overlay: {offset}");
    }

    // --- Pop-over and Esc order ---

    #[test]
    fn popover_closes_on_outside_press_and_on_escape() {
        let mut h = Harness::new(Vec2::new(600.0, 400.0));
        let anchor = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(80.0, 20.0));
        set_open_popover(&h.ctx, Some("equity"));
        h.frame(|ui| popover(ui.ctx(), "equity", anchor, 200.0, |ui| {
            ui.label("Equity");
        }));
        assert_eq!(open_popover(&h.ctx).as_deref(), Some("equity"));

        // A press far outside closes it.
        h.click_after(|ui| {
            popover(ui.ctx(), "equity", anchor, 200.0, |ui| {
                ui.label("Equity");
            });
            Pos2::new(500.0, 350.0)
        });
        assert_eq!(open_popover(&h.ctx), None);

        // Esc closes the pop-over first and is consumed; with nothing open it is unhandled.
        set_open_popover(&h.ctx, Some("equity"));
        let mut outcomes = Vec::new();
        for _ in 0..2 {
            h.press_key(egui::Key::Escape, |ui| outcomes.push(handle_escape(ui.ctx())));
        }
        assert_eq!(outcomes, vec![Escape::ClosedPopover, Escape::Unhandled]);
    }

    /// The "More" pop-over holds a chip that opens another pop-over: a press inside the child
    /// keeps both open (Phase 1 review), a press outside both closes both, and Esc closes the child
    /// first.
    #[test]
    fn a_popover_opened_inside_another_keeps_its_parent_open() {
        let mut h = Harness::new(Vec2::new(800.0, 600.0));
        let anchor = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(80.0, 20.0));
        fn draw(ui: &mut Ui, anchor: Rect) -> Rect {
            let mut chip = Rect::NOTHING;
            popover(ui.ctx(), "more", anchor, 200.0, |ui| {
                let r = ui.button("Spread");
                if r.clicked() {
                    toggle_popover(ui.ctx(), "spread");
                }
                chip = r.rect;
                popover(ui.ctx(), "spread", r.rect, 220.0, |ui| {
                    ui.label("The spread is normal right now.");
                    ui.add_space(60.0);
                });
            });
            chip
        }
        set_open_popover(&h.ctx, Some("more"));
        h.frame(|ui| {
            draw(ui, anchor);
        });
        h.click_after(|ui| draw(ui, anchor).center());
        assert_eq!(open_popovers(&h.ctx), ["more", "spread"]);

        // Inside the child, below its text: both stay.
        let child = popover_rect(&h.ctx, "spread").expect("the child was drawn");
        h.click_after(|ui| {
            draw(ui, anchor);
            child.center_bottom() - Vec2::new(0.0, 20.0)
        });
        assert_eq!(open_popovers(&h.ctx), ["more", "spread"]);

        // Esc closes the child only.
        h.press_key(egui::Key::Escape, |ui| {
            handle_escape(ui.ctx());
            draw(ui, anchor);
        });
        assert_eq!(open_popovers(&h.ctx), ["more"]);

        // Opened again, a press outside both closes both.
        h.click_after(|ui| draw(ui, anchor).center());
        h.click_after(|ui| {
            draw(ui, anchor);
            Pos2::new(780.0, 580.0)
        });
        assert!(open_popovers(&h.ctx).is_empty());
    }

    /// Review of 40bbc36: a pop-over whose cell is not drawn (More at a wide window, a card whose
    /// data went away) closes instead of staying open unseen.
    #[test]
    fn a_popover_that_is_not_drawn_closes() {
        let mut h = Harness::new(Vec2::new(600.0, 400.0));
        let anchor = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(80.0, 20.0));
        set_open_popover(&h.ctx, Some("more"));
        h.run(Vec::new(), |ctx| {
            popover(ctx, "more", anchor, 200.0, |ui| {
                ui.label("More");
            });
            close_undrawn_popovers(ctx);
        });
        assert_eq!(open_popovers(&h.ctx), ["more"], "drawn: stays open");
        h.run(Vec::new(), close_undrawn_popovers);
        assert!(open_popovers(&h.ctx).is_empty(), "not drawn: closed");
        // A child whose parent is gone goes with it.
        set_open_popovers(&h.ctx, vec!["more".into(), "spread".into()]);
        h.run(Vec::new(), close_undrawn_popovers);
        assert!(open_popovers(&h.ctx).is_empty());
    }

    #[test]
    fn escape_closes_an_open_menu_before_falling_through() {
        let mut h = Harness::new(Vec2::new(600.0, 400.0));
        h.ctx.memory_mut(|m| m.open_popup(Id::new("ema-menu")));
        let mut outcome = Escape::NotPressed;
        h.press_key(egui::Key::Escape, |ui| outcome = handle_escape(ui.ctx()));
        assert_eq!(outcome, Escape::ClosedMenu);
        assert!(!h.ctx.memory(|m| m.any_popup_open()));
    }

    #[test]
    fn segmented_selects_the_clicked_option() {
        let mut h = Harness::new(Vec2::new(400.0, 100.0));
        let mut side = 0;
        h.click_after(|ui| {
            let rect = ui.scope(|ui| segmented(ui, Vec2::new(200.0, 36.0), &mut side, &[(0, "Sell"), (1, "Buy")])).response.rect;
            Pos2::new(rect.left() + 150.0, rect.center().y)
        });
        assert_eq!(side, 1);
    }
}
