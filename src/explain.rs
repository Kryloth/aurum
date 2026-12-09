//! Plain-English names and sentences for calendar releases, ported from the old app's
//! `backend/goldcore/explain.py` (I8.6, J9.4-J9.6): the glossary (plain names, region prefixes,
//! what a report is and why it matters for gold), number formatting by unit, the result
//! against the forecast, and the history sentences. The golden test checks every function
//! against strings the old Python produced (`tests/fixtures/make_news_golden.py`).

use crate::db::CalendarEvent;
use crate::reactions::{Dist, EventStats};
use regex::Regex;
use std::sync::OnceLock;

/// A release described for a beginner.
#[derive(Debug, Clone, PartialEq)]
pub struct Described {
    /// Region prefix and plain name, e.g. "US Inflation (consumer prices)".
    pub plain_name: String,
    pub what_it_is: Option<&'static str>,
    pub why_it_matters: Option<&'static str>,
}

/// Region prefixes by currency; another currency is its own prefix.
const REGION: [(&str, &str); 5] = [("USD", "US"), ("EUR", "Eurozone"), ("GBP", "UK"), ("JPY", "Japan"), ("CNY", "China")];

/// (pattern, plain name, what it is, why it matters for gold). The first match wins, so the
/// specific patterns come first. Copied from the old app's `GLOSSARY`.
const GLOSSARY: [(&str, &str, &str, &str); 23] = [
    (r"interest rate decision|fomc statement|rate statement",
     "Interest rate decision", "The central bank decides its main interest rate.",
     "Higher rates make interest-paying assets more attractive than gold, so hikes usually push gold down and cuts push it up."),
    (r"fomc press conference|fomc economic projections|fomc minutes|beige book",
     "Fed meeting details", "Extra detail on what the US central bank (the Fed) is thinking.",
     "Hints about future rate hikes usually hurt gold; hints about cuts usually help it."),
    (r"(chair|governor|president|member|speech|testimony)",
     "Central bank speech", "A central bank official speaks in public.",
     "Comments about future interest rates can move gold quickly, especially from the Fed Chair."),
    (r"nonfarm payrolls|private nonfarm",
     "Jobs report (new jobs added)", "How many jobs the US economy added last month.",
     "Strong hiring means the Fed can keep rates high, which usually weighs on gold. Weak hiring usually helps gold."),
    (r"adp nonfarm",
     "Private jobs estimate (ADP)", "An early estimate of private-sector hiring, two days before the official jobs report.",
     "Often read as a preview of the main jobs report."),
    (r"unemployment rate",
     "Unemployment rate", "The share of people who want a job but can't find one.",
     "Rising unemployment makes rate cuts more likely, which usually helps gold."),
    (r"jobless claims",
     "Weekly unemployment claims", "How many people filed for unemployment benefits last week.",
     "More claims point to a weaker job market, which usually helps gold."),
    (r"jolts",
     "Job openings", "How many jobs employers are trying to fill.",
     "Fewer openings point to a cooling economy, which usually helps gold."),
    (r"average hourly earnings|employment cost|unit labor",
     "Wage growth", "How fast pay is rising.",
     "Fast wage growth keeps inflation and interest rates high, which usually weighs on gold."),
    (r"core pce|pce price",
     "Inflation (Fed's favourite measure)", "The PCE price index, the inflation gauge the Fed targets.",
     "Hotter inflation means higher rates for longer, which usually weighs on gold in the short term."),
    (r"\bcpi\b|consumer price|hicp",
     "Inflation (consumer prices)", "How fast prices of everyday goods and services are rising.",
     "Hotter-than-expected inflation means rates stay high, which usually pushes gold down in the short term."),
    (r"\bppi\b|producer price",
     "Inflation (producer prices)", "How fast prices charged by businesses are rising; an early sign for consumer inflation.",
     "Higher producer prices can mean higher inflation ahead, which usually weighs on gold."),
    (r"inflation expectations",
     "Inflation expectations", "How much inflation people expect in the future.",
     "Higher expected inflation can support gold as a store of value, but can also mean higher rates."),
    (r"retail sales|retail control",
     "Shopping / consumer spending", "How much people spent in shops last month.",
     "Strong spending means a strong economy and possibly higher rates, which usually weighs on gold."),
    (r"\bgdp\b",
     "Economic growth (GDP)", "How fast the whole economy grew.",
     "Strong growth tends to weigh on gold; weak growth or recession fears tend to help it."),
    (r"\bpmi\b|ism |business barometer|empire state|philadelphia fed",
     "Business activity survey", "A survey asking companies whether business is getting better or worse.",
     "Weak readings raise growth worries, which usually help gold."),
    (r"consumer sentiment|consumer confidence|consumer expectations",
     "Consumer mood survey", "How confident people feel about the economy.",
     "Usually a smaller effect on gold."),
    (r"industrial production|factory orders|durable goods",
     "Factory output and orders", "How much factories produced or were asked to produce.",
     "Usually a smaller effect on gold."),
    (r"home sales|housing starts|building permits|hpi|construction",
     "Housing market data", "Activity in the housing market.",
     "Usually a smaller effect on gold."),
    (r"crude oil|rig count",
     "Oil supply data", "US oil stockpiles or drilling activity.",
     "Moves oil prices; gold is affected only indirectly."),
    (r"trade balance|current account|exports|imports",
     "Trade balance", "Exports minus imports.",
     "Usually a smaller effect on gold."),
    (r"auction",
     "Government bond auction", "The government borrows money by selling bonds.",
     "Weak demand can push bond yields up, which can weigh on gold."),
    (r"cftc gold",
     "Big traders' gold positions", "How many bets large speculators hold on gold rising vs falling.",
     "Shows positioning; usually not a short-term driver."),
];

fn glossary() -> &'static [Regex] {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    RES.get_or_init(|| GLOSSARY.iter().map(|g| Regex::new(&format!("(?i){}", g.0)).expect("glossary pattern")).collect())
}

/// The region prefix for `currency` ("US" for USD; an unknown currency is its own prefix).
pub fn region(currency: &str) -> &str {
    REGION.iter().find(|(c, _)| *c == currency).map_or(currency, |(_, r)| r)
}

/// The plain name and the two explanations for a release (`describe_event`). Speeches and the
/// Fed's meeting documents keep their own name, which says who speaks or which document it is.
pub fn describe(name: &str, currency: &str) -> Described {
    let region = region(currency);
    for (re, (_, plain, what, why)) in glossary().iter().zip(GLOSSARY.iter()) {
        if re.is_match(name) {
            let label = if matches!(*plain, "Central bank speech" | "Fed meeting details") { name } else { plain };
            return Described { plain_name: format!("{region} {label}"), what_it_is: Some(what), why_it_matters: Some(why) };
        }
    }
    Described { plain_name: format!("{region} {name}"), what_it_is: None, why_it_matters: None }
}

/// Python's `f"{v:g}"`: six significant digits, trailing zeros dropped, exponent form below
/// 1e-4 and from 1e6.
fn fmt_g(v: f64) -> String {
    let sci = format!("{v:.5e}");
    let (mantissa, exp) = sci.split_once('e').expect("exponent");
    let exp: i32 = exp.parse().expect("exponent digits");
    let strip = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() };
    if (-4..6).contains(&exp) {
        strip(&format!("{v:.*}", (5 - exp) as usize))
    } else {
        format!("{}e{}{:02}", strip(mantissa), if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

/// `f"{v:,.3f}"` with the trailing zeros and point dropped.
fn fmt_grouped(v: f64) -> String {
    let fixed = format!("{v:.3}");
    let (sign, digits) = fixed.strip_prefix('-').map_or(("", fixed.as_str()), |d| ("-", d));
    let (int, frac) = digits.split_once('.').expect("three decimals");
    let mut grouped = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    format!("{sign}{grouped}.{frac}").trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A release's number as the old app wrote it: "3.7%", "225K", "$1.234B", "1,234.5".
pub fn fmt_value(v: Option<f64>, unit: &str, multiplier: i32) -> Option<String> {
    let v = v?;
    if unit == "percent" {
        return Some(format!("{}%", fmt_g(v)));
    }
    let suffix = match multiplier {
        1 => "K",
        2 => "M",
        3 => "B",
        4 => "T",
        _ => "",
    };
    let s = format!("{}{suffix}", fmt_grouped(v));
    Some(if unit == "currency" { format!("${s}") } else { s })
}

/// The short label and the sentence comparing the published number with the forecast, or
/// else with the previous release; `None` before it is published.
pub fn result_vs_forecast(e: &CalendarEvent) -> Option<(&'static str, String)> {
    let a = e.actual?;
    let fmt = |v: f64| fmt_value(Some(v), &e.unit, e.multiplier).unwrap_or_default();
    let fa = fmt(a);
    if let Some(f) = e.forecast {
        if (a - f).abs() < 1e-9 {
            return Some(("as expected", format!("came in as expected ({fa})")));
        }
        let label = if a > f { "higher than expected" } else { "lower than expected" };
        return Some((label, format!("came in {label} ({fa} vs {} expected)", fmt(f))));
    }
    if let Some(p) = e.previous {
        let label = if a > p {
            "up from last time"
        } else if a < p {
            "down from last time"
        } else {
            "same as last time"
        };
        return Some((label, format!("came in at {fa}, {label} ({})", fmt(p))));
    }
    Some(("released", format!("came in at {fa}")))
}

/// "US Inflation (consumer prices) came in higher than expected (3.7% vs 3.5% expected)."
pub fn result_text(plain_name: &str, e: &CalendarEvent) -> Option<String> {
    result_vs_forecast(e).map(|(_, sentence)| format!("{plain_name} {sentence}."))
}

/// "Gold rose $12.37 in the next hour" / "Gold was flat over the next hour".
#[cfg_attr(not(test), expect(dead_code, reason = "Phase 7 (All news, Coming up) reads it; delete this line once used"))]
pub fn gold_move(v: Option<f64>, horizon: &str) -> Option<String> {
    let v = v?;
    Some(if v == 0.0 {
        format!("Gold was flat over the next {horizon}")
    } else {
        format!("Gold {} ${:.2} in the next {horizon}", if v > 0.0 { "rose" } else { "fell" }, v.abs())
    })
}

/// Python's `round()` to a whole number: halves go to the even neighbour.
#[cfg_attr(not(test), expect(dead_code, reason = "Phase 7 (All news, Coming up) reads it; delete this line once used"))]
fn round_half_even(x: f64) -> f64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 && r % 2.0 != 0.0 {
        r - x.signum()
    } else {
        r
    }
}

/// `_usual`: what gold usually did in one block of past releases, if there are three or more.
#[cfg_attr(not(test), expect(dead_code, reason = "Phase 7 (All news, Coming up) reads it; delete this line once used"))]
fn usual(d: Option<&Dist>) -> Option<String> {
    let d = d.filter(|d| d.n >= 3)?;
    let ups = round_half_even(d.pct_up * d.n as f64 / 100.0) as usize;
    let caution = if d.n < 6 { format!("; only {} past cases, so this could be chance", d.n) } else { String::new() };
    Some(if d.pct_up >= 65.0 {
        format!("gold usually rose (up {ups} of {} times, typically about ${:.0} within an hour{caution})", d.n, d.median_abs)
    } else if d.pct_up <= 35.0 {
        format!("gold usually fell (down {} of {} times, typically about ${:.0} within an hour{caution})", d.n - ups, d.n, d.median_abs)
    } else {
        format!("gold went either way (no clear pattern in {} past releases)", d.n)
    })
}

/// What `history_sentences` says about an event's past reactions.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(not(test), expect(dead_code, reason = "Phase 7 (All news, Coming up) reads it; delete this line once used"))]
pub struct HistorySentences {
    pub typical_move_1h: Option<f64>,
    pub samples: usize,
    pub summary: String,
    pub if_higher: Option<String>,
    pub if_lower: Option<String>,
}

/// The plain-English summary of an event's past gold reactions (`history_sentences`).
#[cfg_attr(not(test), expect(dead_code, reason = "Phase 7 (All news, Coming up) reads it; delete this line once used"))]
pub fn history_sentences(stats: &EventStats) -> HistorySentences {
    let Some(all) = stats.all.ret_1h else {
        return HistorySentences {
            typical_move_1h: None,
            samples: stats.samples,
            summary: "Not enough history yet to say how gold usually reacts.".into(),
            ..HistorySentences::default()
        };
    };
    HistorySentences {
        typical_move_1h: Some(all.median_abs),
        samples: stats.samples,
        summary: format!(
            "Over the last {} releases, gold typically moved about ${:.0} (up or down) in the hour after this news.",
            all.n, all.median_abs
        ),
        if_higher: usual(stats.beat.ret_1h.as_ref()).map(|s| format!("When it came in higher than expected, {s}.")),
        if_lower: usual(stats.missed.ret_1h.as_ref()).map(|s| format!("When it came in lower than expected, {s}.")),
    }
}

/// The chart's short name (`shortName`): the plain name without its first bracket, and more
/// than 22 characters cut to 20 plus "..".
pub fn short_name(plain_name: &str) -> String {
    static BRACKET: OnceLock<Regex> = OnceLock::new();
    let re = BRACKET.get_or_init(|| Regex::new(r"\s*\(.*\)").expect("bracket pattern"));
    let name = re.replacen(plain_name, 1, "");
    if name.chars().count() > 22 {
        format!("{}..", name.chars().take(20).collect::<String>())
    } else {
        name.into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reactions::{Dist, DistBlock};
    use serde_json::Value;

    fn golden() -> Value {
        serde_json::from_str(include_str!("../tests/fixtures/explain_golden.json")).expect("golden JSON")
    }

    fn opt_str(v: &Value) -> Option<String> {
        v.as_str().map(str::to_string)
    }

    fn event(row: &Value) -> CalendarEvent {
        CalendarEvent {
            value_id: 1,
            event_id: 1,
            time_utc: 0,
            country: "US".into(),
            currency: "USD".into(),
            name: "CPI y/y".into(),
            importance: 3,
            unit: row["unit"].as_str().unwrap().into(),
            multiplier: row["multiplier"].as_i64().unwrap() as i32,
            actual: row["actual"].as_f64(),
            forecast: row["forecast"].as_f64(),
            previous: row["previous"].as_f64(),
        }
    }

    #[test]
    fn plain_names_match_the_old_glossary() {
        for row in golden()["describe"].as_array().unwrap() {
            let d = describe(row["name"].as_str().unwrap(), row["currency"].as_str().unwrap());
            assert_eq!(Some(d.plain_name), opt_str(&row["plain_name"]), "{row}");
            assert_eq!(d.what_it_is.map(str::to_string), opt_str(&row["what_it_is"]), "{row}");
            assert_eq!(d.why_it_matters.map(str::to_string), opt_str(&row["why_it_matters"]), "{row}");
        }
    }

    #[test]
    fn values_format_by_unit_as_the_old_app() {
        for row in golden()["fmt_value"].as_array().unwrap() {
            let got = fmt_value(row["value"].as_f64(), row["unit"].as_str().unwrap(), row["multiplier"].as_i64().unwrap() as i32);
            assert_eq!(got, opt_str(&row["text"]), "{row}");
        }
    }

    #[test]
    fn results_and_reactions_read_as_the_old_app() {
        let plain = describe("CPI y/y", "USD").plain_name;
        for row in golden()["outcomes"].as_array().unwrap() {
            let e = event(row);
            let got = result_vs_forecast(&e);
            assert_eq!(got.as_ref().map(|g| g.0.to_string()), opt_str(&row["label"]), "{row}");
            assert_eq!(got.map(|g| g.1), opt_str(&row["sentence"]), "{row}");
            assert_eq!(result_text(&plain, &e), opt_str(&row["result_text"]), "{row}");
            assert_eq!(gold_move(row["ret_1h"].as_f64(), "hour"), opt_str(&row["gold_reaction_text"]), "{row}");
            assert_eq!(fmt_value(e.actual, &e.unit, e.multiplier), opt_str(&row["actual_text"]), "{row}");
            assert_eq!(fmt_value(e.forecast, &e.unit, e.multiplier), opt_str(&row["forecast_text"]), "{row}");
            assert_eq!(fmt_value(e.previous, &e.unit, e.multiplier), opt_str(&row["previous_text"]), "{row}");
        }
    }

    fn dist(v: &Value) -> Option<Dist> {
        v.as_object().map(|_| Dist {
            n: v["n"].as_u64().unwrap() as usize,
            mean: v["mean"].as_f64().unwrap(),
            median: v["median"].as_f64().unwrap(),
            p10: v["p10"].as_f64().unwrap(),
            p90: v["p90"].as_f64().unwrap(),
            median_abs: v["median_abs"].as_f64().unwrap(),
            pct_up: v["pct_up"].as_f64().unwrap(),
        })
    }

    fn block(v: &Value) -> DistBlock {
        DistBlock { ret_1h: dist(&v["ret_1h"]), ..DistBlock::default() }
    }

    #[test]
    fn history_sentences_match_the_old_app() {
        for row in golden()["history"].as_array().unwrap() {
            let s = &row["stats"];
            let stats = EventStats {
                samples: s["samples"].as_u64().unwrap() as usize,
                all: block(&s["all"]),
                beat: block(&s["beat_forecast"]),
                missed: block(&s["missed_forecast"]),
                in_line: block(&s["in_line"]),
            };
            let want = &row["sentences"];
            let got = history_sentences(&stats);
            assert_eq!(got.typical_move_1h, want["typical_move_1h"].as_f64(), "{row}");
            assert_eq!(got.samples as u64, want["samples"].as_u64().unwrap());
            assert_eq!(Some(got.summary), opt_str(&want["summary"]));
            assert_eq!(got.if_higher, opt_str(&want["if_higher"]), "{row}");
            assert_eq!(got.if_lower, opt_str(&want["if_lower"]), "{row}");
        }
    }

    #[test]
    fn short_names_drop_the_bracket_and_cut_long_ones() {
        // The old chart's `shortName`: the first " (...)" goes, then more than 22 characters
        // keep 20 and gain "..".
        assert_eq!(short_name("US Inflation (consumer prices)"), "US Inflation");
        assert_eq!(short_name("US Jobs report (new jobs added)"), "US Jobs report");
        assert_eq!(short_name("US Weekly unemployment claims"), "US Weekly unemployme..");
        assert_eq!(short_name("Eurozone Interest rate decision"), "Eurozone Interest ra..");
        assert_eq!(short_name("UK Housing market data"), "UK Housing market data");
    }
}
