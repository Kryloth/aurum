//! Trading sessions (C2.17; design "The chart", Sessions): each city's weekday cash hours in
//! its own time zone with daylight saving (`chrono-tz`), as UTC bands; the split of the bands
//! into parts with one constant set of open cities (overlaps); and the "Now" line naming the
//! open sessions and the next close and open.
//!
//! Times are unix seconds (UTC). A city's Saturday and Sunday (in its own zone) have no session.

use chrono::{Datelike, Duration, NaiveDate, TimeZone, Weekday};
use chrono_tz::Tz;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum City {
    Sydney,
    Tokyo,
    London,
    NewYork,
}

impl City {
    pub const ALL: [City; 4] = [City::Sydney, City::Tokyo, City::London, City::NewYork];

    pub fn name(self) -> &'static str {
        match self {
            City::Sydney => "Sydney",
            City::Tokyo => "Tokyo",
            City::London => "London",
            City::NewYork => "New York",
        }
    }

    fn zone(self) -> Tz {
        match self {
            City::Sydney => chrono_tz::Australia::Sydney,
            City::Tokyo => chrono_tz::Asia::Tokyo,
            City::London => chrono_tz::Europe::London,
            City::NewYork => chrono_tz::America::New_York,
        }
    }

    /// Opening and closing hour in the city's own time.
    pub fn hours(self) -> (u32, u32) {
        match self {
            City::Tokyo => (9, 18),
            _ => (8, 17),
        }
    }

    /// Caption row: Sydney and London share row 0, Tokyo and New York row 1 (the two cities on
    /// one row never overlap).
    pub fn row(self) -> usize {
        match self {
            City::Sydney | City::London => 0,
            City::Tokyo | City::NewYork => 1,
        }
    }
}

/// One city's session on one day, in UTC seconds: `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Band {
    pub city: City,
    pub start: i64,
    pub end: i64,
}

/// `city`'s session on its local date `date`, or `None` on its Saturday and Sunday.
///
/// Sydney is anchored to the global forex day open (17:00 New York time the previous NY day,
/// running 9 hours): 22:00–07:00 UTC (05:00–14:00 WIB) during US EST, and 21:00–06:00 UTC
/// (04:00–13:00 WIB) during US EDT. That guarantees Monday's Sydney session never opens an hour
/// before the forex market itself opens, and Mon–Thu hands off cleanly at New York's 17:00 close.
pub fn session_on(city: City, date: NaiveDate) -> Option<Band> {
    if matches!(date.weekday(), Weekday::Sat | Weekday::Sun) {
        return None;
    }
    if city == City::Sydney {
        let ny_day = date - Duration::days(1);
        let start = chrono_tz::America::New_York
            .from_local_datetime(&ny_day.and_hms_opt(17, 0, 0)?)
            .earliest()?
            .timestamp();
        return Some(Band { city, start, end: start + 9 * 3600 });
    }
    let (open, close) = city.hours();
    // No zone here changes its clock between 08:00 and 18:00, so the local hour is unique.
    let at = |h: u32| city.zone().from_local_datetime(&date.and_hms_opt(h, 0, 0)?).earliest().map(|t| t.timestamp());
    Some(Band { city, start: at(open)?, end: at(close)? })
}

/// Every session overlapping `[from, to)`, sorted by start.
pub fn bands(from: i64, to: i64) -> Vec<Band> {
    let mut out = Vec::new();
    if to <= from {
        return out;
    }
    for city in City::ALL {
        let local_date = |t: i64| city.zone().timestamp_opt(t, 0).single().map(|d| d.date_naive());
        let (Some(first), Some(last)) = (local_date(from), local_date(to)) else { continue };
        let mut date = first - Duration::days(1);
        while date <= last + Duration::days(1) {
            if let Some(b) = session_on(city, date).filter(|b| b.start < to && b.end > from) {
                out.push(b);
            }
            date += Duration::days(1);
        }
    }
    out.sort_by_key(|b| (b.start, b.city));
    out
}

/// A stretch of time with one constant set of open cities: one city is a plain session, two
/// or more an overlap. Cities are in caption-row order (Sydney, London, Tokyo, New York).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub start: i64,
    pub end: i64,
    pub cities: Vec<City>,
}

/// Splits `bands` at every start and end into segments; stretches with no session are left
/// out, and neighbouring stretches with the same cities are joined.
pub fn segments(bands: &[Band]) -> Vec<Segment> {
    let mut edges: Vec<i64> = bands.iter().flat_map(|b| [b.start, b.end]).collect();
    edges.sort_unstable();
    edges.dedup();
    let mut out: Vec<Segment> = Vec::new();
    for w in edges.windows(2) {
        let (start, end) = (w[0], w[1]);
        let mut cities: Vec<City> = bands.iter().filter(|b| b.start <= start && end <= b.end).map(|b| b.city).collect();
        if cities.is_empty() {
            continue;
        }
        cities.sort_by_key(|c| (c.row(), *c));
        cities.dedup();
        match out.last_mut() {
            Some(prev) if prev.end == start && prev.cities == cities => prev.end = end,
            _ => out.push(Segment { start, end, cities }),
        }
    }
    out
}

/// How far ahead the "Now" line looks for the next opening (covers a long weekend).
const LOOK_AHEAD_SECS: i64 = 5 * 86_400;

/// The "Now" chip's text (design): the open sessions, the next close among them, and the next
/// opening, in the configured offset (`tz_offset_secs` east of UTC). A time on another local
/// day than `now` carries its weekday ("Mon 04:00").
///
/// "Now Sydney + Tokyo · Sydney closes 13:00 · London opens 15:00"
/// "No session open · Sydney opens Mon 04:00"
pub fn now_text(now: i64, tz_offset_secs: i64) -> String {
    let around = bands(now - 86_400, now + LOOK_AHEAD_SECS);
    let open: Vec<&Band> = around.iter().filter(|b| b.start <= now && now < b.end).collect();
    let mut cities: Vec<City> = open.iter().map(|b| b.city).collect();
    cities.sort();
    let next_close = open.iter().min_by_key(|b| b.end);
    let next_open = around.iter().filter(|b| b.start > now).min_by_key(|b| b.start);

    let local_day = |t: i64| (t + tz_offset_secs).div_euclid(86_400);
    let clock = |t: i64| {
        let local = chrono::DateTime::from_timestamp(t + tz_offset_secs, 0).unwrap_or_default().naive_utc();
        if local_day(t) == local_day(now) {
            local.format("%H:%M").to_string()
        } else {
            local.format("%a %H:%M").to_string()
        }
    };
    let mut parts = vec![if cities.is_empty() {
        "No session open".to_string()
    } else {
        format!("Now {}", cities.iter().map(|c| c.name()).collect::<Vec<_>>().join(" + "))
    }];
    if let Some(b) = next_close {
        parts.push(format!("{} closes {}", b.city.name(), clock(b.end)));
    }
    if let Some(b) = next_open {
        parts.push(format!("{} opens {}", b.city.name(), clock(b.start)));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    /// Unix seconds of a UTC date and hour.
    fn utc(y: i32, m: u32, d: u32, h: u32) -> i64 {
        NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, 0, 0).unwrap().and_utc().timestamp()
    }

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn band(city: City, start: i64, end: i64) -> Band {
        Band { city, start, end }
    }

    #[test]
    fn london_moves_an_hour_earlier_in_utc_when_summer_time_starts() {
        // BST starts on Sunday 29 March 2026.
        assert_eq!(session_on(City::London, day(2026, 3, 27)), Some(band(City::London, utc(2026, 3, 27, 8), utc(2026, 3, 27, 17))));
        assert_eq!(session_on(City::London, day(2026, 3, 30)), Some(band(City::London, utc(2026, 3, 30, 7), utc(2026, 3, 30, 16))));
        // And back on Sunday 25 October.
        assert_eq!(session_on(City::London, day(2026, 10, 26)).map(|b| b.start), Some(utc(2026, 10, 26, 8)));
    }

    #[test]
    fn new_york_moves_an_hour_earlier_in_utc_when_daylight_time_starts() {
        // EDT starts on Sunday 8 March 2026; EST is UTC-5, EDT UTC-4.
        assert_eq!(session_on(City::NewYork, day(2026, 3, 6)), Some(band(City::NewYork, utc(2026, 3, 6, 13), utc(2026, 3, 6, 22))));
        assert_eq!(session_on(City::NewYork, day(2026, 3, 9)), Some(band(City::NewYork, utc(2026, 3, 9, 12), utc(2026, 3, 9, 21))));
        // EST again from Sunday 1 November.
        assert_eq!(session_on(City::NewYork, day(2026, 11, 2)).map(|b| b.start), Some(utc(2026, 11, 2, 13)));
    }

    #[test]
    fn sydney_anchors_to_new_york_5pm_forex_open_across_dst() {
        // US EST (winter, UTC-5): NY 17:00 = 22:00 UTC (05:00 WIB), runs 9h to 07:00 UTC (14:00 WIB).
        assert_eq!(session_on(City::Sydney, day(2026, 12, 14)), Some(band(City::Sydney, utc(2026, 12, 13, 22), utc(2026, 12, 14, 7))));
        assert_eq!(session_on(City::Sydney, day(2026, 3, 6)), Some(band(City::Sydney, utc(2026, 3, 5, 22), utc(2026, 3, 6, 7))));
        // US EDT starts Sunday 8 March 2026: NY 17:00 = 21:00 UTC (04:00 WIB) to 06:00 UTC (13:00 WIB).
        assert_eq!(session_on(City::Sydney, day(2026, 3, 9)), Some(band(City::Sydney, utc(2026, 3, 8, 21), utc(2026, 3, 9, 6))));
        // Back to US EST on Sunday 1 November 2026: Monday 2 Nov opens 22:00 UTC (05:00 WIB).
        assert_eq!(session_on(City::Sydney, day(2026, 11, 2)), Some(band(City::Sydney, utc(2026, 11, 1, 22), utc(2026, 11, 2, 7))));
    }

    #[test]
    fn tokyo_has_no_daylight_saving() {
        for d in [day(2026, 3, 6), day(2026, 3, 9), day(2026, 4, 6), day(2026, 10, 26), day(2026, 11, 2)] {
            let b = session_on(City::Tokyo, d).unwrap();
            assert_eq!((b.start, b.end), (utc(2026, d.month(), d.day(), 0), utc(2026, d.month(), d.day(), 9)), "{d}");
        }
    }

    #[test]
    fn weekends_have_no_session_in_the_city_itself() {
        for city in City::ALL {
            assert_eq!(session_on(city, day(2026, 3, 14)), None, "{city:?} Saturday");
            assert_eq!(session_on(city, day(2026, 3, 15)), None, "{city:?} Sunday");
        }
        // Sydney's Monday opens on Sunday evening UTC, so a Sunday-UTC window holds it.
        let sunday = bands(utc(2026, 3, 15, 0), utc(2026, 3, 16, 0));
        assert_eq!(sunday, vec![band(City::Sydney, utc(2026, 3, 15, 21), utc(2026, 3, 16, 6))]);
    }

    #[test]
    fn a_day_splits_into_single_and_overlap_segments() {
        // Tuesday 10 March 2026: New York is on EDT already, London still on GMT, Sydney on
        // AEDT. Worked by hand in UTC:
        //   Sydney Tue  Mar 9 21:00 - Mar 10 06:00     Tokyo  00:00 - 09:00
        //   London      08:00 - 17:00                  New York 12:00 - 21:00
        //   Sydney Wed  Mar 10 21:00 - Mar 11 06:00
        let b = bands(utc(2026, 3, 10, 0), utc(2026, 3, 11, 0));
        assert_eq!(b.len(), 5, "{b:?}");
        use City::*;
        let seg = |s: i64, e: i64, c: &[City]| Segment { start: s, end: e, cities: c.to_vec() };
        assert_eq!(
            segments(&b),
            vec![
                seg(utc(2026, 3, 9, 21), utc(2026, 3, 10, 0), &[Sydney]),
                seg(utc(2026, 3, 10, 0), utc(2026, 3, 10, 6), &[Sydney, Tokyo]),
                seg(utc(2026, 3, 10, 6), utc(2026, 3, 10, 8), &[Tokyo]),
                seg(utc(2026, 3, 10, 8), utc(2026, 3, 10, 9), &[London, Tokyo]),
                seg(utc(2026, 3, 10, 9), utc(2026, 3, 10, 12), &[London]),
                seg(utc(2026, 3, 10, 12), utc(2026, 3, 10, 17), &[London, NewYork]),
                seg(utc(2026, 3, 10, 17), utc(2026, 3, 10, 21), &[NewYork]),
                seg(utc(2026, 3, 10, 21), utc(2026, 3, 11, 6), &[Sydney]),
            ]
        );
    }

    #[test]
    fn segments_join_neighbours_with_the_same_cities_and_skip_gaps() {
        use City::*;
        let b = [band(London, 0, 10), band(London, 10, 20), band(Tokyo, 30, 40)];
        assert_eq!(
            segments(&b),
            vec![Segment { start: 0, end: 20, cities: vec![London] }, Segment { start: 30, end: 40, cities: vec![Tokyo] }]
        );
        assert_eq!(segments(&[]), vec![]);
    }

    #[test]
    fn the_now_line_names_open_sessions_and_the_next_close_and_open() {
        // 02:00 UTC on Tuesday 10 March 2026, shown at UTC+7: Sydney closes 06:00 UTC (13:00),
        // London opens 08:00 UTC (15:00).
        let plus7 = 7 * 3600;
        assert_eq!(now_text(utc(2026, 3, 10, 2), plus7), "Now Sydney + Tokyo · Sydney closes 13:00 · London opens 15:00");
        // 14:00 UTC: London and New York; London closes 17:00 UTC, Sydney opens 21:00 UTC (the
        // next local day at UTC+7, 04:00 on Wednesday).
        assert_eq!(now_text(utc(2026, 3, 10, 14), plus7), "Now London + New York · London closes Wed 00:00 · Sydney opens Wed 04:00");
        assert_eq!(now_text(utc(2026, 3, 10, 14), 0), "Now London + New York · London closes 17:00 · Sydney opens 21:00");
        // Saturday noon UTC: nothing open until Sydney's Monday (Sunday 21:00 UTC).
        assert_eq!(now_text(utc(2026, 3, 14, 12), plus7), "No session open · Sydney opens Mon 04:00");
    }
}
