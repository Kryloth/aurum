"""Replays Aurum's Setup Radar verdict table on stored XAUUSD bars and measures what happened
after each verdict. Read-only on a snapshot of aurum.db (take one with SQLite's backup API from
a read-only connection; never open the live file for writing).

The table is the one before fix/radar-caution (BuyDip / SellBounce at 92 or 84, with a side),
and `fixed=True` adds fix/radar-reversal's Squeeze / Breakdown split, so both can be measured.
Used for docs/radar-research.md. Needs numpy.

usage: python sim.py snap.db <wave_tf> <tide_tf> <confirm_tf>
  e.g. M1 M15 H1 (the radar as built) or M15 H1 H4 (the same logic one scale up)
"""
import sqlite3, sys, math, random
from collections import defaultdict
import numpy as np

POINT = 0.001  # the broker quotes XAUUSD to 3 decimals; spread is in points
STEP = {"M1": 60, "M5": 300, "M15": 900, "M30": 1800, "H1": 3600, "H4": 14400, "D1": 86400}


def load(db, tf):
    rows = db.execute("select time_utc,o,h,l,c,tick_volume,spread from candles where tf=? order by time_utc", (tf,)).fetchall()
    a = np.array(rows, dtype=float)
    return {k: a[:, i] for i, k in enumerate(["t", "o", "h", "l", "c", "v", "sp"])}


def ema(x, n):
    k = 2.0 / (n + 1)
    out = np.empty_like(x)
    cur = x[0]
    for i, v in enumerate(x):
        cur = v * k + cur * (1 - k) if i else v
        out[i] = cur
    return out


def atr(b, n=14):
    out = np.empty_like(b["c"])
    val = b["h"][0] - b["l"][0]
    out[0] = val
    for i in range(1, len(b["c"])):
        pc = b["c"][i - 1]
        tr = max(b["h"][i] - b["l"][i], abs(b["h"][i] - pc), abs(b["l"][i] - pc))
        val = tr / n + val * (1 - 1 / n)
        out[i] = val
    return out


class Tf:
    """One timeframe's closed-bar EMAs and ATR, read 'live' at any moment with the current
    price as the forming bar's close, as analyze_tf does with live_bid."""

    def __init__(self, b, step):
        self.b, self.step = b, step
        self.e20, self.e50, self.atr = ema(b["c"], 20), ema(b["c"], 50), atr(b)
        self.k20, self.k50 = 2 / 21, 2 / 51

    def read(self, now, price):
        # index of the bar forming at `now` (open <= now < open+step)
        j = int(np.searchsorted(self.b["t"], now, side="right")) - 1
        if j < 60 or now >= self.b["t"][j] + self.step:
            return None  # no forming bar (gap) or not enough history
        e20 = self.e20[j - 1] * (1 - self.k20) + price * self.k20
        e50 = self.e50[j - 1] * (1 - self.k50) + price * self.k50
        a = self.atr[j - 1]
        band = a * 0.08
        d = e20 - e50
        dr = 0 if abs(d) < band else (1 if d > 0 else -1)
        return dr, e20, e50, a


def session_quality(t):
    import datetime as dt
    u = dt.datetime.fromtimestamp(t, dt.timezone.utc)
    if u.weekday() >= 5:
        return "caution"
    h = u.hour
    if 22 <= h < 24:
        return "danger"
    if 6 <= h < 16:
        return "prime"
    if 16 <= h < 22:
        return "caution"
    return "normal"


def verdict(t15, t1, th1, price, fixed=True):
    """(name, side, base score) as build_setup_radar decides it; side +1 buy, -1 sell, 0 none."""
    d15, _, e50_15, _ = t15
    d1 = t1[0]
    h1 = th1[0] if th1 else None
    if d15 == 1 and d1 == -1:
        if fixed and price < e50_15:
            return "Breakdown", 0, 20
        return "BuyDip", 1, 92 if h1 == 1 else 84
    if d15 == -1 and d1 == 1:
        if fixed and price > e50_15:
            return "Squeeze", 0, 20
        return "SellBounce", -1, 92 if h1 == -1 else 84
    if d15 == 1 and d1 == 1:
        return "AlignedUp", 1, 66  # Chasing needs the 1m stretch; folded in here
    if d15 == -1 and d1 == -1:
        return "AlignedDown", -1, 66
    return "Chop", 0, 25


def main():
    db = sqlite3.connect(sys.argv[1])
    wave, tide, conf = sys.argv[2], sys.argv[3], sys.argv[4]
    W = load(db, wave)
    T, C = Tf(load(db, tide), STEP[tide]), Tf(load(db, conf), STEP[conf])
    Wt = Tf(W, STEP[wave])
    n = len(W["c"])
    step = STEP[wave]
    horizons = [1, 3, 5, 15, 30, 60] if wave == "M1" else [1, 2, 4, 8, 16]
    rows = []
    for i in range(60, n):
        now = W["t"][i] + step - 1  # just before the wave bar closes
        p = W["c"][i]
        import datetime as _dt
        if session_quality(now) == "danger" or _dt.datetime.fromtimestamp(now, _dt.timezone.utc).weekday() >= 5:
            continue
        t1 = (0 if abs(Wt.e20[i] - Wt.e50[i]) < Wt.atr[i] * 0.08 else (1 if Wt.e20[i] > Wt.e50[i] else -1), Wt.e20[i], Wt.e50[i], Wt.atr[i])
        t15 = T.read(now, p)
        if not t15:
            continue
        th1 = C.read(now, p)
        name, side, score = verdict(t15, t1, th1, p)
        old, oside, _ = verdict(t15, t1, th1, p, fixed=False)
        a15 = t15[3]
        fwd = {}
        for h in horizons:
            j = i + h
            if j < n and W["t"][j] == W["t"][i] + h * step:
                fwd[h] = (W["c"][j] - p) / a15
        # bracket: +-1 tide-ATR from entry, first touch within the longest horizon
        bracket = {}
        for s in (1, -1):
            cost = W["sp"][i] * POINT
            entry = p + cost if s == 1 else p
            tp, sl = entry + s * a15, entry - s * a15
            res = None
            for j in range(i + 1, min(n, i + 1 + horizons[-1])):
                if W["t"][j] != W["t"][i] + (j - i) * step:
                    break
                hi, lo = W["h"][j], W["l"][j]
                hit_sl = lo <= sl if s == 1 else hi + W["sp"][j] * POINT >= sl
                hit_tp = hi >= tp if s == 1 else lo + W["sp"][j] * POINT <= tp
                if hit_sl:
                    res = -1.0
                    break
                if hit_tp:
                    res = 1.0
                    break
            if res is None:
                j = min(n - 1, i + horizons[-1])
                exitp = W["c"][j] if s == 1 else W["c"][j] + W["sp"][j] * POINT
                res = s * (exitp - entry) / a15
            bracket[s] = res
        rows.append(dict(t=W["t"][i], day=int(W["t"][i] // 86400), name=name, score=score, side=side, old=old, oside=oside,
                         fwd=fwd, br=bracket, sess=session_quality(now), a=a15, sp=W["sp"][i] * POINT,
                         d15=t15[0], above50=p > t15[2], p=p, d1=t1[0]))
    prev = None
    for r in rows:
        r["onset"] = not (prev and prev["name"] == r["name"] and r["t"] - prev["t"] == step)
        prev = r
    report(rows, horizons, wave, tide)


def boot_ci(vals_by_day, f=np.mean, B=2000, seed=7):
    days = list(vals_by_day)
    if len(days) < 2:
        return (float("nan"), float("nan"))
    rng = random.Random(seed)
    stats = []
    for _ in range(B):
        pick = [rng.choice(days) for _ in days]
        v = [x for d in pick for x in vals_by_day[d]]
        if v:
            stats.append(f(np.array(v)))
    return (float(np.percentile(stats, 2.5)), float(np.percentile(stats, 97.5)))


def summarise(label, sel, horizons, sidefn):
    if not sel:
        print(f"{label:<34} n=0")
        return
    out = [f"{label:<34} n={len(sel):5d} days={len(set(r['day'] for r in sel)):2d}"]
    for h in horizons:
        v = [sidefn(r) * r["fwd"][h] for r in sel if h in r["fwd"]]
        if v:
            out.append(f"+{h}:{np.mean(v):+.3f}")
    byday = defaultdict(list)
    for r in sel:
        byday[r["day"]].append(r["br"][sidefn(r)])
    allv = [x for v in byday.values() for x in v]
    lo, hi = boot_ci(byday)
    out.append(f"| bracket R {np.mean(allv):+.3f} [{lo:+.3f},{hi:+.3f}] win {np.mean([x > 0 for x in allv]):.0%}")
    print(" ".join(out))
    ons = [r for r in sel if r.get("onset")]
    if ons and len(ons) < len(sel):
        byd = defaultdict(list)
        for r in ons:
            byd[r["day"]].append(r["br"][sidefn(r)])
        v = [x for vv in byd.values() for x in vv]
        f60 = [sidefn(r) * r["fwd"][horizons[-1]] for r in ons if horizons[-1] in r["fwd"]]
        lo, hi = boot_ci(byd)
        print(f"{'':<36}onsets={len(ons):4d} +{horizons[-1]}:{np.mean(f60) if f60 else float('nan'):+.3f} bracket R {np.mean(v):+.3f} [{lo:+.3f},{hi:+.3f}] win {np.mean([x > 0 for x in v]):.0%}")


def report(rows, horizons, wave, tide):
    print(f"\n=== wave {wave}, tide {tide}: {len(rows)} bars, {len(set(r['day'] for r in rows))} days, "
          f"{rows[0]['t']:.0f}..{rows[-1]['t']:.0f}; returns in tide-ATR units, signed by the side tested ===")
    print("Baselines (every bar):")
    summarise("  all bars, as a BUY", rows, horizons, lambda r: 1)
    summarise("  all bars, as a SELL", rows, horizons, lambda r: -1)
    print("Verdicts, tested on their own favoured side:")
    for name in ["BuyDip", "SellBounce", "AlignedUp", "AlignedDown"]:
        sel = [r for r in rows if r["name"] == name]
        summarise(f"  {name}", sel, horizons, lambda r: r["side"])
    print("The fix's warnings, tested on the side the OLD radar favoured:")
    for name in ["Squeeze", "Breakdown"]:
        sel = [r for r in rows if r["name"] == name]
        summarise(f"  {name} (old {('SellBounce' if name=='Squeeze' else 'BuyDip')})", sel, horizons, lambda r: r["oside"])
    print("A+ only with the H1 agreeing (score 92):")
    for name, s in [("BuyDip", 1), ("SellBounce", -1)]:
        sel = [r for r in rows if r["name"] == name and r["score"] == 92]
        summarise(f"  {name}", sel, horizons, lambda r: r["side"])
    print("Aligned verdicts split by price vs the tide EMA50:")
    for name, s in [("AlignedUp", 1), ("AlignedDown", -1)]:
        for lab, cond in [("price on trend side", lambda r, s=s: r["above50"] == (s == 1)), ("price past EMA50", lambda r, s=s: r["above50"] != (s == 1))]:
            sel = [r for r in rows if r["name"] == name and cond(r)]
            summarise(f"  {name}, {lab}", sel, horizons, lambda r: r["side"])
    print("By session (all side verdicts pooled, own side):")
    for sq in ["prime", "normal", "caution"]:
        sel = [r for r in rows if r["side"] != 0 and r["sess"] == sq]
        summarise(f"  {sq}", sel, horizons, lambda r: r["side"])
    print("Plain tide trend (tide EMA20 vs EMA50 only), on its side:")
    summarise("  tide up -> buy", [r for r in rows if r["d15"] == 1], horizons, lambda r: 1)
    summarise("  tide down -> sell", [r for r in rows if r["d15"] == -1], horizons, lambda r: -1)
    print("Wave direction only (lower-timeframe EMA20 vs EMA50), on its side:")
    summarise("  wave up -> buy", [r for r in rows if r["d1"] == 1], horizons, lambda r: 1)
    summarise("  wave down -> sell", [r for r in rows if r["d1"] == -1], horizons, lambda r: -1)
    print("Price vs tide EMA50 only:")
    summarise("  above -> buy", [r for r in rows if r["above50"]], horizons, lambda r: 1)
    summarise("  below -> sell", [r for r in rows if not r["above50"]], horizons, lambda r: -1)
    print("Cost: mean spread / tide-ATR =", round(float(np.mean([r["sp"] / r["a"] for r in rows])), 3))


if __name__ == "__main__":
    main()
