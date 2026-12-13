use crate::db::{CalendarEvent, Database, Headline};
use chrono::DateTime;
use quick_xml::events::Event;
use quick_xml::Reader;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

const RSS_FEEDS: &[(&str, &str)] = &[
    ("FXStreet News", "https://www.fxstreet.com/rss/news"),
    ("FXStreet Analysis", "https://www.fxstreet.com/rss/analysis"),
    ("Investing Metals", "https://www.investing.com/rss/commodities_Metals.rss"),
    ("Mining.com Gold", "https://www.mining.com/commodity/gold/feed/"),
];

const FXSSI_URL: &str = "https://c.fxssi.com/api/current-ratios";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetailSentiment {
    pub long_pct: f64,
    pub short_pct: f64,
    pub brokers: Vec<(String, f64)>,
    pub formed_utc: i64,
    pub source: String,
}

fn keyword_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(?:gold|xau|bullion|precious|fed|fomc|powell|warsh|rate hike|rate cut|inflation|cpi|ppi|pce|payroll|nfp|jobless|dollar|usd|yield|treasur|hormuz|iran|israel|russia|ukraine|sanction|tariff|war|missile|central bank)\b",
        )
        .unwrap()
    })
}

fn bull_res() -> &'static [Regex] {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    RES.get_or_init(|| {
        [
            r"(?i)\brall(?:y|ies|ied|ying)\b",
            r"(?i)\bsurg(?:e|es|ed|ing)\b",
            r"(?i)\bsoar(?:s|ed|ing)?\b",
            r"(?i)\bjump(?:s|ed|ing)?\b",
            r"(?i)\bclimb(?:s|ed|ing)?\b",
            r"(?i)\bgain(?:s|ed|ing)?\b",
            r"(?i)\brebound(?:s|ed|ing)?\b",
            r"(?i)\brecord high\b",
            r"(?i)\bsafe[- ]haven\b",
            r"(?i)\brate cut(?:s)?\b",
            r"(?i)\bdovish\b",
            r"(?i)\bweaker dollar\b",
            r"(?i)\bdollar falls?\b",
            r"(?i)\byields? fall(?:s|ing)?\b",
            r"(?i)\bescalat\w*\b",
            r"(?i)\battack(?:s|ed|ing)?\b",
            r"(?i)\bstrike(?:s|ing)?\b",
        ]
        .iter()
        .map(|p| Regex::new(p).unwrap())
        .collect()
    })
}

fn bear_res() -> &'static [Regex] {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    RES.get_or_init(|| {
        [
            r"(?i)\bfall(?:s|ing)?\b",
            r"(?i)\bdrop(?:s|ped|ping)?\b",
            r"(?i)\bslid(?:e|es|ing)\b",
            r"(?i)\bslump(?:s|ed|ing)?\b",
            r"(?i)\btumbl(?:e|es|ed|ing)\b",
            r"(?i)\bplung(?:e|es|ed|ing)\b",
            r"(?i)\bdeclin(?:e|es|ed|ing)\b",
            r"(?i)\bpressure(?:d|s)?\b",
            r"(?i)\bretreat(?:s|ed|ing)?\b",
            r"(?i)\bhawkish\b",
            r"(?i)\brate hike(?:s)?\b",
            r"(?i)\bstronger dollar\b",
            r"(?i)\bdollar rises?\b",
            r"(?i)\byields? ris(?:e|es|ing)\b",
            r"(?i)\bceasefire\b",
            r"(?i)\bsell-?off\b",
        ]
        .iter()
        .map(|p| Regex::new(p).unwrap())
        .collect()
    })
}

pub fn gold_tone(title: &str) -> f64 {
    let bull = bull_res().iter().filter(|r| r.is_match(title)).count() as f64;
    let bear = bear_res().iter().filter(|r| r.is_match(title)).count() as f64;
    ((bull - bear) / 2.0).clamp(-1.0, 1.0)
}

fn strip_html(s: &str) -> String {
    static TAG: OnceLock<Regex> = OnceLock::new();
    let re = TAG.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    let cleaned = re.replace_all(s, " ");
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_rss_date(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if let Ok(dt) = DateTime::parse_from_rfc2822(s) {
        return Some(dt.timestamp());
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.timestamp());
    }
    None
}

fn parse_rss_items(xml: &str, source: &str) -> Vec<Headline> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut in_item = false;
    let mut tag = String::new();
    let mut title = String::new();
    let mut link = String::new();
    let mut pub_date = String::new();
    let mut desc = String::new();
    let mut out = Vec::new();
    let now = chrono::Utc::now().timestamp();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_lowercase();
                if name == "item" || name == "entry" {
                    in_item = true;
                    title.clear();
                    link.clear();
                    pub_date.clear();
                    desc.clear();
                } else if in_item {
                    tag = name;
                    if tag == "link" {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"href" {
                                if let Ok(v) = attr.unescape_value() {
                                    link = v.into_owned();
                                }
                            }
                        }
                    }
                }
            }
            Ok(Event::Empty(e)) if in_item => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_lowercase();
                if name == "link" && link.is_empty() {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"href" {
                            if let Ok(v) = attr.unescape_value() {
                                link = v.into_owned();
                            }
                        }
                    }
                }
            }
            Ok(Event::Text(e)) if in_item => {
                if let Ok(t) = e.unescape() {
                    match tag.as_str() {
                        "title" => title.push_str(&t),
                        "link" if link.is_empty() => link.push_str(&t),
                        "pubdate" | "published" | "updated" => pub_date.push_str(&t),
                        "description" | "summary" => desc.push_str(&t),
                        _ => {}
                    }
                }
            }
            Ok(Event::CData(e)) if in_item => {
                let t = String::from_utf8_lossy(e.as_ref());
                match tag.as_str() {
                    "title" => title.push_str(&t),
                    "link" if link.is_empty() => link.push_str(&t),
                    "description" | "summary" => desc.push_str(&t),
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_lowercase();
                if name == "item" || name == "entry" {
                    in_item = false;
                    let clean_title = strip_html(&title);
                    let clean_desc = strip_html(&desc);
                    let url = link.trim().to_string();
                    if !clean_title.is_empty()
                        && !url.is_empty()
                        && keyword_re().is_match(&format!("{clean_title} {clean_desc}"))
                    {
                        let domain = url
                            .split("://")
                            .nth(1)
                            .and_then(|rest| rest.split('/').next())
                            .unwrap_or("")
                            .to_string();
                        out.push(Headline {
                            url,
                            time_utc: parse_rss_date(&pub_date).unwrap_or(now),
                            source: source.to_string(),
                            tone: gold_tone(&clean_title),
                            title: clean_title,
                            domain,
                        });
                    }
                }
                tag.clear();
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

pub async fn poll_rss(db: &Database) -> usize {
    let Ok(client) = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Aurum/1.0")
        .timeout(std::time::Duration::from_secs(18))
        .build()
    else {
        return 0;
    };
    let mut rows = Vec::new();
    for &(source, url) in RSS_FEEDS {
        if let Ok(resp) = client.get(url).send().await {
            if resp.status().is_success() {
                if let Ok(text) = resp.text().await {
                    rows.extend(parse_rss_items(&text, source));
                }
            }
        }
    }
    db.insert_headlines(&rows)
}

pub async fn fetch_fxssi_sentiment() -> Option<RetailSentiment> {
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0")
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .ok()?;
    let resp = client.get(FXSSI_URL).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: Value = resp.json().await.ok()?;
    let pairs = body.get("pairs")?.as_object()?;
    let pair = pairs.get("XAUUSD")?.as_object()?;
    let long_pct = pair.get("average")?.as_f64().or_else(|| {
        pair.get("average")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<f64>().ok())
    })?;
    if !long_pct.is_finite() {
        return None;
    }
    let titles: HashMap<String, String> = body
        .get("broker_titles")
        .and_then(|v| v.as_object())
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default();

    let mut brokers = Vec::new();
    for (k, v) in pair {
        if k == "average" {
            continue;
        }
        let val = v
            .as_f64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()));
        if let Some(n) = val.filter(|n| n.is_finite()) {
            let label = titles.get(k).cloned().unwrap_or_else(|| k.clone());
            brokers.push((label, (n * 10.0).round() / 10.0));
        }
    }
    brokers.sort_by(|a, b| b.1.total_cmp(&a.1));
    let long_r = (long_pct * 10.0).round() / 10.0;
    Some(RetailSentiment {
        long_pct: long_r,
        short_pct: ((100.0 - long_r) * 10.0).round() / 10.0,
        brokers,
        formed_utc: body
            .get("formed")
            .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            .unwrap_or(0),
        source: "FXSSI".into(),
    })
}

/// Ingests MT5 calendar JSON (prefers aurum_calendar.json, falls back to gold_calendar.json).
pub fn ingest_mt5_calendar(db: &Database) -> usize {
    let Some(roaming) = dirs::config_dir() else {
        return 0;
    };
    let common = roaming
        .join("MetaQuotes")
        .join("Terminal")
        .join("Common")
        .join("Files");
    let candidates: [PathBuf; 2] = [
        common.join("aurum_calendar.json"),
        common.join("gold_calendar.json"),
    ];
    let Some(path) = candidates.into_iter().find(|p| p.is_file()) else {
        return 0;
    };
    let mtime = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs().to_string())
        .unwrap_or_default();
    let meta_key = format!("cal_mtime_{}", path.file_name().unwrap_or_default().to_string_lossy());
    if !mtime.is_empty() && db.get_meta(&meta_key).as_deref() == Some(mtime.as_str()) {
        return 0;
    }

    let Ok(raw) = std::fs::read(&path) else {
        return 0;
    };
    let text = if raw.len() >= 2 && raw[0] == 0xFF && raw[1] == 0xFE {
        let u16s: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&u16s).unwrap_or_default()
    } else {
        String::from_utf8_lossy(&raw)
            .trim_start_matches('\u{feff}')
            .to_string()
    };

    let Ok(payload) = serde_json::from_str::<Value>(&text) else {
        return 0;
    };
    let offset = payload
        .get("gmt_offset")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let Some(values) = payload.get("values").and_then(|v| v.as_array()) else {
        return 0;
    };

    let mut events = Vec::with_capacity(values.len());
    for v in values {
        let Some(value_id) = v.get("value_id").and_then(|x| x.as_i64()) else {
            continue;
        };
        let Some(event_id) = v.get("event_id").and_then(|x| x.as_i64()) else {
            continue;
        };
        let Some(time_srv) = v.get("time_server").and_then(|x| x.as_i64()) else {
            continue;
        };
        let Some(name) = v.get("name").and_then(|x| x.as_str()) else {
            continue;
        };
        events.push(CalendarEvent {
            value_id,
            event_id,
            time_utc: time_srv - offset,
            country: v
                .get("country")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            currency: v
                .get("currency")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            name: name.to_string(),
            importance: v.get("importance").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
            unit: v
                .get("unit")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .replace("CALENDAR_UNIT_", "")
                .to_lowercase(),
            multiplier: v.get("multiplier").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
            actual: v.get("actual").and_then(|x| x.as_f64()),
            forecast: v.get("forecast").and_then(|x| x.as_f64()),
            previous: v.get("previous").and_then(|x| x.as_f64()),
        });
    }

    let n = db.upsert_calendar(&events);
    if !mtime.is_empty() {
        db.set_meta(&meta_key, &mtime);
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_boundaries_avoid_false_matches() {
        assert_eq!(gold_tone("Dollar holds steady against overall euro moves"), 0.0);
        assert!(gold_tone("Gold rallies sharply on Fed rate cut hopes") > 0.0);
        assert!(gold_tone("Gold plunges on hawkish rate hike") < 0.0);
    }
}
