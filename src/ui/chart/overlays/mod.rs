//! Chart overlays: everything drawn on the plot besides the candles, volume, grid, price tags
//! and crosshair. Each overlay reads one `ChartFrame` (geometry, transforms, data, painters,
//! pointer; see `chart::frame`). `render_chart` calls the three passes below in order; a new
//! overlay adds its call to the pass it belongs to.
//!
//! `legacy` holds today's overlays carried over unchanged; Phase 3 and 4 replace them.

mod legacy;

pub use legacy::OrderPreview;

use crate::ui::chart::frame::ChartFrame;

/// What overlays keep from one frame to the next (a TP/SL grip being dragged, say). Lives in
/// `ChartState::overlay_state`; `interact` gets it mutably every frame. An overlay that needs
/// state adds its field here.
#[derive(Debug, Default)]
pub struct OverlayState {
    /// The test overlay's drag (see `probe`).
    #[cfg(test)]
    pub probe: Option<probe::Probe>,
}

/// What an overlay asks the app to do. `render_chart` returns it in `ChartOutput::action`; the
/// shell turns it into the engine call.
#[derive(Debug, Clone, PartialEq)]
pub enum ChartAction {
    /// Move a position's stop and target (`Engine::set_position_sltp`).
    #[cfg_attr(not(test), expect(dead_code, reason = "Phase 3's draggable TP/SL lines produce it"))]
    SetPositionSltp { ticket: i64, sl: Option<f64>, tp: Option<f64> },
}

/// Behind the volume and candles, over the grid: shading and reference levels.
pub fn paint_under(f: &ChartFrame) {
    legacy::sessions(f);
    legacy::levels(f);
}

/// Over the candles, under the price tags, crosshair and HUD: series and order lines.
pub fn paint_over(f: &ChartFrame, preview: Option<&OrderPreview>) {
    legacy::emas(f);
    legacy::vwap(f);
    legacy::positions(f);
    legacy::preview(f, preview);
    legacy::news(f);
}

/// Pointer input for overlays, called after the chart registered its own responses, so a rect
/// an overlay registers here (`ui.interact`) takes the pointer before the chart's pan and
/// zoom. Drag state goes in `state`; what the overlay wants done (at most one action a frame)
/// is returned. Nothing takes input yet; Phase 3's draggable stop and target grips start here.
pub fn interact(ui: &mut egui::Ui, f: &ChartFrame, state: &mut OverlayState) -> Option<ChartAction> {
    #[cfg(test)]
    if let Some(action) = probe::interact(ui, f, state) {
        return Some(action);
    }
    let _ = (ui, f, state);
    None
}

/// A test-only overlay that uses the interface as Phase 3's TP/SL grips will: a grip whose drag
/// is kept in `OverlayState` across frames and which, on release, asks to move ticket 7's stop
/// to the price under the pointer.
#[cfg(test)]
pub mod probe {
    use super::{ChartAction, ChartFrame, OverlayState};
    use egui::{Rect, Sense};

    #[derive(Debug)]
    pub struct Probe {
        pub grip: Rect,
        /// The price under the pointer while the grip is dragged.
        pub dragging_to: Option<f64>,
    }

    pub fn interact(ui: &mut egui::Ui, f: &ChartFrame, state: &mut OverlayState) -> Option<ChartAction> {
        let probe = state.probe.as_mut()?;
        let resp = ui.interact(probe.grip, egui::Id::new("probe_grip"), Sense::drag());
        if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
            probe.dragging_to = Some(f.price_at(p.y));
        }
        if resp.drag_stopped() {
            let sl = probe.dragging_to.take();
            return Some(ChartAction::SetPositionSltp { ticket: 7, sl, tp: None });
        }
        None
    }
}
