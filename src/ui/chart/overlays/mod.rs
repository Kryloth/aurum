//! Chart overlays: everything drawn on the plot besides the candles, volume, grid, price tags
//! and crosshair. Each overlay reads one `ChartFrame` (geometry, transforms, data, painters,
//! pointer; see `chart::frame`). `render_chart` calls the three passes below in order; a new
//! overlay adds its call to the pass it belongs to.
//!
//! `legacy` holds today's overlays carried over unchanged; Phase 3 and 4 replace them.

mod legacy;

pub use legacy::OrderPreview;

use crate::ui::chart::frame::ChartFrame;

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
/// zoom. Nothing takes input yet; Phase 3's draggable stop and target grips start here.
pub fn interact(_ui: &mut egui::Ui, _f: &ChartFrame) {}
