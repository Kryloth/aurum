"""Writes the golden fixture for src/outlook.rs from the old web app.

    git archive e0467b1 backend | tar -x -C <scratch>
    python -I tests/fixtures/make_outlook_golden.py <scratch>/backend tests/fixtures

The texts: the old `backend/goldcore/explain.py` at e0467b1 is loaded and its `outlook` runs as
it is (with `describe_event` and `_clock` its own), loaded the way `make_news_golden.py` loads it.

The maths: `analytics.estimate_swing_range` needs pandas, which is not installed here and may not
be (the precedent in `make_news_golden.py`). So `estimate_swing_range` below is a line-for-line
transliteration into plain Python, keeping pandas' semantics: `Series.std()` with ddof 1 and
numpy's pairwise sums (`_np_sum`), `quantile` with numpy's linear interpolation (`_quantile`),
`ewm(span, adjust=False)` as pandas' Cython loop computes it, rolling windows with
`min_periods=n` (NaN dropped), the weekend regime by UTC weekday. `market_snapshot`'s price and
trends and `headline_tone` are transliterated the same way. The old `outlook` is handed this
function in place of `analytics.estimate_swing_range`.

The sample (candles, releases with their 1-hour reaction statistics, headline tones) is
generated here with a fixed seed and written into the fixture, so the Rust test reads the same
data.
"""
import json
import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from make_news_golden import _np_sum, _quantile, load_old_explain  # noqa: E402

TZ_MINUTES = 420


class Lcg:
    def __init__(self, seed):
        self.s = seed

    def next(self):
        self.s = (self.s * 6364136223846793005 + 1442695040888963407) % (1 << 64)
        return (self.s >> 11) / float(1 << 53)


def bars(step, end, count, seed, start_price, vol):
    """`count` bars of `step` seconds ending before `end`, oldest first, prices on 0.01."""
    rng = Lcg(seed)
    out, price = [], start_price
    t0 = (end // step) * step - count * step
    for i in range(count):
        o = price
        c = round(o + (rng.next() - 0.5) * vol, 2)
        h = round(max(o, c) + rng.next() * vol * 0.5, 2)
        lo = round(min(o, c) - rng.next() * vol * 0.5, 2)
        out.append({"time": t0 + i * step, "open": round(o, 2), "high": h, "low": lo, "close": c})
        price = c
    return out


# ---------------------------------------------------------------------------------------------
# Transliteration of analytics.py at e0467b1 (pandas is not installed).
# ---------------------------------------------------------------------------------------------

def _std(v):
    n = len(v)
    if n < 2:
        return float("nan")
    mean = _np_sum(v) / n
    return math.sqrt(_np_sum([(mean - x) ** 2 for x in v]) / (n - 1))


def _ewm(values, span):
    alpha = 2.0 / (span + 1.0)
    out, w = [], None
    for x in values:
        if w is None:
            w = x
        elif w != x:  # pandas: "avoid numerical errors on constant series"
            w = ((1.0 - alpha) * w + alpha * x) / ((1.0 - alpha) + alpha)
        out.append(w)
    return out


def _trend(df):
    if len(df) < 60:
        return {}
    closes = [b["close"] for b in df]
    e20, e50 = _ewm(closes, 20), _ewm(closes, 50)
    slope = e20[-1] - e20[-6]
    state = "up" if e20[-1] > e50[-1] and slope > 0 else "down" if e20[-1] < e50[-1] and slope < 0 else "mixed"
    return {"state": state}


def _weekend(ts):
    return ((ts // 86400) + 3) % 7 >= 5


def estimate_swing_range(sample, horizon_hours):
    horizon_hours = max(0.25, min(float(horizon_hours), 72))
    tf = "M5" if horizon_hours <= 6 else "H1"
    step = 300 if tf == "M5" else 3600
    df = sample[tf]
    now = sample["now"]
    if not df or not sample["H1"]:
        return {"error": "Not enough candle data"}
    n = max(1, int(round(horizon_hours * 3600 / step)))
    L = len(df)
    fwd_change = [(i, df[i + n]["close"] - df[i]["close"]) for i in range(L - n)] if L > n else []
    fwd_range = []
    for i in range(L):
        if i + n > L - 1:
            continue  # NaN, dropped
        w = df[i + 1:i + n + 1]
        fwd_range.append((i, max(b["high"] for b in w) - min(b["low"] for b in w)))
    now_we = _weekend(now)
    reg_change = [c for i, c in fwd_change if _weekend(df[i]["time"]) == now_we]
    reg_range = [r for i, r in fwd_range if _weekend(df[i]["time"]) == now_we]
    if len(reg_change) >= 2 and reg_range:
        change, rng = reg_change, reg_range
    else:
        change, rng = [c for _, c in fwd_change], [r for _, r in fwd_range]
    if len(change) < 2 or not rng:
        return {"error": "Not enough candle data"}
    # queries.calendar_events(conn, now, now + int(horizon_hours * 3600), min_importance=2): the
    # sample holds only unpublished releases of importance 2 and up.
    events = [e for e in sample["releases"] if now <= e["time_utc"] <= now + int(horizon_hours * 3600)]
    base_sigma = _std(change)
    if math.isnan(base_sigma):
        base_sigma = 0.0
    sigma_by_time = {}
    event_notes = []
    for e in events:
        d = e["ret_1h"]
        if d and d["n"] >= 3:
            ev_sigma = d["median_abs"] / 0.674
            event_notes.append({"name": e["name"], "currency": e["currency"], "time_utc": e["time_utc"],
                                "importance": e["importance"], "hist_median_abs_1h_move": d["median_abs"]})
        else:
            ev_sigma = base_sigma * 0.5 if e["importance"] >= 3 else 0.0
            event_notes.append({"name": e["name"], "currency": e["currency"], "time_utc": e["time_utc"],
                                "importance": e["importance"], "hist_median_abs_1h_move": None})
        t = int(e["time_utc"])
        sigma_by_time[t] = max(sigma_by_time.get(t, 0.0), ev_sigma)
    extra_var = sum(s ** 2 for s in sigma_by_time.values())
    scale = math.sqrt(1 + extra_var / base_sigma ** 2) if base_sigma > 0 else 1.0
    price = sample["price"]
    cs, rs = sorted(change), sorted(rng)
    q = lambda s, p: round(float(_quantile(s, p)) * scale, 2)
    h1t, h4t = _trend(sample["H1"]), _trend(sample["H4"])
    tones = sample["tones"]
    tone = round(float(_np_sum(tones) / len(tones)), 3) if tones else None
    bias_score = (0.4 * {"up": 1, "down": -1}.get(h1t.get("state"), 0)
                  + 0.4 * {"up": 1, "down": -1}.get(h4t.get("state"), 0)
                  + 0.2 * (tone or 0))
    return {
        "price": price,
        "horizon_hours": horizon_hours,
        "method": (f"Empirical {tf} forward moves over the last 60 days for {n} bars, scaled by x{scale:.2f} for "
                   f"{len(events)} scheduled moderate/high-impact events at {len(sigma_by_time)} release times."),
        "expected_change_band": {"p10": q(cs, 0.1), "p25": q(cs, 0.25), "median": q(cs, 0.5),
                                 "p75": q(cs, 0.75), "p90": q(cs, 0.9)},
        "price_band_80pct": [round(price + q(cs, 0.1), 2), round(price + q(cs, 0.9), 2)],
        "expected_high_low_range": {"median": q(rs, 0.5), "p80": q(rs, 0.8)},
        "event_volatility_multiplier": round(scale, 3),
        "events_in_window": event_notes,
        "directional_bias": {
            "score": round(bias_score, 2),
            "label": "bullish" if bias_score > 0.25 else "bearish" if bias_score < -0.25 else "neutral",
            "components": {"H1_trend": h1t.get("state"), "H4_trend": h4t.get("state"), "headline_tone_24h": tone},
        },
    }


def dist(n, median_abs):
    return {"n": n, "mean": 0.0, "median": 0.0, "p10": 0.0, "p90": 0.0, "median_abs": median_abs, "pct_up": 50.0}


def samples():
    # 2026-12-10 (a Thursday) 10:00 UTC, and 2026-12-12 (a Saturday) 10:00 UTC.
    weekday, saturday = 1_796_896_800, 1_797_069_600
    out = []
    for name, now, h4_drift, tones, releases in [
        ("weekday, releases, rising", weekday, 0.9, [0.4, 0.2, 0.5, 0.1, 0.3], [
            {"time_utc": weekday + 1800, "importance": 3, "name": "CPI y/y", "currency": "USD", "ret_1h": dist(14, 9.5)},
            {"time_utc": weekday + 1800, "importance": 2, "name": "Core CPI m/m", "currency": "USD", "ret_1h": dist(14, 7.25)},
            {"time_utc": weekday + 5400, "importance": 2, "name": "Initial Jobless Claims", "currency": "USD", "ret_1h": dist(2, 3.0)},
            {"time_utc": weekday + 9000, "importance": 3, "name": "ECB Interest Rate Decision", "currency": "EUR", "ret_1h": None},
            {"time_utc": weekday + 30000, "importance": 2, "name": "Retail Sales m/m", "currency": "USD", "ret_1h": dist(9, 4.6)},
        ]),
        ("weekday, quiet, falling, no headlines", weekday, -0.9, [], []),
        ("saturday, quiet, mixed tone", saturday, 0.0, [-0.6, -0.1, 0.05], []),
    ]:
        m5_end = now + 1
        sample = {
            "name": name,
            "now": now,
            "tz_offset_mins": TZ_MINUTES,
            "M5": bars(300, m5_end, 1400, 11 if now == weekday else 12, 3770.0, 2.2),
            "H1": bars(3600, m5_end, 300, 21, 3700.0 - 100 * h4_drift, 6.0),
            "H4": bars(14400, m5_end, 200, 31, 3600.0, 12.0),
            "tones": tones,
            "releases": releases,
        }
        # A steady drift so the trends come out up, down or mixed as named.
        for key, drift in (("H1", h4_drift * 0.6), ("H4", h4_drift * 2.0)):
            for i, b in enumerate(sample[key]):
                for f in ("open", "high", "low", "close"):
                    b[f] = round(b[f] + drift * i, 2)
        sample["price"] = sample["M5"][-1]["close"]
        out.append(sample)
    return out


def main():
    backend, out_dir = Path(sys.argv[1]), Path(sys.argv[2])
    ex = load_old_explain(backend)
    cases = []
    for sample in samples():
        for hours in (1, 4, 12):
            # The old outlook calls analytics.estimate_swing_range(conn, hours); conn carries the sample.
            ex.analytics.estimate_swing_range = lambda conn, h: estimate_swing_range(conn, h)
            out = ex.outlook(sample, hours, TZ_MINUTES)
            out.pop("technical")
            cases.append({"sample": sample["name"], "hours": hours, "out": out})
    (out_dir / "outlook_golden.json").write_text(json.dumps({"samples": samples(), "cases": cases}, separators=(",", ":")))


if __name__ == "__main__":
    main()
