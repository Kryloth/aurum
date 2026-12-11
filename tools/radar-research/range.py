import sqlite3, sys, datetime as dt, numpy as np
from collections import defaultdict
db = sqlite3.connect(sys.argv[1])
b = np.array(db.execute("select time_utc,h,l,c from candles where tf='M15' order by time_utc").fetchall(), float)
t, h, l, c = b.T
def atr(n=14):
    out = np.empty(len(c)); v = h[0]-l[0]
    for i in range(len(c)):
        tr = h[i]-l[i] if i == 0 else max(h[i]-l[i], abs(h[i]-c[i-1]), abs(l[i]-c[i-1]))
        v = tr/n + v*(1-1/n); out[i] = v
    return out
A = atr()
wk = np.array([dt.datetime.fromtimestamp(x, dt.timezone.utc).weekday() < 5 for x in t])
slot = np.array([(int(x) % 86400)//900 for x in t])  # 96 quarter-hour slots
start = 14*96  # learn the clock from the first ~2 weeks before scoring
res = defaultdict(list)
sums = defaultdict(float); cnts = defaultdict(int); allsum = 0.0; alln = 0
for i in range(len(c)-4):
    if wk[i]:
        r = h[i]-l[i]
        if i >= start and i+4 < len(c) and all(t[i+k] == t[i]+900*k for k in range(1,5)) and wk[i+4]:
            base = allsum/alln
            f1 = (sums[slot[(i+1)%len(c)]] / cnts[slot[(i+1)%len(c)]]) / base if cnts[slot[(i+1)%len(c)]] else 1
            nxt = h[i+1]-l[i+1]
            hr_hi = max(h[i+1:i+5]); hr_lo = min(l[i+1:i+5]); nxt_h = hr_hi-hr_lo
            fh = np.mean([(sums[slot[i+k]]/cnts[slot[i+k]])/base if cnts[slot[i+k]] else 1 for k in range(1,5)])
            # ATR's own scale for an hour: fit one constant later; here compare shapes via log error
            res["15m_atr"].append((A[i], nxt)); res["15m_clock"].append((A[i]*f1, nxt))
            # 'clock' adjusts ATR by the next slot vs the current slot's typical range
            fc = (sums[slot[i]]/cnts[slot[i]])/base if cnts[slot[i]] else 1
            res["15m_atr_x_ratio"].append((A[i]*f1/fc, nxt))
            res["1h_clock"].append((A[i]*fh, nxt_h))
            res["15m_clock_only"].append((base*f1, nxt)); res["1h_clock_only"].append((base*fh, nxt_h))
            res["1h_atr"].append((A[i], nxt_h)); res["1h_atr_x_ratio"].append((A[i]*fh/fc, nxt_h))
        sums[slot[i]] += r; cnts[slot[i]] += 1; allsum += r; alln += 1
print("Predicting the next range on weekdays, M15 bars, clock learned only from the past")
for k, v in res.items():
    p, y = np.array(v).T
    k_scale = np.median(y/p)  # one constant, so both forecasts are on their best scale
    err = np.abs(np.log(y/(p*k_scale)))
    within = np.mean((y >= 0.5*p*k_scale) & (y <= 2*p*k_scale))
    print(f"  {k:<16} n={len(y)} corr(log)={np.corrcoef(np.log(p), np.log(y))[0,1]:.3f} median |log err|={np.median(err):.3f} within x2={within:.0%}")
