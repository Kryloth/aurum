"""Significance of verdict onsets vs a random entry on the same side, by a day-block
permutation: shuffle which days the onsets fall on is not possible, so instead compare the
onsets' mean signed forward return with 10,000 same-size random draws of bar entries (same
side, same scale), matched to the onsets' days."""
import sys, random, numpy as np
sys.argv = [sys.argv[0], sys.argv[1]] + sys.argv[2:]
import sim
from collections import defaultdict

def run(db, wave, tide, conf):
    captured = {}
    sim.report = lambda rows, horizons, w, t: captured.update(rows=rows, h=horizons)
    sys.argv = ["sim", db, wave, tide, conf]
    sim.main()
    rows, H = captured["rows"], captured["h"][-1]
    byday = defaultdict(list)
    for r in rows:
        if H in r["fwd"]:
            byday[r["day"]].append(r["fwd"][H])
    rng = random.Random(11)
    print(f"--- {wave}/{tide}, horizon {H} bars, returns in tide-ATR")
    for label, pick in [("A+ 92 BuyDip", lambda r: r["name"] == "BuyDip" and r["score"] == 92),
                        ("A+ 92 SellBounce", lambda r: r["name"] == "SellBounce" and r["score"] == 92),
                        ("all BuyDip", lambda r: r["name"] == "BuyDip"),
                        ("all SellBounce", lambda r: r["name"] == "SellBounce"),
                        ("Squeeze (as sell)", lambda r: r["name"] == "Squeeze"),
                        ("Breakdown (as buy)", lambda r: r["name"] == "Breakdown"),
                        ("AlignedUp", lambda r: r["name"] == "AlignedUp"),
                        ("AlignedDown", lambda r: r["name"] == "AlignedDown")]:
        ons = [r for r in rows if r["onset"] and pick(r) and H in r["fwd"]]
        if len(ons) < 5:
            print(f"  {label:<20} onsets={len(ons)} (too few)"); continue
        side = {"BuyDip": 1, "Breakdown": 1, "AlignedUp": 1}.get(ons[0]["name"], -1)
        obs = np.mean([side * r["fwd"][H] for r in ons])
        sims = []
        for _ in range(10000):
            sims.append(np.mean([side * rng.choice(byday[r["day"]]) for r in ons]))
        sims = np.array(sims)
        p_lo = (sims <= obs).mean(); p_hi = (sims >= obs).mean()
        print(f"  {label:<20} onsets={len(ons):3d} mean={obs:+.3f} random same days={sims.mean():+.3f} excess={obs - sims.mean():+.3f} p(worse)={p_lo:.3f} p(better)={p_hi:.3f}")

for a in [("M1","M15","H1"),("M15","H1","H4"),("H1","H4","D1")]:
    run(sys.argv[1], *a)
