"""Writes the golden fixture for src/digest.rs from the old web app.

    git archive e0467b1 backend | tar -x -C <scratch>
    python -I tests/fixtures/make_digest_golden.py <scratch>/backend tests/fixtures

The old `backend/goldcore/explain.py` at e0467b1 is loaded as `make_news_golden.py` loads it, and
its `day_digest` runs as it is: its sentences, the key releases, the topics and the mood are the
old code's own. Three things it reads are stood in for, because pandas is not installed here and
may not be (the precedent in `make_news_golden.py`):

- `queries.candles_df` returns `Frame`, a minimal stand-in for the one-day H1 DataFrame that
  supports exactly what `day_digest` does with it (`empty`, `df["col"].iloc[i]`, `.max()`,
  `.min()`, column subtraction, `.abs().idxmax()` returning the first maximum's index,
  `assign`, `loc[idx]`), with pandas' meaning for each.
- `queries.calendar_events` and `queries.headlines` return the sample's rows, filtered and
  ordered as their SQL did (time order; newest first, at most `limit`).
- `time.time()` in the module returns the sample's "now".

numpy is stubbed with `statistics` (only `np.mean` is used, for the mood thresholds).
The sample is generated here with a fixed seed and written into the fixture.
"""
import json
import sys
import types
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from make_news_golden import load_old_explain  # noqa: E402

TZ_MINUTES = 420


class Lcg:
    def __init__(self, seed):
        self.s = seed

    def next(self):
        self.s = (self.s * 6364136223846793005 + 1442695040888963407) % (1 << 64)
        return (self.s >> 11) / float(1 << 53)


class _ILoc:
    def __init__(self, values):
        self.values = values

    def __getitem__(self, i):
        return self.values[i]


class Series:
    def __init__(self, values):
        self.values = list(values)
        self.iloc = _ILoc(self.values)

    def max(self):
        return max(self.values)

    def min(self):
        return min(self.values)

    def __sub__(self, other):
        return Series(a - b for a, b in zip(self.values, other.values))

    def abs(self):
        return Series(abs(v) for v in self.values)

    def idxmax(self):
        best = max(self.values)
        return self.values.index(best)  # the first maximum, as pandas


class _Loc:
    def __init__(self, frame):
        self.frame = frame

    def __getitem__(self, idx):
        return {k: v[idx] for k, v in self.frame.cols.items()}


class Frame:
    def __init__(self, cols):
        self.cols = {k: list(v) for k, v in cols.items()}
        self.loc = _Loc(self)

    @property
    def empty(self):
        return not next(iter(self.cols.values()), [])

    def __getitem__(self, key):
        return Series(self.cols[key])

    def assign(self, **kw):
        cols = dict(self.cols)
        for k, s in kw.items():
            cols[k] = s.values
        return Frame(cols)


def bars(start, count, seed, price, vol):
    rng = Lcg(seed)
    out = []
    for i in range(count):
        o = price
        c = round(o + (rng.next() - 0.5) * vol, 2)
        out.append({"time": start + i * 3600, "open": round(o, 2), "high": round(max(o, c) + rng.next() * vol * 0.3, 2),
                    "low": round(min(o, c) - rng.next() * vol * 0.3, 2), "close": c})
        price = c
    return out


def ev(value_id, event_id, t, name, ccy, imp, unit="percent", mult=0, actual=None, forecast=None, previous=None, ret=None):
    return {"value_id": value_id, "event_id": event_id, "time_utc": t, "country": "", "currency": ccy, "name": name,
            "importance": imp, "unit": unit, "multiplier": mult, "actual": actual, "forecast": forecast,
            "previous": previous, "ret_1h": ret}


def head(t, title, tone, i):
    return {"title": title, "url": f"https://example.invalid/{i}", "time_utc": t, "tone": tone}


def days():
    """Fixed days: each with its local midnight (UTC+7), now, H1 bars, releases, headlines."""
    tz = TZ_MINUTES * 60
    # 2026-12-10 00:00 local = 2026-12-09 17:00 UTC.
    d10 = 1_796_860_800 - tz
    out = []
    # A busy weekday: CPI with a big hour right after it, two releases at one time, a non-US
    # release that counts (big and known) and one that does not, headlines on several topics.
    b = bars(d10, 24, 5, 3760.0, 4.0)
    b[13]["close"] = round(b[13]["open"] + 21.5, 2)
    b[13]["high"] = round(b[13]["close"] + 1.0, 2)
    for k in range(14, 24):
        shift = 21.5
        for f in ("open", "high", "low", "close"):
            b[k][f] = round(b[k][f] + shift, 2)
    t_cpi = d10 + 13 * 3600 - 600
    out.append({
        "name": "busy weekday", "day_start": d10, "now": d10 + 86_400 + 3 * 3600, "h1": b,
        "releases": [
            ev(1, 11, d10 + 2 * 3600, "Caixin Services PMI", "CNY", 2, "none", 0, 52.1, 51.8, 51.5, 0.8),
            ev(2, 12, d10 + 9 * 3600, "ECB Interest Rate Decision", "EUR", 3, "percent", 0, 2.0, 2.0, 2.25, -3.25),
            ev(3, 13, t_cpi, "CPI m/m", "USD", 2, "percent", 0, 0.4, 0.3, 0.2, 18.4),
            ev(4, 14, t_cpi, "CPI y/y", "USD", 3, "percent", 0, 3.1, 2.9, 2.9, 18.4),
            ev(5, 15, t_cpi, "Core CPI m/m", "USD", 3, "percent", 0, 0.3, 0.3, 0.2, None),
            ev(6, 16, d10 + 15 * 3600, "Initial Jobless Claims", "USD", 2, "job", 1, 221.0, None, 218.0, -1.5),
            ev(10, 20, d10 + 15 * 3600, "Unemployment Rate", "USD", 3, "percent", 0, 4.3, 4.2, 4.2, -1.5),
            ev(7, 17, d10 + 20 * 3600, "Fed Chair Powell Speech", "USD", 3, "none", 0, None, None, None, None),
        ],
        "headlines": [head(d10 + 3600 * (i + 1), t, tone, i) for i, (t, tone) in enumerate([
            ("Gold climbs as Fed rate cut bets grow", 0.6), ("Dollar slides after hot CPI print", 0.4),
            ("Oil jumps as Hormuz tensions flare", 0.2), ("Treasury yields fall; bullion firm", 0.5),
            ("Fed's Powell says inflation still too high", -0.3), ("Gold miners rally with silver", 0.4),
            ("Jobless claims rise as economy cools", 0.1), ("Iran warns of strikes; oil and gold up", 0.3),
        ])],
    })
    # A quiet Saturday: a small range, no releases, two headlines.
    d12 = d10 + 2 * 86_400
    out.append({
        "name": "quiet saturday", "day_start": d12, "now": d12 + 30 * 3600, "h1": bars(d12, 24, 6, 3770.0, 0.8),
        "releases": [], "headlines": [head(d12 + 7200, "Gold steady in thin weekend trade", 0.0, 90),
                                      head(d12 + 9000, "Weekend quiet for metals", -0.05, 91)],
    })
    # Today so far: a fall, no headlines, a release with no reaction yet.
    d13 = d10 + 3 * 86_400
    out.append({
        "name": "today so far", "day_start": d13, "now": d13 + 9 * 3600 + 1200, "h1": bars(d13, 9, 7, 3790.0, 3.0),
        "releases": [ev(8, 18, d13 + 8 * 3600 + 1800, "Retail Sales m/m", "USD", 3, "percent", 0, -0.2, 0.3, 0.5, None)],
        "headlines": [],
    })
    # No bars at all, one release: the fallbacks.
    d14 = d10 + 4 * 86_400
    out.append({"name": "no bars", "day_start": d14, "now": d14 + 86_400 * 2, "h1": [], "releases": [
        ev(9, 19, d14 + 3600, "Bank Holiday", "GBP", 2, "none", 0)], "headlines": []})
    # Nothing at all.
    out.append({"name": "empty", "day_start": d14 + 86_400, "now": d14 + 86_400 * 3, "h1": [], "releases": [], "headlines": []})
    return out


def main():
    backend, out_dir = Path(sys.argv[1]), Path(sys.argv[2])
    ex = load_old_explain(backend)
    cases = []
    for day in days():
        ex.time = types.SimpleNamespace(time=lambda d=day: d["now"])
        ex.queries.candles_df = lambda conn, tf, start=None, end=None, limit=None, d=day: Frame({
            k: [b[k] for b in d["h1"] if start <= b["time"] <= end] for k in ("time", "open", "high", "low", "close")})
        ex.queries.calendar_events = lambda conn, start, end, min_importance=1, d=day: [
            dict(e) for e in sorted(d["releases"], key=lambda e: e["time_utc"])
            if start <= e["time_utc"] <= end and e["importance"] >= min_importance]
        ex.queries.headlines = lambda conn, start, end, limit=200, d=day: sorted(
            [dict(h) for h in d["headlines"] if start <= h["time_utc"] <= end], key=lambda h: -h["time_utc"])[:limit]
        out = ex.day_digest(None, day["day_start"], TZ_MINUTES)
        cases.append({"name": day["name"], "out": out})
    (out_dir / "digest_golden.json").write_text(json.dumps({"tz_minutes": TZ_MINUTES, "days": days(), "cases": cases}, indent=1))


if __name__ == "__main__":
    main()
