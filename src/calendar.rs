//! The calendar as the chart and the release desk read it (A0.9, J9.9, C2.25): every release of
//! the five calendar currencies, importance 1 and up, from the chart's earliest loaded bar (at
//! least 35 days back, from midnight UTC) to 14 days ahead, each with its plain name, its
//! reaction, and its event's statistics. The engine rebuilds it every calendar pass and when
//! older history loads; the snapshot shares it (`Arc`), so a frame never copies it.
//!
//! This is the chart's scope (design, "Calendar scope"); the Iron Guard's news block and the
//! radar caution keep their own USD-only list (`LiveSnapshot::upcoming`).

use crate::db::{CalendarEvent, Database};
use crate::explain;
use crate::reactions::{event_stats, EventStats, Reaction};
use std::collections::HashMap;

/// The window reaches at least this far back, and this far ahead.
pub const MIN_BACK_SECS: i64 = 35 * 86_400;
pub const AHEAD_SECS: i64 = 14 * 86_400;
/// The chart, the desk and the banner show releases of this importance and up (medium).
pub const SHOWN_IMPORTANCE: i32 = 2;
/// The big-news banner warns this long before a big release (C2.25).
pub const BANNER_SECS: i64 = 15 * 60;

/// One release with what the chart and desk show about it.
#[derive(Debug, Clone, PartialEq)]
pub struct NewsEvent {
    pub event: CalendarEvent,
    /// "US Inflation (consumer prices)".
    pub plain_name: String,
    pub what_it_is: Option<&'static str>,
    pub why_it_matters: Option<&'static str>,
    /// How gold moved after it, once released and measured.
    pub reaction: Option<Reaction>,
}

impl NewsEvent {
    pub fn ret_1h(&self) -> Option<f64> {
        self.reaction.as_ref().and_then(|r| r.ret_1h)
    }
}

/// The big release the banner warns about.
#[derive(Debug, Clone, PartialEq)]
pub struct BigSoon {
    /// The release the banner opens.
    pub lead: i64,
    pub time_utc: i64,
    pub plain_name: String,
    /// Other big releases with another name at the same moment.
    pub more: usize,
    /// The largest typical one-hour move among them (USD).
    pub typical_move: Option<f64>,
}

/// How long after a big release the radar keeps its caution: replayed on Aurum's own 5m bars,
/// the range runs about 1.7x normal at a big USD release and 1.4x at +15 min, and is back to
/// normal by +30 min (docs/radar-research.md).
pub const AFTER_SHOCK_SECS: i64 = 30 * 60;

/// The releases in a window, time order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewsBook {
    pub from: i64,
    pub to: i64,
    events: Vec<NewsEvent>,
    /// Each release's place in `events`, by value id.
    by_value: HashMap<i64, usize>,
    stats: HashMap<i64, EventStats>,
}

impl NewsBook {
    /// The window for a chart whose earliest loaded bar opens at `first_bar` (A0.9).
    pub fn window(first_bar: Option<i64>, now: i64) -> (i64, i64) {
        let back = first_bar.unwrap_or(now).min(now - MIN_BACK_SECS);
        (back.div_euclid(86_400) * 86_400, now + AHEAD_SECS)
    }

    /// The book of `events` (the window's), with each one's reaction and the statistics of
    /// every event in it from `reactions` (all saved ones, each with its release's forecast).
    pub fn build(mut events: Vec<CalendarEvent>, reactions: &[(Option<f64>, Reaction)], from: i64, to: i64) -> Self {
        events.sort_by_key(|e| (e.time_utc, e.value_id));
        let by_value: HashMap<i64, &Reaction> = reactions.iter().map(|(_, r)| (r.value_id, r)).collect();
        let mut rows: HashMap<i64, Vec<(Option<f64>, &Reaction)>> = HashMap::new();
        for (forecast, r) in reactions {
            rows.entry(r.event_id).or_default().push((*forecast, r));
        }
        let mut stats = HashMap::new();
        let events = events
            .into_iter()
            .map(|event| {
                if let Some(r) = rows.get(&event.event_id) {
                    stats.entry(event.event_id).or_insert_with(|| event_stats(r));
                }
                let d = explain::describe(&event.name, &event.currency);
                NewsEvent {
                    reaction: by_value.get(&event.value_id).map(|r| (*r).clone()),
                    plain_name: d.plain_name,
                    what_it_is: d.what_it_is,
                    why_it_matters: d.why_it_matters,
                    event,
                }
            })
            .collect::<Vec<NewsEvent>>();
        let by_value = events.iter().enumerate().map(|(i, e)| (e.event.value_id, i)).collect();
        NewsBook { from, to, events, by_value, stats }
    }

    /// Reads the window for `first_bar` at `now` from the database.
    pub fn load(db: &Database, first_bar: Option<i64>, now: i64) -> Self {
        let (from, to) = Self::window(first_bar, now);
        Self::build(db.get_calendar_events(from, to, 1), &db.reactions_with_forecast(), from, to)
    }

    pub fn events(&self) -> &[NewsEvent] {
        &self.events
    }

    /// Releases at `from` or later and before `to`.
    pub fn between(&self, from: i64, to: i64) -> &[NewsEvent] {
        let a = self.events.partition_point(|e| e.event.time_utc < from);
        let b = self.events.partition_point(|e| e.event.time_utc < to).max(a);
        &self.events[a..b]
    }

    pub fn get(&self, value_id: i64) -> Option<&NewsEvent> {
        self.by_value.get(&value_id).map(|&i| &self.events[i])
    }

    /// The statistics of an event's past releases (empty when it has none).
    pub fn stats(&self, event_id: i64) -> EventStats {
        self.stats.get(&event_id).copied().unwrap_or_default()
    }

    /// How far gold typically moved in the hour after this event (the median size).
    pub fn typical_move_1h(&self, event_id: i64) -> Option<f64> {
        self.stats.get(&event_id).and_then(|s| s.all.ret_1h).map(|d| d.median_abs)
    }

    /// A candle click (J9.9): the medium and big releases inside `[bar, bar + step)`, biggest
    /// first; empty when there are none.
    pub fn in_bar(&self, bar: i64, step: i64) -> Vec<i64> {
        biggest_first(self.between(bar, bar + step))
    }

    /// Any other way of opening a release (J9.9): every medium or big release at the same
    /// moment, biggest first, or the release alone.
    pub fn bundle(&self, value_id: i64) -> Vec<i64> {
        let Some(e) = self.get(value_id) else { return vec![value_id] };
        let t = e.event.time_utc;
        let same = biggest_first(self.between(t, t + 1));
        if same.is_empty() {
            vec![value_id]
        } else {
            same
        }
    }

    /// Coming up (A0.11): medium and big releases from 15 minutes ago to 7 days ahead that are not
    /// out yet, time order. Each one's typical move is `typical_move_1h` of its event.
    pub fn upcoming(&self, now: i64) -> Vec<&NewsEvent> {
        self.between(now - 900, now + 7 * 86_400 + 1)
            .iter()
            .filter(|e| e.event.importance >= SHOWN_IMPORTANCE && e.event.actual.is_none())
            .collect()
    }

    /// Minutes since the latest big USD release in the last 30 minutes, out or not yet out, for
    /// the radar's after-release caution; None when there was none.
    pub fn big_usd_since(&self, now: i64) -> Option<i64> {
        self.between(now - AFTER_SHOCK_SECS, now + 1)
            .iter()
            .rev()
            .find(|e| e.event.importance >= 3 && e.event.currency == "USD")
            .map(|e| (now - e.event.time_utc) / 60)
    }

    /// The big release due within 15 minutes of `now`, if any (C2.25): the first one ahead,
    /// with the other big ones at that moment counted once per plain name.
    pub fn big_soon(&self, now: i64) -> Option<BigSoon> {
        let ahead = self.between(now + 1, now + BANNER_SECS + 1);
        let big = |e: &&NewsEvent| e.event.importance >= 3 && e.event.actual.is_none();
        let when = ahead.iter().find(big)?.event.time_utc;
        let mut names: Vec<&NewsEvent> = Vec::new();
        for e in ahead.iter().filter(big).filter(|e| e.event.time_utc == when) {
            if !names.iter().any(|n| n.plain_name == e.plain_name) {
                names.push(e);
            }
        }
        let lead = names[0];
        Some(BigSoon {
            lead: lead.event.value_id,
            time_utc: when,
            plain_name: lead.plain_name.clone(),
            more: names.len() - 1,
            typical_move: names.iter().filter_map(|e| self.typical_move_1h(e.event.event_id)).reduce(f64::max),
        })
    }
}

/// The medium and big releases among `events` (time order), biggest first; equals keep their
/// time order.
fn biggest_first(events: &[NewsEvent]) -> Vec<i64> {
    let mut shown: Vec<&NewsEvent> = events.iter().filter(|e| e.event.importance >= SHOWN_IMPORTANCE).collect();
    shown.sort_by_key(|e| std::cmp::Reverse(e.event.importance));
    shown.iter().map(|e| e.event.value_id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_796_800_000; // 2026-12-09 07:06:40 UTC
    const DAY: i64 = 86_400;

    pub(crate) fn ev(value_id: i64, event_id: i64, time_utc: i64, name: &str, importance: i32) -> CalendarEvent {
        CalendarEvent {
            value_id,
            event_id,
            time_utc,
            country: "US".into(),
            currency: "USD".into(),
            name: name.into(),
            importance,
            unit: "percent".into(),
            multiplier: 0,
            actual: None,
            forecast: Some(3.0),
            previous: Some(2.9),
        }
    }

    fn reaction(value_id: i64, event_id: i64, ret_1h: f64, surprise: f64) -> Reaction {
        Reaction { value_id, event_id, time_utc: 0, surprise: Some(surprise), base_price: 3700.0, ret_1h: Some(ret_1h), ..Reaction::default() }
    }

    #[test]
    fn big_usd_since_counts_the_last_30_minutes_released_or_not() {
        let mut out = ev(1, 10, NOW - 12 * 60 - 30, "CPI y/y", 3);
        out.actual = Some(3.1);
        let book = |events: Vec<CalendarEvent>| NewsBook::build(events, &[], NOW - DAY, NOW + DAY);
        assert_eq!(book(vec![out.clone()]).big_usd_since(NOW), Some(12), "released, actual in");
        assert_eq!(book(vec![ev(2, 11, NOW, "NFP", 3)]).big_usd_since(NOW), Some(0), "due this second");
        assert_eq!(book(vec![ev(3, 12, NOW - 30 * 60, "NFP", 3)]).big_usd_since(NOW), Some(30));
        assert_eq!(book(vec![ev(4, 13, NOW - 31 * 60, "NFP", 3)]).big_usd_since(NOW), None, "too long ago");
        assert_eq!(book(vec![ev(5, 14, NOW + 60, "NFP", 3)]).big_usd_since(NOW), None, "not yet");
        assert_eq!(book(vec![ev(6, 15, NOW - 60, "Claims", 2)]).big_usd_since(NOW), None, "not big");
        let mut eur = ev(7, 16, NOW - 60, "ECB", 3);
        eur.currency = "EUR".into();
        assert_eq!(book(vec![eur]).big_usd_since(NOW), None, "not USD");
        assert_eq!(book(vec![out, ev(8, 17, NOW - 5 * 60, "ISM", 3)]).big_usd_since(NOW), Some(5), "the latest one");
    }

    #[test]
    fn the_window_runs_from_the_earliest_bar_or_35_days_back_to_14_days_ahead() {
        let midnight = |t: i64| t - t.rem_euclid(DAY);
        assert_eq!(NewsBook::window(Some(NOW - 3 * DAY), NOW), (midnight(NOW - 35 * DAY), NOW + 14 * DAY));
        assert_eq!(NewsBook::window(Some(NOW - 400 * DAY), NOW), (midnight(NOW - 400 * DAY), NOW + 14 * DAY));
        assert_eq!(NewsBook::window(None, NOW).0, midnight(NOW - 35 * DAY));
    }

    fn book() -> NewsBook {
        let q = (NOW / 900 + 1) * 900; // the next quarter hour, 07:15
        let mut cpi = ev(1, 10, q, "CPI y/y", 3);
        cpi.actual = None;
        let events = vec![
            ev(5, 50, q - 2 * 3600, "Retail Sales m/m", 2),
            ev(6, 60, q - 2 * 3600 + 120, "Crude Oil Inventories", 1),
            ev(7, 70, q - 2 * 3600 + 300, "Unemployment Rate", 3),
            cpi,
            ev(2, 20, q, "Core CPI m/m", 3),
            ev(3, 30, q, "Average Hourly Earnings m/m", 3),
            ev(4, 40, q, "Jobless Claims", 2),
            ev(8, 80, q + 3600, "GDP q/q", 3),
        ];
        let reactions = vec![
            (Some(3.0), reaction(101, 10, 9.0, 0.2)),
            (Some(3.0), reaction(102, 10, -12.0, -0.1)),
            (Some(3.0), reaction(103, 10, 15.0, 0.3)),
            (Some(0.2), reaction(301, 30, -21.0, 0.1)),
            (None, reaction(5, 50, 4.5, 1.0)),
        ];
        NewsBook::build(events, &reactions, NOW - 35 * DAY, NOW + 14 * DAY)
    }

    #[test]
    fn the_book_keeps_time_order_with_names_reactions_and_statistics() {
        let b = book();
        let times: Vec<i64> = b.events().iter().map(|e| e.event.time_utc).collect();
        assert!(times.windows(2).all(|w| w[0] <= w[1]), "{times:?}");
        assert_eq!(b.get(1).unwrap().plain_name, "US Inflation (consumer prices)");
        assert_eq!(b.get(5).unwrap().ret_1h(), Some(4.5));
        // Event 10: moves 9, -12, 15; sizes 9, 12, 15, median 12; two of three beat.
        let s = b.stats(10);
        assert_eq!((s.samples, s.all.ret_1h.unwrap().median_abs, s.beat.ret_1h.unwrap().n), (3, 12.0, 2));
        assert_eq!(b.typical_move_1h(10), Some(12.0));
        // A reaction without a forecast counts in "all" only.
        assert_eq!((b.stats(50).all.ret_1h.unwrap().n, b.stats(50).beat.ret_1h), (1, None));
        assert_eq!(b.stats(999), EventStats::default());
        assert_eq!(b.between(times[0], times[0] + 121).len(), 2);
    }

    #[test]
    fn a_candle_click_takes_its_medium_and_big_releases_biggest_first() {
        let b = book();
        let q = (NOW / 900 + 1) * 900;
        // The 15-minute bar from q - 2 h: retail sales (2), crude oil (1, left out), unemployment (3).
        assert_eq!(b.in_bar(q - 2 * 3600, 900), vec![7, 5]);
        // A 1-minute bar holds only retail sales.
        assert_eq!(b.in_bar(q - 2 * 3600, 60), vec![5]);
        assert_eq!(b.in_bar(q - 3600, 900), Vec::<i64>::new());
    }

    #[test]
    fn other_entry_points_take_everything_at_the_same_moment() {
        let b = book();
        // Three big and one medium at q; biggest first, in time then id order among equals.
        assert_eq!(b.bundle(4), vec![1, 2, 3, 4]);
        // Crude oil is small: alone. An unknown release: alone.
        assert_eq!(b.bundle(6), vec![6]);
        assert_eq!(b.bundle(999), vec![999]);
    }

    #[test]
    fn coming_up_lists_medium_and_big_releases_not_out_yet_for_a_week() {
        let q = (NOW / 900 + 1) * 900;
        let mut out = ev(9, 90, NOW - 600, "GDP q/q", 3);
        out.actual = Some(0.4);
        let book = NewsBook::build(
            vec![
                ev(1, 10, NOW - 901, "CPI y/y", 3),
                ev(2, 20, NOW - 900, "PPI m/m", 2),
                out,
                ev(3, 30, q, "Crude Oil Inventories", 1),
                ev(4, 40, NOW + 7 * DAY, "Retail Sales m/m", 2),
                ev(5, 50, NOW + 7 * DAY + 1, "Nonfarm Payrolls", 3),
            ],
            &[],
            0,
            i64::MAX,
        );
        let ids: Vec<i64> = book.upcoming(NOW).iter().map(|e| e.event.value_id).collect();
        // 15 minutes back is in, a second more is not; published, small and past a week are out.
        assert_eq!(ids, vec![2, 4]);
    }

    #[test]
    fn the_banner_names_the_big_release_due_within_15_minutes() {
        let b = book();
        let q = (NOW / 900 + 1) * 900;
        // At q - 10 min: CPI leads; Core CPI has the same plain name, so only the earnings
        // report counts as one more.
        let soon = b.big_soon(q - 600).unwrap();
        assert_eq!((soon.lead, soon.time_utc, soon.plain_name.as_str()), (1, q, "US Inflation (consumer prices)"));
        assert_eq!(soon.more, 1, "earnings; Core CPI has the same plain name");
        // CPI's typical move 12, earnings 21: the larger.
        assert_eq!(soon.typical_move, Some(21.0));
        assert_eq!(b.big_soon(q - 900).map(|s| s.lead), Some(1), "15 minutes before is inside");
        assert_eq!(b.big_soon(q - 901), None);
        assert_eq!(b.big_soon(q), None, "due now is no longer ahead");
        // Once published, it no longer warns.
        let mut events: Vec<CalendarEvent> = b.events().iter().map(|e| e.event.clone()).collect();
        events.iter_mut().filter(|e| e.time_utc == q).for_each(|e| e.actual = Some(3.1));
        assert_eq!(NewsBook::build(events, &[], b.from, b.to).big_soon(q - 600), None);
    }
}
