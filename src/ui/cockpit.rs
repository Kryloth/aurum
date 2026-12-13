//! The right panel's shared state (`CockpitState`), its tabs (`DeskTab`) and the dispatch to each
//! tab's module (`render_tab`).

use crate::config::ConfigDraft;
use crate::engine::{Engine, LiveSnapshot};
use crate::model::{Dollars, Lots};
use crate::order_math::Level;
use crate::ui::chart::ChartFocus;
use std::sync::Arc;

/// The right panel's tabs, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeskTab {
    Trade,
    History,
    Guard,
    Market,
    News,
    Settings,
}

impl DeskTab {
    pub const ALL: [DeskTab; 6] = [Self::Trade, Self::History, Self::Guard, Self::Market, Self::News, Self::Settings];

    /// The id used by `--tab` and the saved `ui_state.tab`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Trade => "trade",
            Self::History => "history",
            Self::Guard => "guard",
            Self::Market => "market",
            Self::News => "news",
            Self::Settings => "settings",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id.to_ascii_lowercase())
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Trade => "Trade",
            Self::History => "History",
            Self::Guard => "Guard",
            Self::Market => "Market",
            Self::News => "News",
            Self::Settings => "Settings",
        }
    }
}

pub struct CockpitState {
    pub tab: DeskTab,
    pub ticket_armed: bool,
    pub close_unlocked: bool,
    pub side_buy: bool,
    pub lots_str: String,
    pub count: usize,
    /// "Any": the order count comes from its own stepper (1-20, D3.3).
    pub count_any: bool,
    /// When Go last sent (milliseconds), so the note line shows that send's result.
    pub sent_at: Option<i64>,
    /// Why the last send was refused before it left (the guard, demo mode).
    pub send_error: Option<String>,
    pub use_tp: bool,
    pub tp_str: String,
    pub use_sl: bool,
    pub sl_str: String,
    /// Per-trade Auto-BE toggle on the ticket (synced when `config.auto_be.default_on` changes).
    pub auto_be: bool,
    pub auto_be_synced_default: Option<bool>,
    pub override_input: String,
    pub override_err: Option<String>,
    /// The one settings draft the Guard and Settings tabs share (re-synced every frame).
    pub draft: Option<ConfigDraft>,
    /// The Guard tab's rule groups (the next-day limits, the at-once alerts): open or folded.
    pub guard_rules_open: [bool; 2],
    /// The Market tab's Outlook horizon in hours (F5.1; 4 at start, as the old app).
    pub outlook_hours: f64,
    /// Releases a tab asked the Release desk to show (value ids); the shell takes them.
    pub open_releases: Option<Vec<i64>>,
    /// The News tab's controls.
    pub news: crate::ui::news::NewsState,
    /// The Daily summary's open topic: (the day's date, the topic), its headlines unfolded.
    pub digest_topic: Option<(String, String)>,
    /// The close request sent last and when (ms): its button shows that it is running.
    pub closing: Option<(crate::engine::CloseJob, i64)>,
}

impl Default for CockpitState {
    fn default() -> Self {
        Self {
            tab: DeskTab::Trade,
            ticket_armed: false,
            close_unlocked: false,
            side_buy: true,
            lots_str: "0.05".into(),
            count: 1,
            count_any: false,
            sent_at: None,
            send_error: None,
            use_tp: true,
            tp_str: "5".into(),
            use_sl: true,
            sl_str: "35".into(),
            auto_be: false,
            auto_be_synced_default: None,
            override_input: String::new(),
            override_err: None,
            draft: None,
            guard_rules_open: [false, false],
            closing: None,
            outlook_hours: 4.0,
            open_releases: None,
            digest_topic: None,
            news: Default::default(),
        }
    }
}

impl CockpitState {
    /// Esc with nothing floating open: disarm the ticket and re-lock closing.
    pub fn disarm(&mut self) {
        self.ticket_armed = false;
        self.close_unlocked = false;
    }

    /// A ticket amount from a dragged preview line on the chart: that band turns on.
    pub fn set_amount(&mut self, level: Level, dollars: Dollars) {
        let text = format!("{dollars:.0}");
        match level {
            Level::Target => (self.use_tp, self.tp_str) = (true, text),
            Level::Stop => (self.use_sl, self.sl_str) = (true, text),
        }
    }

    /// Whether the target or the stop band is on.
    pub fn band_on(&self, level: Level) -> bool {
        match level {
            Level::Target => self.use_tp,
            Level::Stop => self.use_sl,
        }
    }

    /// Turns a band on or off. Turning the stop on starts it at the profit amount (D3.5).
    pub fn set_band(&mut self, level: Level, on: bool) {
        match level {
            Level::Target => self.use_tp = on,
            Level::Stop => {
                if on && !self.use_sl && self.use_tp && self.amount(Level::Target).is_some() {
                    self.sl_str = self.tp_str.clone();
                }
                self.use_sl = on;
            }
        }
    }

    /// The band's dollar amount as typed (at least $1 when it cannot be read).
    pub fn amount_value(&self, level: Level) -> f64 {
        let s = match level {
            Level::Target => &self.tp_str,
            Level::Stop => &self.sl_str,
        };
        s.trim().parse::<f64>().ok().filter(|v| *v > 0.0).unwrap_or(1.0)
    }

    /// A stepper moved a band to `dollars`: the band turns on (the stepper contract).
    pub fn set_amount_value(&mut self, level: Level, dollars: f64) {
        self.set_amount(level, Dollars::new(dollars));
    }

    /// The band's amount when it is on and a positive number.
    pub fn amount(&self, level: Level) -> Option<Dollars> {
        let (on, s) = match level {
            Level::Target => (self.use_tp, &self.tp_str),
            Level::Stop => (self.use_sl, &self.sl_str),
        };
        on.then(|| s.trim().parse::<f64>().ok()).flatten().filter(|v| *v > 0.0).map(Dollars::new)
    }

    /// The lots an order from the ticket goes out with: the typed lots snapped half up to the
    /// broker's volume step, or `None` when they are not a positive number (the ticket refuses
    /// to send). The chart's preview uses the same figure, so it shows the real levels.
    pub fn order_lots(&self, volume_step: f64) -> Option<Lots> {
        let raw = self.lots_str.trim().parse::<f64>().ok()?;
        (volume_step > 0.0 && raw > 0.0)
            .then(|| (((raw / volume_step) + 0.5).floor() * volume_step * 1e8).round() / 1e8)
            .filter(|v| *v > 0.0)
            .map(Lots::new)
    }

    /// The lots the ticket would send: snapped to the broker's step, and inside the broker's
    /// minimum and maximum and today's per-order cap (D3.2); `None` otherwise. The chart's preview
    /// uses the same figure.
    pub fn sendable_lots(&self, snap: &LiveSnapshot) -> Option<Lots> {
        let spec = snap.desk.as_ref().and_then(|d| d.spec.as_ref());
        let (step, min, max) = spec.map_or((0.01, 0.01, f64::INFINITY), |s| (s.volume_step, s.volume_min, s.volume_max));
        let cap = snap.guard.as_ref().map_or(snap.config.discipline.max_order_lots, |g| g.effective_rules.max_order_lots).get();
        self.order_lots(step).filter(|l| l.get() >= min - 1e-9 && l.get() <= max.min(cap) + 1e-9)
    }

    /// Brings the shared settings draft in line with the live config (call every frame).
    pub fn sync_draft(&mut self, snap: &LiveSnapshot) {
        self.draft
            .get_or_insert_with(|| ConfigDraft::new(&snap.config))
            .sync(&snap.config);
    }
}

/// The body of the right panel's active tab. The shell draws the tab bar and scrolls this
/// inside a fixed slot.
/// `focus` is the chart's selection: History rows set it (C2.23).
/// `span` is the chart's shaded span: the Daily summary's cards toggle their day.
/// `visible` is the chart's shown time range (All news's "match chart").
pub fn render_tab(
    ui: &mut egui::Ui,
    engine: &Arc<Engine>,
    snap: &LiveSnapshot,
    state: &mut CockpitState,
    focus: &mut Option<ChartFocus>,
    span: &mut Option<crate::ui::chart::ChartSpan>,
    visible: Option<(i64, i64)>,
) {
    match state.tab {
        DeskTab::Trade => render_trade_tab(ui, engine, snap, state),
        DeskTab::History => crate::ui::history::render(ui, engine, snap, focus, chrono::Utc::now().timestamp()),
        DeskTab::Guard => crate::ui::guard::render(ui, engine, snap, state),
        DeskTab::Market => crate::ui::market::render(ui, snap, state, span, chrono::Utc::now().timestamp()),
        DeskTab::News => crate::ui::news::render(ui, snap, state, visible, chrono::Utc::now().timestamp()),
        DeskTab::Settings => crate::ui::settings::render(ui, engine, snap, state),
    }
}

fn render_trade_tab(ui: &mut egui::Ui, engine: &Arc<Engine>, snap: &LiveSnapshot, state: &mut CockpitState) {
    crate::ui::trade::render(ui, engine, snap, state, chrono::Utc::now().timestamp());
}
