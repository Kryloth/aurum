import sqlite3, sys, datetime as dt, numpy as np
from collections import defaultdict
db = sqlite3.connect(sys.argv[1])
def bars(tf):
    r = db.execute("select time_utc,o,h,l,c from candles where tf=? order by time_utc", (tf,)).fetchall()
    return np.array(r, float)
wk = lambda t: dt.datetime.fromtimestamp(t, dt.timezone.utc).weekday() < 5
print("Lag-1 autocorrelation of weekday returns (consecutive bars only), and variance ratio VR(4):")
for tf, step in [("M1",60),("M5",300),("M15",900),("H1",3600),("H4",14400)]:
    b = bars(tf); t, c = b[:,0], b[:,4]
    r = np.diff(np.log(c)); ok = (np.diff(t) == step) & np.array([wk(x) for x in t[1:]])
    x = r[ok]
    pairs = [(r[i-1], r[i]) for i in range(1, len(r)) if ok[i] and ok[i-1]]
    a = np.array(pairs); rho = np.corrcoef(a[:,0], a[:,1])[0,1]
    q = 4; s = np.array([r[i:i+q].sum() for i in range(0, len(r)-q) if ok[i:i+q].all()])
    vr = s.var() / (q * x.var())
    print(f"  {tf:<4} n={len(x):6d} rho1={rho:+.3f} (+-{2/np.sqrt(len(pairs)):.3f})  VR(4)={vr:.2f}")
print("H1 weekday returns by UTC hour (7 months): mean $ move, mean |move| $, share up")
b = bars("H1"); byh = defaultdict(list)
for t, o, h, l, c in b:
    if wk(t): byh[dt.datetime.fromtimestamp(t, dt.timezone.utc).hour].append(c - o)
for hr in sorted(byh):
    v = np.array(byh[hr]); se = v.std() / np.sqrt(len(v))
    flag = " *" if abs(v.mean()) > 2 * se else ""
    print(f"  {hr:02d} n={len(v):3d} mean={v.mean():+6.2f} (se {se:4.2f}){flag:<2} |move|={np.abs(v).mean():5.2f} up={np.mean(v>0):.0%}")
asia = [x for hr in range(0, 7) for x in byh[hr]]; west = [x for hr in range(7, 21) for x in byh[hr]]
print(f"  Asia 00-07 UTC sum/day {np.sum(asia)/ (len(asia)/7):+.2f}  West 07-21 UTC sum/day {np.sum(west)/(len(west)/14):+.2f}")
print("High-impact USD events: M5 range around the release vs the same clock time on other weekdays")
ev = db.execute("select time_utc,name from calendar_events where currency='USD' and importance>=3").fetchall()
m5 = bars("M5"); idx = {int(t): i for i, t in enumerate(m5[:,0])}
rng = lambda i: m5[i,2] - m5[i,3]
ratios = defaultdict(list)
for t, name in ev:
    t = int(t) - int(t) % 300
    if t not in idx: continue
    i = idx[t]
    same = [idx[t - d*86400] for d in range(1, 15) if (t - d*86400) in idx and wk(t - d*86400)]
    base = np.mean([rng(j) for j in same]) if same else None
    if not base: continue
    for k, lab in [(-3,"15m before"),(0,"release bar"),(1,"+5m"),(3,"+15m"),(6,"+30m")]:
        if i+k < len(m5) and (i+k-0) >= 0:
            bb = np.mean([rng(j+k) for j in same if 0 <= j+k < len(m5)])
            ratios[lab].append(rng(i+k) / bb)
for lab in ["15m before","release bar","+5m","+15m","+30m"]:
    v = np.array(ratios[lab]); print(f"  {lab:<12} n={len(v):3d} median range x{np.median(v):.2f}  mean x{v.mean():.2f}")
