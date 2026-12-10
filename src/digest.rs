//! The Daily summary (G6.1-G6.5), ported from the old app's `explain.day_digest` and `digest`
//! at `e0467b1`. Pure: `day_digest` takes one day's H1 bars, its releases (with their 1-hour
//! reaction) and its headlines; `digest` reads them from the database for the last seven days in
//! the configured zone. The golden test runs `day_digest` on the old code's sample.

use crate::explain::{describe, gold_move, result_text};
use crate::model::{CalendarEvent, Candle};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// The headline topics (`HEADLINE_TOPICS`), in the old code's order.
const TOPICS: [(&str, &str); 8] = [
    ("Interest rates & central banks", r"\b(fed|fomc|powell|warsh|rate hike|rate cut|rates?|central bank|ecb|boe|boj|pboc)\b"),
    ("Inflation", r"\b(inflation|cpi|ppi|pce|prices)\b"),
    ("US dollar & bond yields", r"\b(dollar|usd|dxy|yields?|treasur\w*|bonds?)\b"),
    ("Wars & world tensions", r"\b(war|missiles?|attacks?|strikes?|hormuz|iran\w*|israel\w*|houthis?|russia\w*|ukrain\w*|sanctions?|ceasefire|military|projectiles?)\b"),
    ("Jobs & economy", r"\b(jobs?|payrolls?|unemployment|jobless|gdp|retail sales|recession|growth|economy)\b"),
    ("Oil & energy", r"\b(oil|crude|opec|wti|brent|energy|shipping)\b"),
    ("Trade & tariffs", r"\b(tariffs?|trade war|trade deal|exports?|imports?)\b"),
    ("Gold & metals", r"\b(gold|xau|bullion|silver|precious|platinum|mining|miners?)\b"),
];

fn topic_res() -> &'static [Regex] {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    RES.get_or_init(|| TOPICS.iter().map(|(_, p)| Regex::new(&format!("(?i){p}")).expect("topic regex")).collect())
}

/// The topics a headline is about (`classify_headline`).
pub fn classify(title: &str) -> Vec<&'static str> {
    TOPICS.iter().zip(topic_res()).filter(|(_, re)| re.is_match(title)).map(|((name, _), _)| *name).collect()
}

/// A release of the day, with gold's move in the hour after it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DayRelease {
    pub event: CalendarEvent,
    pub ret_1h: Option<f64>,
}

/// A headline of the day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DayHeadline {
    pub title: String,
    pub url: String,
    pub time_utc: i64,
    pub tone: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DayPrice {
    pub open: f64,
    pub close: f64,
    pub high: f64,
    pub low: f64,
    pub change: f64,
    pub change_pct: f64,
}

/// One key release (G6.4): the lead of the releases at one time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyRelease {
    pub time_utc: i64,
    pub time_local: String,
    pub importance: i32,
    pub plain_name: String,
    pub name: String,
    pub currency: String,
    pub text: String,
    pub gold_reaction: Option<f64>,
    pub gold_reaction_text: Option<String>,
    pub also_released: Vec<String>,
    pub value_id: i64,
    /// Every release at this time, for the Release desk.
    pub value_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Topic {
    pub topic: String,
    pub count: usize,
    pub examples: Vec<DayHeadline>,
}

/// One day's card (G6.2-G6.5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DayDigest {
    /// The local date, "2026-12-10", and its weekday, "Thursday".
    pub date: String,
    pub weekday: String,
    pub start_utc: i64,
    pub end_utc: i64,
    pub is_today: bool,
    pub price: Option<DayPrice>,
    /// The H1 bar with the largest open-to-close move: (its time, the move).
    pub biggest_hour: Option<(i64, f64)>,
    pub key_releases: Vec<KeyRelease>,
    pub topics: Vec<Topic>,
    pub headline_count: usize,
    pub news_mood: String,
    pub summary: String,
}

/// Python's `round(x, 2)`: exact ties go to the even neighbour.
fn round2(x: f64) -> f64 {
    crate::reactions::round_dp(x, 2)
}

fn clock(utc: i64, tz_offset_mins: i32) -> String {
    let local = utc + tz_offset_mins as i64 * 60;
    format!("{:02}:{:02}", local.rem_euclid(86_400) / 3600, local.rem_euclid(3600) / 60)
}

/// The headlines' mood (`_mood`).
pub fn mood(tones: &[f64]) -> String {
    if tones.is_empty() {
        return "no headlines collected".into();
    }
    let m = crate::reactions::np_sum(tones.iter().copied()) / tones.len() as f64;
    if m > 0.15 {
        "leaning positive for gold".into()
    } else if m < -0.15 {
        "leaning negative for gold".into()
    } else {
        "mixed".into()
    }
}

/// `day_digest`: `h1` the day's H1 bars (oldest first), `releases` its releases of importance 2
/// and up up to `now` (in time order), `headlines` its headlines (newest first, at most 500).
pub fn day_digest(day_start: i64, tz_offset_mins: i32, now: i64, h1: &[Candle], releases: &[DayRelease], headlines: &[DayHeadline]) -> DayDigest {
    let day_end = day_start + 86_400;
    let local = chrono::DateTime::from_timestamp(day_start + tz_offset_mins as i64 * 60, 0).unwrap_or_default();
    let is_today = day_start <= now && now < day_end;
    let mut sentences: Vec<String> = Vec::new();

    let mut price = None;
    let mut biggest_hour = None;
    if let (Some(first), Some(last)) = (h1.first(), h1.last()) {
        let (o, c) = (first.open, last.close);
        let hi = h1.iter().map(|b| b.high).fold(f64::NEG_INFINITY, f64::max);
        let lo = h1.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
        let chg = c - o;
        price = Some(DayPrice { open: o, close: c, high: hi, low: lo, change: round2(chg), change_pct: round2(chg / o * 100.0) });
        let verb = if chg > 0.0 { "rose" } else { "fell" };
        let so_far = if is_today { " since midnight" } else { "" };
        sentences.push(format!(
            "Gold {verb} ${:.2} ({:.1}%){so_far}, trading between ${} and ${} (a ${:.0} range).",
            chg.abs(),
            chg.abs() / o * 100.0,
            crate::ui::theme::fmt_price(lo),
            crate::ui::theme::fmt_price(hi),
            hi - lo
        ));
        // `idxmax` of the absolute moves: the first bar with the largest.
        let mut best: Option<&Candle> = None;
        for b in h1 {
            if best.is_none_or(|x| (b.close - b.open).abs() > (x.close - x.open).abs()) {
                best = Some(b);
            }
        }
        biggest_hour = best.map(|b| (b.time, round2(b.close - b.open)));
    }

    // Non-US releases count only when they are big and well known.
    let kept: Vec<(&DayRelease, crate::explain::Described)> = releases
        .iter()
        .map(|r| (r, describe(&r.event.name, &r.event.currency)))
        .filter(|(r, d)| r.event.currency == "USD" || (r.event.importance >= 3 && d.what_it_is.is_some()))
        .collect();
    let mut times: Vec<i64> = Vec::new();
    for (r, _) in &kept {
        if !times.contains(&r.event.time_utc) {
            times.push(r.event.time_utc);
        }
    }
    let mut key: Vec<KeyRelease> = times
        .iter()
        .map(|&t| {
            let grp: Vec<&(&DayRelease, crate::explain::Described)> = kept.iter().filter(|(r, _)| r.event.time_utc == t).collect();
            // The headline number a report would quote: the first with the largest key.
            let rank = |(r, _): &&(&DayRelease, crate::explain::Described)| {
                let e = &r.event;
                (e.importance, e.forecast.is_some(), e.currency == "USD", e.unit == "percent" || e.unit == "job", e.name.contains("y/y"))
            };
            let mut lead = grp[0];
            for g in &grp[1..] {
                if rank(g) > rank(&lead) {
                    lead = g;
                }
            }
            let (lr, ld) = lead;
            let mv = grp.iter().find_map(|(r, _)| r.ret_1h);
            let mut also: Vec<String> = Vec::new();
            for (r, d) in &grp {
                if std::ptr::eq(*r, *lr) || d.plain_name == ld.plain_name || also.contains(&d.plain_name) {
                    continue;
                }
                also.push(d.plain_name.clone());
            }
            also.truncate(4);
            KeyRelease {
                time_utc: t,
                time_local: clock(t, tz_offset_mins),
                importance: lr.event.importance,
                plain_name: ld.plain_name.clone(),
                name: lr.event.name.clone(),
                currency: lr.event.currency.clone(),
                text: result_text(&ld.plain_name, &lr.event).unwrap_or_else(|| format!("{}.", ld.plain_name)),
                gold_reaction: mv,
                gold_reaction_text: gold_move(mv, "hour"),
                also_released: also,
                value_id: lr.event.value_id,
                value_ids: grp.iter().map(|(r, _)| r.event.value_id).collect(),
            }
        })
        .collect();
    // By the size of gold's reaction, then importance, largest first (a stable sort).
    key.sort_by(|a, b| {
        let ka = (a.gold_reaction.unwrap_or(0.0).abs(), a.importance);
        let kb = (b.gold_reaction.unwrap_or(0.0).abs(), b.importance);
        kb.partial_cmp(&ka).unwrap_or(std::cmp::Ordering::Equal)
    });

    if let (Some((bt, mv)), false) = (biggest_hour, key.is_empty()) {
        let cause = key.iter().find(|r| bt - 900 <= r.time_utc && r.time_utc < bt + 3600);
        let p = price.as_ref().expect("a biggest hour has a price");
        if let Some(cause) = cause.filter(|_| mv.abs() >= 0.3 * (p.high - p.low)) {
            let direction = if mv < 0.0 { "drop" } else { "jump" };
            sentences.push(format!(
                "The biggest {direction} (${:.0} in one hour) came at {}, right after this news: {}",
                mv.abs(),
                cause.time_local,
                cause.text
            ));
        }
    } else if key.is_empty() {
        sentences.push("There were no major scheduled economic releases.".into());
    }
    key.truncate(4);

    // Topics, by how many headlines name them (first seen first among equals), top four.
    let mut topic_rows: Vec<(&str, Vec<&DayHeadline>)> = Vec::new();
    for h in headlines {
        for t in classify(&h.title) {
            match topic_rows.iter_mut().find(|(n, _)| *n == t) {
                Some((_, v)) => v.push(h),
                None => topic_rows.push((t, vec![h])),
            }
        }
    }
    topic_rows.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
    topic_rows.truncate(4);
    let news_mood = mood(&headlines.iter().map(|h| h.tone).collect::<Vec<_>>());
    if !topic_rows.is_empty() {
        let names: Vec<String> = topic_rows
            .iter()
            .take(3)
            .map(|(t, _)| if let Some(rest) = t.strip_prefix("US ") { format!("the US {rest}") } else { t.to_lowercase() })
            .collect();
        let listed = match names.as_slice() {
            [one] => one.clone(),
            [init @ .., last] => format!("{} and {last}", init.join(", ")),
            [] => String::new(),
        };
        sentences.push(format!("The news was mostly about {listed}; overall headline mood was {news_mood}."));
    }
    let weekday = local.format("%A").to_string();
    if (weekday == "Saturday" || weekday == "Sunday") && price.as_ref().is_some_and(|p| p.high - p.low < 15.0) {
        sentences.push("Weekend trading is usually quiet because the main gold markets are closed.".into());
    }
    DayDigest {
        date: local.format("%Y-%m-%d").to_string(),
        weekday,
        start_utc: day_start,
        end_utc: day_end.min(now),
        is_today,
        price,
        biggest_hour,
        key_releases: key,
        topics: topic_rows
            .into_iter()
            .map(|(t, hs)| Topic { topic: t.into(), count: hs.len(), examples: hs.into_iter().take(3).cloned().collect() })
            .collect(),
        headline_count: headlines.len(),
        news_mood,
        summary: if sentences.is_empty() { "No data for this day yet.".into() } else { sentences.join(" ") },
    }
}

/// The days of the Daily summary (G6.1).
pub const DAYS: usize = 7;

/// The last `days` days, today first, in the configured zone, from everything the caller read:
/// H1 bars, releases of importance 2 and up, and headlines over those days.
pub fn from_parts(days: usize, tz_offset_mins: i32, now: i64, h1: &[Candle], releases: &[DayRelease], headlines: &[DayHeadline]) -> Vec<DayDigest> {
    let tz = tz_offset_mins as i64 * 60;
    let today_start = (now + tz).div_euclid(86_400) * 86_400 - tz;
    (0..days.clamp(1, 60))
        .map(|i| {
            let start = today_start - i as i64 * 86_400;
            let end = start + 86_400;
            let bars: Vec<Candle> = h1.iter().filter(|b| b.time >= start && b.time <= end - 1).cloned().collect();
            let mut day_releases: Vec<DayRelease> =
                releases.iter().filter(|r| r.event.time_utc >= start && r.event.time_utc <= end.min(now) && r.event.importance >= 2).cloned().collect();
            day_releases.sort_by_key(|r| r.event.time_utc);
            let mut day_heads: Vec<DayHeadline> = headlines.iter().filter(|h| h.time_utc >= start && h.time_utc <= end - 1).cloned().collect();
            day_heads.sort_by(|a, b| b.time_utc.cmp(&a.time_utc));
            day_heads.truncate(500);
            day_digest(start, tz_offset_mins, now, &bars, &day_releases, &day_heads)
        })
        .collect()
}

/// The last `days` days from the database (`digest`).
pub fn digest(db: &crate::db::Database, days: usize, tz_offset_mins: i32, now: i64) -> Vec<DayDigest> {
    let from = now - (days as i64 + 1) * 86_400;
    let reactions: std::collections::HashMap<i64, Option<f64>> = db.reactions().into_iter().map(|r| (r.value_id, r.ret_1h)).collect();
    let releases: Vec<DayRelease> = db
        .get_calendar_events(from, now, 2)
        .into_iter()
        .map(|e| DayRelease { ret_1h: reactions.get(&e.value_id).copied().flatten(), event: e })
        .collect();
    let headlines: Vec<DayHeadline> = db
        .get_headlines(5000)
        .into_iter()
        .filter(|h| h.time_utc >= from)
        .map(|h| DayHeadline { title: h.title, url: h.url, time_utc: h.time_utc, tone: h.tone })
        .collect();
    from_parts(days, tz_offset_mins, now, &db.get_candles("H1", Some(from), None, 15_000), &releases, &headlines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// The old app's `day_digest` on fixed days (`tests/fixtures/make_digest_golden.py`): the
    /// summary, the key releases and the topics, day by day.
    #[test]
    fn the_daily_summary_matches_the_old_app() {
        let golden: Value = serde_json::from_str(include_str!("../tests/fixtures/digest_golden.json")).unwrap();
        let tz = golden["tz_minutes"].as_i64().unwrap() as i32;
        let days = golden["days"].as_array().unwrap();
        for case in golden["cases"].as_array().unwrap() {
            let day = days.iter().find(|d| d["name"] == case["name"]).unwrap();
            let h1: Vec<Candle> = day["h1"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| Candle {
                    time: b["time"].as_i64().unwrap(),
                    open: b["open"].as_f64().unwrap(),
                    high: b["high"].as_f64().unwrap(),
                    low: b["low"].as_f64().unwrap(),
                    close: b["close"].as_f64().unwrap(),
                    tick_volume: 0,
                    spread: 0,
                })
                .collect();
            let releases: Vec<DayRelease> = day["releases"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| DayRelease { ret_1h: e["ret_1h"].as_f64(), event: serde_json::from_value(e.clone()).unwrap() })
                .collect();
            let mut heads: Vec<DayHeadline> = serde_json::from_value(day["headlines"].clone()).unwrap();
            heads.sort_by(|a, b| b.time_utc.cmp(&a.time_utc));
            let (start, now) = (day["day_start"].as_i64().unwrap(), day["now"].as_i64().unwrap());
            let got = day_digest(start, tz, now, &h1, &releases, &heads);
            let want = &case["out"];
            let name = case["name"].as_str().unwrap();
            assert_eq!(got.summary, want["summary"].as_str().unwrap(), "{name}: summary");
            assert_eq!((got.date.as_str(), got.weekday.as_str()), (want["date"].as_str().unwrap(), want["weekday"].as_str().unwrap()), "{name}: date");
            assert_eq!(got.news_mood, want["news_mood"].as_str().unwrap(), "{name}: mood");
            assert_eq!(got.headline_count as u64, want["headline_count"].as_u64().unwrap(), "{name}: headlines");
            let keys: Vec<(String, String, Vec<String>, Option<String>, i64)> = want["key_releases"]
                .as_array()
                .unwrap()
                .iter()
                .map(|k| {
                    (
                        k["time_local"].as_str().unwrap().to_string(),
                        k["text"].as_str().unwrap().to_string(),
                        k["also_released"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_string()).collect(),
                        k["gold_reaction_text"].as_str().map(str::to_string),
                        k["value_id"].as_i64().unwrap(),
                    )
                })
                .collect();
            let got_keys: Vec<(String, String, Vec<String>, Option<String>, i64)> = got
                .key_releases
                .iter()
                .map(|k| (k.time_local.clone(), k.text.clone(), k.also_released.clone(), k.gold_reaction_text.clone(), k.value_id))
                .collect();
            assert_eq!(got_keys, keys, "{name}: key releases");
            let topics: Vec<(String, u64, Vec<String>)> = want["topics"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| {
                    (
                        t["topic"].as_str().unwrap().to_string(),
                        t["count"].as_u64().unwrap(),
                        t["examples"].as_array().unwrap().iter().map(|e| e["title"].as_str().unwrap().to_string()).collect(),
                    )
                })
                .collect();
            let got_topics: Vec<(String, u64, Vec<String>)> =
                got.topics.iter().map(|t| (t.topic.clone(), t.count as u64, t.examples.iter().map(|e| e.title.clone()).collect())).collect();
            assert_eq!(got_topics, topics, "{name}: topics");
        }
    }

    #[test]
    fn headlines_are_sorted_into_the_old_topics() {
        assert_eq!(classify("Fed's Powell says inflation still too high"), vec!["Interest rates & central banks", "Inflation"]);
        assert_eq!(classify("Iran warns of strikes; oil and gold up"), vec!["Wars & world tensions", "Oil & energy", "Gold & metals"]);
        assert!(classify("Quiet session").is_empty());
    }
}
