//! The window layout (design "Layout and the fixed-slot rule"):
//!
//! ```text
//! top strip (56)                                                     |
//! chart column: toolbar (40) / chart / Orders dock (260, drag 160+)  | right panel (380, 360-480):
//!                                                                    |   account strip (52)
//!                                                                    |   tabs (40)
//!                                                                    |   tab body (scrolls)
//! ```
//!
//! Every region is a slot recorded in `SlotRegistry`; data never changes a region's size. Toasts
//! and pop-overs float. Esc closes a pop-over, then a menu, then disarms the ticket and re-locks
//! closing. Layout choices are kept in `UiState` and saved after they settle.

use crate::config::UiState;
use crate::engine::{Engine, LiveSnapshot};
use crate::model::Dollars;
use crate::ui::chart::{self, ChartState, OrderPreview};
use crate::ui::cockpit::{self, CockpitState, DeskTab};
use crate::ui::release_desk::{self, DeskAction, DeskState};
use crate::ui::theme;
use crate::ui::widgets::{self, slot, Escape, SlotRegistry};
use crate::ui::topbar;
use egui::{Align2, CornerRadius, Frame, Id, Margin, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use std::sync::Arc;

/// Height of the dock's tab row.
const DOCK_TABS_H: f32 = 36.0;
/// Width reserved for a dock tab label, sized for `Orders 99`.
const DOCK_TAB_W: f32 = 116.0;
/// A layout change is saved once it has held still this long.
const UI_STATE_DEBOUNCE_S: f64 = 1.0;
/// The chart keeps at least this much height when the dock is dragged up.
const CHART_MIN_H: f32 = 200.0;
/// How long a notice toast stays up.
const TOAST_SECS: i64 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockTab {
    Orders,
    ReleaseDesk,
}

/// What `--demo-open` asks to show on the first frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenAtStart {
    /// The dock's Release desk tab.
    Desk,
    /// The order ticket, armed.
    Ticket,
    /// A pop-over by id (`balance`, `equity`, `margin`, `today`, `open`, `ema`, `spread`,
    /// `pressure`, `traders`, `mcp`, `more`).
    Popover(String),
}

impl OpenAtStart {
    /// `None` for an id no pop-over answers to, so a mistyped screenshot flag fails loudly.
    /// A phase that adds pop-overs adds their ids to the list checked here.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "desk" => Some(Self::Desk),
            "ticket" => Some(Self::Ticket),
            other if ACCOUNT_POPOVERS.contains(&other) || chart::CHART_POPOVERS.contains(&other) || topbar::TOP_POPOVERS.contains(&other) => {
                Some(Self::Popover(other.to_string()))
            }
            _ => None,
        }
    }
}

pub struct Shell {
    pub chart: ChartState,
    pub cockpit: CockpitState,
    pub dock_tab: DockTab,
    /// The release desk's open rows and tables.
    pub desk: DeskState,
    panel_width: f32,
    dock_height: f32,
    open_at_start: Option<OpenAtStart>,
    saver: UiStateSaver,
}

impl Shell {
    pub fn new(ui_state: UiState, open_at_start: Option<OpenAtStart>) -> Self {
        let mut chart = ChartState::default();
        chart.tf = ui_state.timeframe.clone();
        chart.overlays = ui_state.overlays.clone();
        let mut cockpit = CockpitState::default();
        cockpit.tab = DeskTab::from_id(&ui_state.tab).unwrap_or(DeskTab::Trade);
        let mut dock_tab = DockTab::Orders;
        match &open_at_start {
            Some(OpenAtStart::Desk) => dock_tab = DockTab::ReleaseDesk,
            Some(OpenAtStart::Ticket) => cockpit.ticket_armed = true,
            _ => {}
        }
        Shell {
            chart,
            cockpit,
            dock_tab,
            desk: DeskState::default(),
            panel_width: ui_state.panel_width.clamp(theme::PANEL_MIN_W, theme::PANEL_MAX_W),
            dock_height: ui_state.dock_height.max(theme::DOCK_MIN_H),
            open_at_start,
            saver: UiStateSaver::new(ui_state),
        }
    }

    /// The layout and view choices as they are now.
    pub fn ui_state(&self) -> UiState {
        UiState {
            timeframe: self.chart.tf.clone(),
            overlays: self.chart.overlays.clone(),
            tab: self.cockpit.tab.id().into(),
            dock_height: self.dock_height.round(),
            panel_width: self.panel_width.round(),
        }
    }

    /// Saves the layout now if it changed (on exit, so a change in the last second is kept).
    pub fn flush_ui_state(&mut self, engine: &Engine) {
        if let Some(state) = self.saver.flush(self.ui_state()) {
            save_ui_state(engine, &state);
        }
    }

    /// Draws one frame of the whole window.
    pub fn show(&mut self, ctx: &egui::Context, engine: &Arc<Engine>) {
        SlotRegistry::begin_frame(ctx);
        if let Some(OpenAtStart::Popover(id)) = self.open_at_start.take() {
            widgets::set_open_popover(ctx, Some(&id));
        }
        self.keyboard(ctx);
        if engine.state.read().chart.tf != self.chart.tf {
            engine.select_timeframe(&self.chart.tf);
        }
        let snap = engine.state.read().clone();
        self.cockpit.sync_draft(&snap);

        let top = egui::TopBottomPanel::top("top_strip")
            .exact_height(theme::TOP_STRIP_H)
            .frame(Frame::new().fill(theme::BG_PANEL).inner_margin(Margin::symmetric(12, 0)))
            .show(ctx, |ui| topbar::render_top_strip(ui, engine, &snap, &mut self.cockpit.tab, &mut self.chart.span, chrono::Utc::now().timestamp()));
        SlotRegistry::record(ctx, "top", top.response.rect);

        let panel = egui::SidePanel::right("right_panel")
            .resizable(true)
            .default_width(self.panel_width)
            .width_range(theme::PANEL_MIN_W..=theme::PANEL_MAX_W)
            .frame(Frame::new().fill(theme::BG_PANEL).stroke(Stroke::new(1.0_f32, theme::BORDER)))
            .show(ctx, |ui| self.right_panel(ui, engine, &snap));
        self.panel_width = panel.response.rect.width();
        SlotRegistry::record(ctx, "panel", panel.response.rect);

        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::BG_BASE))
            .show(ctx, |ui| self.chart_column(ui, engine, &snap));
        widgets::close_undrawn_popovers(ctx);

        if let Some(state) = self.saver.poll(self.ui_state(), ctx.input(|i| i.time)) {
            save_ui_state(engine, &state);
        }
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        // Esc during a line drag belongs to the chart, which cancels the drag.
        if !self.chart.overlay_state.is_dragging() && widgets::handle_escape(ctx) == Escape::Unhandled {
            self.cockpit.disarm();
        }
        ctx.input(|i| {
            if i.key_pressed(egui::Key::R) {
                self.chart.reset_view();
            }
            if i.key_pressed(egui::Key::A) {
                self.chart.price.set_auto();
            }
            let keys = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4, egui::Key::Num5, egui::Key::Num6, egui::Key::Num7];
            for (key, (tf, _)) in keys.into_iter().zip(chart::TIMEFRAME_LABELS) {
                if i.key_pressed(key) {
                    self.chart.tf = tf.to_string();
                }
            }
        });
    }

    // -----------------------------------------------------------------------------------------
    // Right panel
    // -----------------------------------------------------------------------------------------

    fn right_panel(&mut self, ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        slot(ui, "panel.account", Vec2::new(w, theme::ACCOUNT_STRIP_H), |ui| account_strip(ui, snap));
        slot(ui, "panel.tabs", Vec2::new(w, theme::TAB_BAR_H), |ui| tab_bar(ui, &mut self.cockpit.tab));
        let body_h = ui.available_height();
        slot(ui, "panel.body", Vec2::new(w, body_h), |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("tab_body", self.cockpit.tab.id()))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    Frame::new().inner_margin(Margin::same(theme::SPACE_M as i8)).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        cockpit::render_tab(ui, engine, snap, &mut self.cockpit, &mut self.chart.focus);
                    });
                });
        });
    }

    // -----------------------------------------------------------------------------------------
    // Chart column
    // -----------------------------------------------------------------------------------------

    fn chart_column(&mut self, ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot) {
        let toolbar = egui::TopBottomPanel::top("chart_toolbar")
            .exact_height(theme::TOOLBAR_H)
            .frame(Frame::new().fill(theme::BG_PANEL).inner_margin(Margin::symmetric(8, 0)))
            .show_inside(ui, |ui| chart::render_toolbar(ui, &mut self.chart, snap));
        SlotRegistry::record(ui.ctx(), "chart.toolbar", toolbar.response.rect);
        if self.chart.overlays.show_legend {
            let legend = egui::TopBottomPanel::top("chart_legend")
                .exact_height(theme::CHART_LEGEND_H)
                .frame(Frame::new().fill(theme::BG_BASE).stroke(Stroke::new(1.0_f32, theme::BORDER)))
                .show_inside(ui, |ui| chart::render_legend(ui, &self.chart));
            SlotRegistry::record(ui.ctx(), "chart.legend", legend.response.rect);
        }
        // A timeframe picked this frame: switch the snapshot's candles now, not next frame.
        let candles = if snap.chart.tf == self.chart.tf { snap.chart.clone() } else { engine.select_timeframe(&self.chart.tf) };

        let max_dock = (ui.available_height() - CHART_MIN_H).max(theme::DOCK_MIN_H);
        let dock = egui::TopBottomPanel::bottom("orders_dock")
            .resizable(true)
            .default_height(self.dock_height.min(max_dock))
            .height_range(theme::DOCK_MIN_H..=max_dock)
            .frame(Frame::new().fill(theme::BG_PANEL).stroke(Stroke::new(1.0_f32, theme::BORDER)))
            .show_inside(ui, |ui| self.dock(ui, engine, snap));
        self.dock_height = dock.response.rect.height();
        SlotRegistry::record(ui.ctx(), "dock", dock.response.rect);

        let preview = self.order_preview(snap);
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::BG_BASE))
            .show_inside(ui, |ui| {
                let plot = ui.max_rect();
                SlotRegistry::record(ui.ctx(), "chart.plot", plot);
                let out = chart::render_chart(ui, &mut self.chart, snap, &candles, preview.as_ref(), chrono::Utc::now().timestamp());
                // Both refused in demo mode, which has all its bars already.
                if out.wants_older {
                    let _ = engine.load_older(&self.chart.tf);
                }
                if let Some((from, to)) = out.wants_range {
                    let _ = engine.ensure_range(&self.chart.tf, from, to);
                }
                match out.action {
                    // A dragged target or stop: the engine reports every position's result in
                    // one notice (refused in demo mode). Moving stops is allowed while trading
                    // is locked.
                    Some(chart::ChartAction::SetPositionSltp { tickets, sl, tp }) => {
                        let _ = engine.set_positions_sltp(tickets, sl, tp);
                    }
                    Some(chart::ChartAction::SetTicketAmount { level, dollars }) => self.cockpit.set_amount(level, dollars),
                    Some(chart::ChartAction::Refused(why)) => engine.set_notice(why, true),
                    // A news click: the dock shows those releases.
                    Some(chart::ChartAction::OpenReleases(ids)) => self.open_releases(ids),
                    // Handled inside the chart.
                    Some(chart::ChartAction::ClearSpan) | None => {}
                }
                toast(ui.ctx(), engine, snap, plot);
            });
    }

    /// Shows `ids` (value ids, the first highlighted on the chart) in the release desk and
    /// switches the dock to it (design: selecting a release switches the dock).
    pub fn open_releases(&mut self, ids: Vec<i64>) {
        self.chart.releases = ids;
        self.dock_tab = DockTab::ReleaseDesk;
        self.desk = DeskState::default();
    }

    /// The armed ticket as the chart previews it: the lots the order would go out with (none
    /// when the ticket would refuse them), so the preview's levels are the order's real ones.
    fn order_preview(&self, snap: &LiveSnapshot) -> Option<OrderPreview> {
        let c = &self.cockpit;
        let step = snap.desk.as_ref().and_then(|d| d.spec.as_ref()).map_or(0.01, |s| s.volume_step);
        let lots = c.order_lots(step)?;
        c.ticket_armed.then(|| OrderPreview {
            buy: c.side_buy,
            lots,
            target_usd: if c.use_tp { c.tp_str.trim().parse::<f64>().ok().map(Dollars::new) } else { None },
            stop_usd: if c.use_sl { c.sl_str.trim().parse::<f64>().ok().map(Dollars::new) } else { None },
        })
    }

    fn dock(&mut self, ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        let open = snap.desk.as_ref().map(|d| d.positions.len()).unwrap_or(0);
        slot(ui, "dock.tabs", Vec2::new(w, DOCK_TABS_H), |ui| {
            let rect = ui.max_rect();
            let tabs = [(DockTab::Orders, format!("Orders {open}")), (DockTab::ReleaseDesk, "Release desk".to_string())];
            for (i, (tab, label)) in tabs.into_iter().enumerate() {
                let r = Rect::from_min_size(rect.min + Vec2::new(theme::SPACE_S + i as f32 * DOCK_TAB_W, 0.0), Vec2::new(DOCK_TAB_W, rect.height()));
                if tab_button(ui, r, &label, self.dock_tab == tab, ("dock_tab", i)) {
                    self.dock_tab = tab;
                }
            }
            ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0_f32, theme::BORDER));
        });
        let body_h = ui.available_height();
        let margin = Frame::new().inner_margin(Margin::same(theme::SPACE_S as i8));
        slot(ui, "dock.body", Vec2::new(w, body_h), |ui| match self.dock_tab {
            DockTab::Orders => {
                egui::ScrollArea::vertical().id_salt(("dock_body", true)).auto_shrink([false, false]).show(ui, |ui| {
                    margin.show(ui, |ui| cockpit::render_orders(ui, engine, snap, &mut self.cockpit, &mut self.chart.focus));
                });
            }
            // The desk scrolls its own rows under its header.
            DockTab::ReleaseDesk => {
                margin.show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    let (now, tz) = (chrono::Utc::now().timestamp(), snap.config.timezone_offset_mins as i64 * 60);
                    let action = release_desk::render(ui, &snap.news, &self.chart.releases, &mut self.desk, now, tz);
                    if action == Some(DeskAction::Close) {
                        self.chart.releases.clear();
                    }
                });
            }
        });
    }
}

fn save_ui_state(engine: &Engine, state: &UiState) {
    if let Err(e) = engine.save_ui_state(state) {
        if !engine.is_demo() {
            engine.set_notice(format!("Could not save the layout: {e}"), true);
        }
    }
}

/// A tab label in a fixed rect: the active one in semibold with a gold underline.
fn tab_button(ui: &mut egui::Ui, rect: Rect, label: &str, active: bool, id: impl std::hash::Hash) -> bool {
    let resp = ui.interact(rect, ui.id().with(id), Sense::click());
    let painter = ui.painter();
    let (font, color) = if active {
        (theme::font_semibold(theme::FONT_BODY), theme::TEXT)
    } else if resp.hovered() {
        (theme::font(theme::FONT_BODY), theme::TEXT)
    } else {
        (theme::font(theme::FONT_BODY), theme::TEXT_SECONDARY)
    };
    painter.text(rect.center(), Align2::CENTER_CENTER, label, font, color);
    if active {
        let underline = Rect::from_min_max(Pos2::new(rect.left() + 10.0, rect.bottom() - 2.0), Pos2::new(rect.right() - 10.0, rect.bottom()));
        painter.rect_filled(underline, CornerRadius::same(1), theme::GOLD);
    }
    resp.clicked()
}

fn tab_bar(ui: &mut egui::Ui, active: &mut DeskTab) {
    let rect = ui.max_rect();
    let w = rect.width() / DeskTab::ALL.len() as f32;
    for (i, tab) in DeskTab::ALL.into_iter().enumerate() {
        let r = Rect::from_min_size(rect.min + Vec2::new(w * i as f32, 0.0), Vec2::new(w, rect.height()));
        if tab_button(ui, r, tab.label(), *active == tab, ("desk_tab", i)) {
            *active = tab;
        }
    }
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0_f32, theme::BORDER));
}

// ---------------------------------------------------------------------------------------------
// Account strip (Phase 5 gives each cell its full pop-over, B1.8a-e)
// ---------------------------------------------------------------------------------------------

/// Pop-over ids of the account strip cells, in order.
pub const ACCOUNT_POPOVERS: [&str; 5] = ["balance", "equity", "margin", "today", "open"];

fn account_strip(ui: &mut egui::Ui, snap: &LiveSnapshot) {
    let rect = ui.max_rect();
    let acct = snap.desk.as_ref().and_then(|d| d.account.as_ref());
    let desk = snap.desk.as_ref();
    let money = |f: fn(&crate::model::AccountInfo) -> f64| acct.map(|a| theme::fmt_money(f(a))).unwrap_or_else(|| theme::PLACEHOLDER.into());
    let positions = desk.map(|d| d.positions.len()).unwrap_or(0);
    let floating = acct.map(|a| a.floating);
    let sign_color = |v: Option<f64>| match v {
        Some(v) if v > 0.0 => theme::UP,
        Some(v) if v < 0.0 => theme::DOWN,
        _ => theme::TEXT,
    };
    let cells: [(&str, String, egui::Color32); 5] = [
        ("Balance", money(|a| a.balance), theme::TEXT),
        ("Equity", money(|a| a.equity), theme::TEXT),
        ("Free margin", money(|a| a.margin_free), theme::TEXT),
        (
            "Today P/L",
            acct.map(|a| theme::fmt_signed_money(a.realized_today)).unwrap_or_else(|| theme::PLACEHOLDER.into()),
            sign_color(acct.map(|a| a.realized_today)),
        ),
        (
            "Open",
            match (desk, floating) {
                (Some(_), Some(f)) => format!("{positions} · {}", theme::fmt_signed_money(f)),
                _ => theme::PLACEHOLDER.into(),
            },
            sign_color(floating),
        ),
    ];
    let cell_w = rect.width() / cells.len() as f32;
    ui.spacing_mut().item_spacing.x = 0.0;
    ui.horizontal(|ui| {
        for ((label, value, color), id) in cells.into_iter().zip(ACCOUNT_POPOVERS) {
            let resp = slot(ui, &format!("panel.account.{id}"), Vec2::new(cell_w, rect.height()), |ui| {
                widgets::stat_cell(ui, Vec2::new(cell_w, rect.height()), label, &value, color)
            });
            if resp.clicked() {
                widgets::toggle_popover(ui.ctx(), id);
            }
            widgets::popover(ui.ctx(), id, resp.rect, 240.0, |ui| account_popover(ui, id, snap));
        }
    });
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0_f32, theme::BORDER));
}

/// The facts `AccountInfo` already holds, behind each account cell.
fn account_popover(ui: &mut egui::Ui, id: &str, snap: &LiveSnapshot) {
    let Some(a) = snap.desk.as_ref().and_then(|d| d.account.as_ref()) else {
        ui.label(RichText::new("No account data yet.").color(theme::TEXT_MUTED));
        return;
    };
    let pct = |v: Option<f64>| v.map(|v| format!("{v:.1}%")).unwrap_or_else(|| theme::PLACEHOLDER.into());
    let rows: Vec<(&str, String)> = match id {
        "balance" => vec![
            ("Balance", theme::fmt_money(a.balance)),
            ("Start of day", theme::fmt_money(a.start_balance)),
            ("Deposits and withdrawals today", theme::fmt_signed_money(a.moved_cash_today)),
        ],
        "equity" => vec![
            ("Equity", theme::fmt_money(a.equity)),
            ("Floating", theme::fmt_signed_money(a.floating)),
            ("Balance", theme::fmt_money(a.balance)),
        ],
        "margin" => vec![
            ("Free margin", theme::fmt_money(a.margin_free)),
            ("Used margin", theme::fmt_money(a.margin_used)),
            ("Margin level", pct(a.margin_level)),
            ("Stop out at", format!("{:.0}%", a.stop_out)),
        ],
        "today" => vec![
            ("Closed today", theme::fmt_signed_money(a.realized_today)),
            ("Today", pct(a.today_pct)),
            ("Trades", format!("{} ({} won, {} lost)", a.closed_count_today, a.wins_today, a.losses_today)),
        ],
        _ => {
            let desk = snap.desk.as_ref();
            vec![
                ("Positions", desk.map(|d| d.positions.len()).unwrap_or(0).to_string()),
                ("Pending orders", desk.map(|d| d.orders.len()).unwrap_or(0).to_string()),
                ("Floating", theme::fmt_signed_money(a.floating)),
            ]
        }
    };
    egui::Grid::new(("account_popover", id)).num_columns(2).spacing([theme::SPACE_M, 6.0]).show(ui, |ui| {
        for (k, v) in rows {
            ui.label(RichText::new(k).color(theme::TEXT_SECONDARY));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(v).font(theme::font_numbers(theme::FONT_BODY)));
            });
            ui.end_row();
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Toast
// ---------------------------------------------------------------------------------------------

/// The latest notice, floating at the top of the chart for 8 s; it never pushes content.
fn toast(ctx: &egui::Context, engine: &Arc<Engine>, snap: &LiveSnapshot, plot: Rect) {
    let Some(ref notice) = snap.notice else { return };
    if chrono::Utc::now().timestamp() - notice.at_utc > TOAST_SECS {
        return;
    }
    let (bg, fg) = if notice.is_error { (theme::DOWN_BG, theme::DOWN) } else { (theme::UP_BG, theme::UP) };
    egui::Area::new(Id::new("aurum.toast"))
        .order(egui::Order::Foreground)
        .pivot(Align2::CENTER_TOP)
        .fixed_pos(plot.center_top() + Vec2::new(0.0, theme::SPACE_M))
        .show(ctx, |ui| {
            widgets::tinted_frame(bg, fg.gamma_multiply(0.6)).show(ui, |ui| {
                ui.set_max_width(520.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&notice.text).color(fg));
                    if ui.small_button("×").clicked() {
                        engine.clear_notice();
                    }
                });
            });
        });
}

// ---------------------------------------------------------------------------------------------
// UI state persistence
// ---------------------------------------------------------------------------------------------

/// Decides when to save the layout: after a change has held still for `UI_STATE_DEBOUNCE_S`
/// (a panel drag saves once, at the end).
struct UiStateSaver {
    saved: UiState,
    last_seen: UiState,
    changed_at: f64,
}

impl UiStateSaver {
    fn new(initial: UiState) -> Self {
        Self { saved: initial.clone(), last_seen: initial, changed_at: 0.0 }
    }

    /// The state to save now, if any.
    fn poll(&mut self, current: UiState, now: f64) -> Option<UiState> {
        if current != self.last_seen {
            self.last_seen = current;
            self.changed_at = now;
            return None;
        }
        if current != self.saved && now - self.changed_at >= UI_STATE_DEBOUNCE_S {
            self.saved = current.clone();
            return Some(current);
        }
        None
    }

    /// The state to save at exit, if it differs from the last save.
    fn flush(&mut self, current: UiState) -> Option<UiState> {
        (current != self.saved).then(|| {
            self.saved = current.clone();
            self.last_seen = current.clone();
            current
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{self, DemoState};
    use crate::ui::test_support::Harness;

    const NOW: i64 = 1_796_800_000; // 2026-12-09 07:06 UTC

    #[test]
    fn the_preview_uses_the_lots_the_order_would_send() {
        let snap = demo::snapshot(DemoState::Normal, NOW);
        let mut shell = Shell::new(UiState::default(), Some(OpenAtStart::Ticket));
        shell.cockpit.tp_str = "25".into();
        // 0.057 lots: the order goes out as 0.06 (step 0.01, half up), so its target sits at
        // the ask 3,773.60 + 25 / (0.06 x 100) = 3,777.7667, snapped to 3,777.77.
        shell.cockpit.lots_str = "0.057".into();
        let p = shell.order_preview(&snap).expect("armed with valid lots");
        assert_eq!(p.lots, crate::model::Lots::new(0.06));
        let level = crate::order_math::level_for_amount(
            true,
            p.lots,
            crate::model::Price::new(3773.60),
            Dollars::new(25.0),
            crate::order_math::Level::Target,
            100.0,
            0.01,
        );
        assert!((level.get() - 3777.77).abs() < 1e-9, "{level}");
        // Lots the ticket would refuse draw no preview at all.
        for bad in ["", "abc", "0", "-0.05"] {
            shell.cockpit.lots_str = bad.into();
            assert_eq!(shell.order_preview(&snap), None, "lots {bad:?}");
        }
    }

    /// How much data the sample carries.
    #[derive(Debug, Clone, Copy)]
    enum Data {
        /// Nothing loaded yet: no tick, no account, no guard, empty lists, bootstrap message.
        Nothing,
        /// The normal demo sample.
        Sample,
        /// Eight positions, sixty headlines, long history.
        Lots,
    }

    fn snapshot(state: DemoState, data: Data) -> LiveSnapshot {
        let mut snap = demo::snapshot(state, NOW);
        match data {
            Data::Sample => {}
            Data::Nothing => {
                snap.tick = None;
                snap.tick_live = false;
                snap.desk = None;
                snap.guard = None;
                snap.radar = None;
                snap.flow = None;
                snap.retail = None;
                snap.upcoming.clear();
                snap.news = Default::default();
                snap.headlines.clear();
                snap.history_trades.clear();
                snap.history_stats = None;
                snap.outlook_1h = None;
                snap.outlook_4h = None;
                snap.outlook_12h = None;
                snap.bootstrap_status = Some("Checking MT5 bridge runtime…".into());
                snap.chart = crate::candles::ChartCandles::default();
            }
            Data::Lots => {
                snap.desk.as_mut().unwrap().positions = demo::positions(NOW, 8);
                snap.headlines = demo::headlines(NOW, 60);
                let more = snap.history_trades.clone();
                snap.history_trades.extend(more.iter().cloned().chain(more.iter().cloned()));
            }
        }
        snap
    }

    /// Renders the whole window headless for a few frames and returns the slots of the last.
    fn slots(state: DemoState, data: Data, tab: DeskTab, dock_tab: DockTab) -> SlotRegistry {
        let candles = match data {
            Data::Nothing => crate::candles::CandleStore::default(),
            _ => demo::candle_store(NOW),
        };
        let engine = Engine::demo(snapshot(state, data), candles);
        let mut shell = Shell::new(UiState { tab: tab.id().into(), ..UiState::default() }, None);
        shell.dock_tab = dock_tab;
        let mut h = Harness::new(Vec2::new(1520.0, 920.0));
        for _ in 0..4 {
            h.run(Vec::new(), |ctx| shell.show(ctx, &engine));
        }
        SlotRegistry::current(&h.ctx)
    }

    #[test]
    fn no_slot_moves_or_resizes_when_the_data_changes() {
        let expected_slots = [
            "top", "top.brand", "top.price", "top.24h", "top.today", "top.week", "top.spread", "top.pressure",
            "top.traders", "top.outlook", "top.countdown", "top.mcp", "top.guard",
            "panel", "panel.account", "panel.tabs", "panel.body",
            "panel.account.balance", "panel.account.equity", "panel.account.margin", "panel.account.today", "panel.account.open",
            "chart.toolbar", "chart.legend", "chart.plot", "dock", "dock.tabs", "dock.body",
        ];
        for tab in DeskTab::ALL {
            for dock_tab in [DockTab::Orders, DockTab::ReleaseDesk] {
                let reference = slots(DemoState::Normal, Data::Sample, tab, dock_tab);
                let names: Vec<&str> = reference.names().collect();
                for name in expected_slots {
                    assert!(names.contains(&name), "{tab:?}: slot {name} missing; have {names:?}");
                }
                for state in [DemoState::Normal, DemoState::Cooldown, DemoState::Locked] {
                    for data in [Data::Nothing, Data::Sample, Data::Lots] {
                        let other = slots(state, data, tab, dock_tab);
                        for name in &names {
                            assert_eq!(
                                other.get(name),
                                reference.get(name),
                                "slot {name} differs: tab {tab:?}, dock {dock_tab:?}, {state:?}, {data:?}"
                            );
                        }
                        assert_eq!(other.names().count(), names.len(), "{tab:?} {state:?} {data:?}: slot set differs");
                    }
                }
            }
        }
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    fn press(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }
    }

    fn window() -> (Arc<Engine>, Shell, Harness) {
        let engine = demo::engine(DemoState::Normal, NOW);
        let mut shell = Shell::new(UiState::default(), None);
        let mut h = Harness::new(Vec2::new(1520.0, 920.0));
        for _ in 0..2 {
            h.run(Vec::new(), |ctx| shell.show(ctx, &engine));
        }
        (engine, shell, h)
    }

    #[test]
    fn the_a_key_returns_the_price_scale_to_auto() {
        let (engine, mut shell, mut h) = window();
        shell.chart.price = crate::ui::chart::scale::PriceScale::Manual { lo: 3700.0, hi: 3800.0 };
        h.run(vec![key(egui::Key::A)], |ctx| shell.show(ctx, &engine));
        assert!(shell.chart.price.is_auto());
    }

    #[test]
    fn go_to_latest_returns_to_the_newest_bars_keeping_the_zoom() {
        let (engine, mut shell, mut h) = window();
        shell.chart.time = crate::ui::chart::scale::TimeScale { bar_spacing: 11.0, right_offset: -500.0 };
        let at = SlotRegistry::current(&h.ctx).get("chart.toolbar.latest").expect("the button's rect").center();
        for events in [vec![egui::Event::PointerMoved(at)], vec![press(at, true)], vec![press(at, false)], vec![]] {
            h.run(events, |ctx| shell.show(ctx, &engine));
        }
        assert_eq!(shell.chart.time, crate::ui::chart::scale::TimeScale { bar_spacing: 11.0, right_offset: 8.0 });
    }

    #[test]
    fn esc_during_a_line_drag_leaves_the_ticket_armed() {
        let (engine, mut shell, mut h) = window();
        shell.cockpit.ticket_armed = true;
        shell.chart.overlay_state.drag = Some(crate::ui::chart::overlays::Drag::Cancelled);
        h.run(vec![key(egui::Key::Escape)], |ctx| shell.show(ctx, &engine));
        assert!(shell.cockpit.ticket_armed, "Esc went to the drag");
        h.run(vec![key(egui::Key::Escape)], |ctx| shell.show(ctx, &engine));
        assert!(!shell.cockpit.ticket_armed, "with no drag, Esc disarms");
    }

    fn click(h: &mut Harness, shell: &mut Shell, engine: &Arc<Engine>, at: Pos2) {
        for events in [vec![egui::Event::PointerMoved(at)], vec![press(at, true)], vec![press(at, false)], vec![]] {
            h.run(events, |ctx| shell.show(ctx, engine));
        }
    }

    #[test]
    fn opened_releases_show_in_the_desk_whose_rows_expand_and_whose_cross_closes_it() {
        let (engine, mut shell, mut h) = window();
        // Nonfarm payrolls with the two reports released with it.
        let ids = engine.state.read().news.bundle(2000);
        assert_eq!(ids.len(), 3);
        shell.open_releases(ids);
        assert_eq!(shell.dock_tab, DockTab::ReleaseDesk);
        h.run(Vec::new(), |ctx| shell.show(ctx, &engine));
        // The first row (payrolls: biggest, then by name) sits under the desk's header (44 px) and
        // the column header (22 px), inside the body's 8 px margin.
        let body = SlotRegistry::current(&h.ctx).get("dock.body").expect("dock body");
        click(&mut h, &mut shell, &engine, Pos2::new(body.left() + 120.0, body.top() + 8.0 + 44.0 + 22.0 + 24.0));
        assert!(shell.desk.expanded.contains(&2000), "{:?}", shell.desk.expanded);
        // The × at the header's right closes the desk's selection.
        click(&mut h, &mut shell, &engine, Pos2::new(body.right() - 8.0 - 16.0, body.top() + 8.0 + 16.0));
        assert!(shell.chart.releases.is_empty());
    }

    #[test]
    fn the_desk_header_and_its_cross_stay_put_while_the_rows_scroll() {
        // The smallest window, every row of the payrolls bundle open: the rows overflow the dock.
        let engine = demo::engine(DemoState::Normal, NOW);
        let mut shell = Shell::new(UiState::default(), None);
        let mut h = Harness::new(Vec2::new(1100.0, 680.0));
        let ids = engine.state.read().news.bundle(2000);
        shell.open_releases(ids.clone());
        shell.desk.expanded.extend(ids);
        for _ in 0..2 {
            h.run(Vec::new(), |ctx| shell.show(ctx, &engine));
        }
        let body = SlotRegistry::current(&h.ctx).get("dock.body").expect("dock body");
        let over = Pos2::new(body.center().x, body.bottom() - 30.0);
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -400.0), modifiers: egui::Modifiers::NONE };
        h.run(vec![egui::Event::PointerMoved(over)], |ctx| shell.show(ctx, &engine));
        h.run(vec![wheel], |ctx| shell.show(ctx, &engine));
        for _ in 0..30 {
            h.run(Vec::new(), |ctx| shell.show(ctx, &engine));
        }
        // The × is where it was before the scroll.
        click(&mut h, &mut shell, &engine, Pos2::new(body.right() - 8.0 - 16.0, body.top() + 8.0 + 16.0));
        assert!(shell.chart.releases.is_empty(), "the × scrolled away");
    }

    #[test]
    fn layout_saves_once_after_it_settles() {
        let start = UiState::default();
        let mut saver = UiStateSaver::new(start.clone());
        assert_eq!(saver.poll(start.clone(), 0.0), None, "nothing changed");
        let wide = |w| UiState { panel_width: w, ..UiState::default() };
        // A drag: the width changes on several frames.
        assert_eq!(saver.poll(wide(400.0), 1.0), None);
        assert_eq!(saver.poll(wide(420.0), 1.3), None);
        assert_eq!(saver.poll(wide(420.0), 2.2), None, "only 0.9 s since the last change");
        assert_eq!(saver.poll(wide(420.0), 2.4), Some(wide(420.0)));
        assert_eq!(saver.poll(wide(420.0), 5.0), None, "saved once");
        // A change in the last moment is saved at exit.
        assert_eq!(saver.poll(wide(440.0), 6.0), None);
        assert_eq!(saver.flush(wide(440.0)), Some(wide(440.0)));
        assert_eq!(saver.flush(wide(440.0)), None);
    }
}
