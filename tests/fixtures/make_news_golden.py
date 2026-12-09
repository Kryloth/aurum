"""Writes the golden fixtures for src/explain.rs and src/reactions.rs from the old web app.

    git archive e0467b1 backend | tar -x -C <scratch>
    python -I tests/fixtures/make_news_golden.py <scratch>/backend tests/fixtures

Explain (`explain_golden.json`): the old `backend/goldcore/explain.py` at e0467b1 is loaded and
run as it is. It imports numpy and its sibling modules `analytics` and `queries`; the functions
used here (describe_event, fmt_value, result_vs_forecast, enrich_event, history_sentences) touch
none of them, so they are stubbed and nothing else is changed.

Reactions (`reactions_golden.json`): the old `analytics.compute_event_reactions`,
`event_reaction_stats` and `_dist` need numpy and pandas, which are not installed here (and the
rules forbid installing them). So this file carries a line-for-line transliteration of those three
into plain Python (`_Series`, `compute_reactions`, `stats`, `_dist` below), keeping pandas'
semantics: NaN skipped, sums as numpy adds them (`_np_sum`), `quantile` with numpy's linear
interpolation (`_lerp`) for p10/p90, `median` as the mean of the middle two, `std(ddof=0)`,
comparisons with NaN false. The input candles and events are generated here (fixed seed) and
written into the fixture, so the Rust test reads the same data.
"""
import bisect
import importlib.util
import json
import math
import statistics
import sys
import types
from pathlib import Path


def load_old_explain(backend: Path):
    numpy = types.ModuleType("numpy")
    numpy.mean = statistics.fmean
    sys.modules["numpy"] = numpy
    pkg = types.ModuleType("goldcore")
    pkg.__path__ = [str(backend / "goldcore")]
    sys.modules["goldcore"] = pkg
    for name in ("analytics", "queries"):
        stub = types.ModuleType(f"goldcore.{name}")
        sys.modules[f"goldcore.{name}"] = stub
        setattr(pkg, name, stub)
    spec = importlib.util.spec_from_file_location("goldcore.explain", backend / "goldcore" / "explain.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules["goldcore.explain"] = module
    spec.loader.exec_module(module)
    return module


# Names: every glossary rule at least once, the two kept-as-is kinds (speeches, Fed documents),
# names no rule matches, and each region (plus one the old code does not know).
NAMES = [
    ("Fed Interest Rate Decision", "USD"), ("ECB Interest Rate Decision", "EUR"), ("FOMC Statement", "USD"),
    ("BoE Rate Statement", "GBP"), ("FOMC Press Conference", "USD"), ("FOMC Minutes", "USD"),
    ("Beige Book", "USD"), ("Fed Chair Powell Speech", "USD"), ("ECB President Lagarde Speech", "EUR"),
    ("BoJ Governor Ueda Speech", "JPY"), ("Fed Member Testimony", "USD"), ("Nonfarm Payrolls", "USD"),
    ("Private Nonfarm Payrolls", "USD"), ("ADP Nonfarm Employment Change", "USD"), ("Unemployment Rate", "USD"),
    ("Unemployment Rate", "EUR"), ("Initial Jobless Claims", "USD"), ("JOLTS Job Openings", "USD"),
    ("Average Hourly Earnings m/m", "USD"), ("Employment Cost Index q/q", "USD"), ("Unit Labor Costs q/q", "USD"),
    ("Core PCE Price Index m/m", "USD"), ("PCE Price Index y/y", "USD"), ("CPI y/y", "USD"), ("Core CPI m/m", "USD"),
    ("Consumer Price Index (CPI) y/y", "JPY"), ("HICP y/y", "EUR"), ("CPI m/m", "CNY"), ("PPI m/m", "USD"),
    ("Producer Price Index y/y", "CNY"), ("Michigan Inflation Expectations", "USD"), ("Retail Sales m/m", "USD"),
    ("Retail Control m/m", "USD"), ("GDP q/q", "USD"), ("GDP y/y", "GBP"), ("ISM Manufacturing PMI", "USD"),
    ("Caixin Services PMI", "CNY"), ("Chicago Business Barometer", "USD"), ("NY Empire State Manufacturing Index", "USD"),
    ("Philadelphia Fed Manufacturing Index", "USD"), ("Michigan Consumer Sentiment", "USD"),
    ("CB Consumer Confidence", "USD"), ("Consumer Expectations", "EUR"), ("Industrial Production m/m", "JPY"),
    ("Factory Orders m/m", "USD"), ("Durable Goods Orders m/m", "USD"), ("Existing Home Sales", "USD"),
    ("Housing Starts", "USD"), ("Building Permits", "USD"), ("HPI m/m", "GBP"), ("Construction Spending m/m", "USD"),
    ("EIA Crude Oil Inventories", "USD"), ("Baker Hughes US Oil Rig Count", "USD"), ("Trade Balance", "CNY"),
    ("Current Account", "EUR"), ("Exports y/y", "CNY"), ("Imports y/y", "CNY"), ("10-Year Note Auction", "USD"),
    ("CFTC Gold Non-Commercial Net Positions", "USD"), ("BoJ Outlook Report", "JPY"), ("Bank Holiday", "GBP"),
    ("Tankan Large Manufacturers Index", "JPY"), ("SNB Interest Rate Decision", "CHF"),
    ("Retail sales y/y", "USD"), ("FOMC Economic Projections", "USD"),
]

# fmt_value: (value, unit, multiplier). Units are the MT5 calendar's, lower case without the
# CALENDAR_UNIT_ prefix, as Aurum stores them.
VALUES = [
    (3.7, "percent", 0), (0.3, "percent", 0), (-0.1, "percent", 0), (0.25, "percent", 0), (3.0, "percent", 0),
    (100000.0, "percent", 0), (1234567.0, "percent", 0), (0.0001, "percent", 0), (12.345678, "percent", 0),
    (-0.0, "percent", 0), (225.0, "job", 1), (221.5, "job", 1), (1.234, "currency", 3), (-92.4, "currency", 3),
    (12345.6789, "currency", 0), (0.5, "currency", 2), (7.0, "currency", 4), (1234.5, "none", 0),
    (2.0005, "none", 0), (3.14159, "", 0), (50.1, "", 1), (None, "percent", 0), (0.0, "none", 0),
    (999999.9996, "none", 0), (5.0, "rig", 0), (1.23456789, "usd", 2),
]

# result_vs_forecast and enrich_event: (actual, forecast, previous, unit, multiplier, ret_1h).
OUTCOMES = [
    (3.7, 3.5, 3.4, "percent", 0, 12.37), (3.3, 3.5, 3.4, "percent", 0, -8.5), (3.5, 3.5, 3.4, "percent", 0, 0.0),
    (3.5, 3.5 + 1e-12, 3.4, "percent", 0, None), (225.0, None, 221.0, "job", 1, 4.004),
    (218.0, None, 221.0, "job", 1, -0.005), (221.0, None, 221.0, "job", 1, 1.0), (1.2, None, None, "currency", 3, None),
    (None, 3.5, 3.4, "percent", 0, None), (-92.4, -95.3, None, "currency", 3, 2.5), (0.0, 0.1, -0.1, "percent", 0, -0.0),
]

# history_sentences: hand-made stats blocks (n, pct_up, median_abs) covering every branch.
def dist(n, pct_up, median_abs):
    return {"n": n, "mean": 0.0, "median": 0.0, "p10": 0.0, "p90": 0.0, "median_abs": median_abs, "pct_up": pct_up}


HISTORIES = [
    {"samples": 0, "all": {"ret_1h": None}},
    {"samples": 12, "all": {"ret_1h": dist(12, 50.0, 2.5)}},
    {"samples": 12, "all": {"ret_1h": dist(12, 50.0, 3.5)}, "beat_forecast": {"ret_1h": dist(5, 80.0, 12.5)},
     "missed_forecast": {"ret_1h": dist(7, 28.6, 9.49)}},
    {"samples": 20, "all": {"ret_1h": dist(20, 55.0, 14.0)}, "beat_forecast": {"ret_1h": dist(9, 22.2, 11.0)},
     "missed_forecast": {"ret_1h": dist(8, 50.0, 6.0)}},
    {"samples": 9, "all": {"ret_1h": dist(9, 66.7, 0.5)}, "beat_forecast": {"ret_1h": dist(2, 100.0, 4.0)},
     "missed_forecast": {"ret_1h": dist(3, 66.7, 1.5)}},
    {"samples": 30, "all": {"ret_1h": dist(30, 35.0, 22.75)}, "beat_forecast": {"ret_1h": dist(6, 65.0, 7.0)},
     "missed_forecast": {"ret_1h": dist(6, 35.0, 8.0)}, "in_line": {"ret_1h": dist(4, 50.0, 1.0)}},
]


def explain_golden(ex) -> dict:
    out = {"describe": [], "fmt_value": [], "outcomes": [], "history": []}
    for name, ccy in NAMES:
        d = ex.describe_event(name, ccy)
        out["describe"].append({"name": name, "currency": ccy, **d})
    for v, unit, mult in VALUES:
        out["fmt_value"].append({"value": v, "unit": unit, "multiplier": mult, "text": ex.fmt_value(v, unit, mult)})
    for a, f, p, unit, mult, ret in OUTCOMES:
        e = {"name": "CPI y/y", "currency": "USD", "actual": a, "forecast": f, "previous": p, "unit": unit,
             "multiplier": mult, "ret_1h": ret}
        label, sentence = ex.result_vs_forecast(e)
        enriched = ex.enrich_event(dict(e))
        out["outcomes"].append({
            "actual": a, "forecast": f, "previous": p, "unit": unit, "multiplier": mult, "ret_1h": ret,
            "label": label, "sentence": sentence, "result_text": enriched["result_text"],
            "gold_reaction_text": enriched["gold_reaction_text"], "actual_text": enriched["actual_text"],
            "forecast_text": enriched["forecast_text"], "previous_text": enriched["previous_text"],
        })
    for stats in HISTORIES:
        out["history"].append({"stats": stats, "sentences": ex.history_sentences(stats)})
    return out


# ---------------------------------------------------------------------------------------------
# Reactions: transliteration of analytics.py at e0467b1 (numpy/pandas are not installed).
# ---------------------------------------------------------------------------------------------

HORIZONS = {"ret_5m": 300, "ret_15m": 900, "ret_1h": 3600, "ret_4h": 14400}
NAN = float("nan")


def isnan(x):
    return x is None or (isinstance(x, float) and math.isnan(x))


class _Series:
    def __init__(self, bars, step):
        self.step = step
        self.t = [b[0] for b in bars]
        self.h = [b[2] for b in bars]
        self.l = [b[3] for b in bars]
        self.c = [b[4] for b in bars]

    def covers(self, start, end):
        return len(self.t) > 0 and self.t[0] <= start - self.step and self.t[-1] + self.step >= end

    def close_at(self, ts):
        i = bisect.bisect_right(self.t, ts - self.step) - 1  # np.searchsorted(side="right") - 1
        return float(self.c[i]) if i >= 0 else None

    def range_between(self, start, end):
        a = bisect.bisect_left(self.t, start)
        b = bisect.bisect_left(self.t, end)
        if b <= a:
            return None
        return float(max(self.h[a:b]) - min(self.l[a:b]))


def compute_reactions(m1_bars, m5_bars, events, now):
    m1, m5 = _Series(m1_bars, 60), _Series(m5_bars, 300)
    events = sorted([e for e in events if e["time_utc"] <= now], key=lambda e: e["time_utc"])
    if not events or not len(m5.t):
        return []
    for e in events:
        a = NAN if e["actual"] is None else e["actual"]
        if e["forecast"] is not None:
            e["surprise"] = a - e["forecast"]
        else:
            e["surprise"] = a - (NAN if e["previous"] is None else e["previous"])
    # groupby(event_id).transform(lambda s: s.std(ddof=0) if s.notna().sum() >= 4 else nan)
    by_id = {}
    for e in events:
        by_id.setdefault(e["event_id"], []).append(e["surprise"])
    std = {}
    for k, vals in by_id.items():
        v = [x for x in vals if not isnan(x)]
        if len(v) >= 4:
            mean = _np_sum(v) / len(v)
            std[k] = math.sqrt(_np_sum((x - mean) ** 2 for x in v) / len(v))
        else:
            std[k] = NAN
    rows = []
    for ev in events:
        s = std[ev["event_id"]]
        z = ev["surprise"] / s if (not isnan(s) and s > 0) else NAN
        t = int(ev["time_utc"])
        series = m1 if m1.covers(t, t + 300) else m5 if m5.covers(t, t + 300) else None
        if series is None:
            continue
        base = series.close_at(t)
        if base is None:
            continue
        rets = {}
        for key, secs in HORIZONS.items():
            if t + secs > now or (series is m5 and secs < 300):
                rets[key] = None
                continue
            p = series.close_at(t + secs)
            rets[key] = None if p is None else round(p - base, 3)
        rng = series.range_between(t, t + 3600) if t + 3600 <= now else None
        rows.append({
            "value_id": ev["value_id"], "event_id": ev["event_id"], "time_utc": t,
            "surprise": None if isnan(ev["surprise"]) else float(ev["surprise"]),
            "surprise_z": None if isnan(z) else round(float(z), 3),
            "base_price": base, **rets, "range_1h": None if rng is None else round(rng, 3),
        })
    return rows


def _np_sum(xs):
    """numpy's pairwise summation (`pairwise_sum`), which pandas' mean and std use. Python's own
    `sum` of floats is compensated since 3.12 and can differ in the last bit."""
    xs = list(xs)
    n = len(xs)
    if n < 8:
        res = 0.0
        for x in xs:
            res += x
        return res
    if n <= 128:
        r = xs[:8]
        i = 8
        while i < n - (n % 8):
            for j in range(8):
                r[j] += xs[i + j]
            i += 8
        res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]))
        while i < n:
            res += xs[i]
            i += 1
        return res
    n2 = n // 2
    n2 -= n2 % 8
    return _np_sum(xs[:n2]) + _np_sum(xs[n2:])


def _lerp(a, b, t):
    # numpy's _lerp, which numpy.quantile (and so pandas) uses for "linear".
    diff = b - a
    return b - diff * (1 - t) if t >= 0.5 else a + diff * t


def _quantile(sorted_v, p):
    idx = (len(sorted_v) - 1) * p
    lo = math.floor(idx)
    hi = min(lo + 1, len(sorted_v) - 1)
    return _lerp(sorted_v[lo], sorted_v[hi], idx - lo)


def _median(sorted_v):
    # pandas' Series.median(): the middle value, or the mean of the middle two.
    m = len(sorted_v) // 2
    return sorted_v[m] if len(sorted_v) % 2 else (sorted_v[m - 1] + sorted_v[m]) / 2


def _dist(values):
    v = [x for x in values if not isnan(x)]
    if not v:
        return None
    s = sorted(v)
    a = sorted(abs(x) for x in v)
    return {
        "n": len(v),
        "mean": round(float(_np_sum(v) / len(v)), 2),
        "median": round(float(_median(s)), 2),
        "p10": round(float(_quantile(s, 0.1)), 2),
        "p90": round(float(_quantile(s, 0.9)), 2),
        "median_abs": round(float(_median(a)), 2),
        "pct_up": round(float(sum(1 for x in v if x > 0) / len(v) * 100), 1),
    }


def stats(events, rows, event_id):
    """event_reaction_stats(conn, event_id) without the event info and `recent`."""
    by_value = {e["value_id"]: e for e in events}
    df = sorted([(by_value[r["value_id"]], r) for r in rows if r["event_id"] == event_id],
                key=lambda er: er[0]["time_utc"])

    def block(sub):
        return {k: _dist([r[k] for _, r in sub]) for k in (*HORIZONS, "range_1h")}

    out = {"samples": len(df), "all": block(df)}
    if not df:
        return out
    has_fc = [(e, r) for e, r in df if e["forecast"] is not None]
    sur = lambda r: NAN if r["surprise"] is None else r["surprise"]
    out["beat_forecast"] = block([(e, r) for e, r in has_fc if sur(r) > 0])
    out["missed_forecast"] = block([(e, r) for e, r in has_fc if sur(r) < 0])
    out["in_line"] = block([(e, r) for e, r in has_fc if sur(r) == 0])
    return out


class Lcg:
    def __init__(self, seed):
        self.s = seed

    def next(self):
        self.s = (self.s * 6364136223846793005 + 1442695040888963407) % (1 << 64)
        return (self.s >> 11) / float(1 << 53)


def series(step, start, count, seed, gap=None):
    """Bars every `step` from `start`; `gap` = (from, to) leaves out bars opening in it."""
    rng, price, bars = Lcg(seed), 3700.0, []
    for i in range(count):
        t = start + i * step
        o = price
        c = round(o + (rng.next() - 0.5) * 2.4 * math.sqrt(step / 60), 2)
        h = round(max(o, c) + rng.next() * 0.8, 2)
        lo = round(min(o, c) - rng.next() * 0.8, 2)
        price = c
        if gap and gap[0] <= t < gap[1]:
            continue
        bars.append([t, o, h, lo, c])
    return bars


def reactions_golden():
    now = 1_796_800_000 // 300 * 300  # 2026-12-09 07:05 UTC
    m5_start = now - 3 * 86400
    m1_start = now - 12 * 3600
    m5 = series(300, m5_start, 3 * 288 + 1, 5)
    # A two-hour hole in M1, so an event just after it reads its base from before the hole.
    m1 = series(60, m1_start, 12 * 60 + 1, 1, gap=(now - 8 * 3600, now - 6 * 3600))
    q = lambda k: now - k * 900  # quarter hours before now
    ev = lambda vid, eid, t, a, f, p, imp=3: {"value_id": vid, "event_id": eid, "time_utc": t, "actual": a,
                                               "forecast": f, "previous": p, "importance": imp}
    events = [
        # Event 10: five releases (z-scores need four surprises), beats and misses, on M5 then M1.
        ev(1, 10, q(270), 3.7, 3.5, 3.4), ev(2, 10, q(200), 3.3, 3.5, 3.7), ev(3, 10, q(130), 3.5, 3.5, 3.3),
        ev(4, 10, q(40), 3.9, 3.6, 3.5), ev(5, 10, q(20), 3.2, 3.6, 3.9),
        # Event 20: no forecast, so surprise against previous; never beat or missed.
        ev(6, 20, q(250), 225.0, None, 221.0, 2), ev(7, 20, q(150), 218.0, None, 225.0, 2),
        ev(8, 20, q(30), 221.0, None, 218.0, 2), ev(9, 20, q(10), 230.0, None, 221.0, 2),
        # Event 30: in line twice, one with no actual (a speech), one with nothing at all.
        ev(10, 30, q(100), 2.0, 2.0, 2.0), ev(11, 30, q(60), 2.0, 2.0, 2.25), ev(12, 30, q(50), None, 2.0, 2.0),
        ev(13, 30, q(45), None, None, None),
        # Inside the M1 hole (base from before it), just after it, and right at its edge.
        ev(14, 40, now - 7 * 3600, 1.0, 0.5, 0.2), ev(15, 40, now - 6 * 3600, 0.1, 0.5, 1.0),
        ev(16, 40, now - 6 * 3600 + 60, 0.4, 0.5, 0.1), ev(17, 40, now - 8 * 3600 - 60, 0.6, 0.5, 0.4),
        # Recent: only some horizons have passed; and one 2 minutes ago (nothing yet).
        ev(18, 10, now - 1800, 3.6, 3.6, 3.2), ev(19, 10, now - 120, 3.1, 3.6, 3.6),
        # Before the M5 history (no reaction), on its first bar, and in the future (left out).
        ev(20, 50, m5_start - 3600, 1.0, 0.0, 0.0), ev(21, 50, m5_start + 300, 1.0, 0.0, 0.0),
        ev(22, 50, m5_start + 600, -1.0, 0.0, 0.0), ev(23, 10, now + 900, None, 3.5, 3.1),
    ]
    rows = compute_reactions(m1, m5, [dict(e) for e in events], now)
    return {
        "now": now, "m1": m1, "m5": m5, "events": events, "reactions": rows,
        "stats": {str(eid): stats(events, rows, eid) for eid in (10, 20, 30, 40, 50, 99)},
    }


def main():
    backend, out_dir = Path(sys.argv[1]), Path(sys.argv[2])
    ex = load_old_explain(backend)
    (out_dir / "explain_golden.json").write_text(json.dumps(explain_golden(ex), indent=1) + "\n", encoding="utf-8")
    (out_dir / "reactions_golden.json").write_text(json.dumps(reactions_golden()) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
