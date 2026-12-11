# Setup Radar: what the evidence says

Research for Mulla, 2026-12-11, by Eurielle. The question: how should the Setup Radar read
the market, from first principles, and is its current logic (and the `fix/radar-reversal`
change) supported by evidence? Two sources: the published research, and Aurum's own stored
XAUUSD bars, replayed through the radar's exact rules.

## The answer first

1. **The radar's directional calls show no edge in Aurum's own data, and at minute scale they
   did worse than random.** Over the last 5 weekdays, every sided verdict at the 1m/15m scale
   underperformed a random entry on the same side on the same days, an hour later. BuyDip came
   out −0.64 ATR (p = 0.003), SellBounce −0.31 (p = 0.045) and AlignedDown −0.56 (p = 0.001).
   The "A+" BuyDip at score 92 came out −1.28 ATR (p < 0.001).
2. **The A+ idea fades the wrong thing.** It sells a 1m bounce inside a 15m downtrend, betting
   the bounce snaps back. In this data the 1m counter-move usually kept going: it is often the
   start of a turn that the lagging 15m EMAs have not shown yet. Where any momentum showed up,
   it was in the *15m* trend itself, over the next few hours (about +0.2 ATR beyond random).
3. **neon's rule (no A+ while the price is past the 15m EMA50) is not supported.** The cases
   it demotes did about as well as the A+ cases it keeps at 1m and 15m. At the 1h/4h scale they
   did clearly *better* for the old sell: +0.73 ATR beyond random, p < 0.001. The rule is
   harmless as a "trade less" filter, but it does not pick out the bad calls.
4. **What is predictable is volatility, not direction**, and that is where the radar can help.
   News ranges peak *at and after* a release (1.7× normal), when the radar has stopped warning.
   Hourly ranges vary three- to five-fold by the clock. The weekend's synthetic gold costs 13×
   the weekday spread.
5. **Everything measured here comes from one falling-gold regime and short windows.** It is
   enough to say "no evidence of an edge, and some evidence against at minute scale". It is not
   enough to design a new signal. The radar needs a running scorecard before any new rule is
   trusted (proposal 1 below).

## What the published research says

- **Simple chart rules mostly fail once costs and data snooping are counted.** Park and Irwin
  (2007) surveyed 95 modern studies: 56 positive, but most with testing flaws (data snooping,
  rules picked after the fact, costs and risk hard to estimate). Bajgrowicz and Scaillet (2012)
  tested 7,846 rules on the Dow from 1897 to 2011. Small costs erased the profits, and the best
  rules could not have been picked in advance.
- **Intraday rules show predictability before costs and none after.** Neely and Weller (2003)
  found this for intraday FX rules; the apparent profits came from thin hours with wider real
  spreads.
- **Slow trend-following is the most robust finding in the field.** Time-series momentum over 1
  to 12 months appears in all 58 futures markets tested, gold included (Moskowitz, Ooi and
  Pedersen 2012), and in every decade since 1880 (Hurst, Ooi and Pedersen 2017). It is a
  months-scale effect, not a minutes-scale one.
- **Intraday momentum exists in some markets, but it is small and decays.** In US equities,
  the first half-hour's return predicts the last half-hour's (Gao, Han, Li and Zhou 2018;
  R² about 1.6%). It is linked to option and leveraged-ETF hedging (Baltussen et al. 2021), and
  later replications find it flat after 2013. For gold, the evidence comes mostly from Chinese
  futures.
- **At horizons under about 20 minutes, returns tend to reverse slightly.** This is mostly the
  bid-ask bounce and dealer inventory (Heston, Korajczyk and Sadka 2010; Bianco and Renò 2006),
  so it is not tradeable after costs. It turns positive in high-volatility spells.
- **Volatility has a clock and clusters in time** (Andersen and Bollerslev 1997). It is the
  part of the market that forecasts well.
- **Gold has its own clock.** Volatility and informed trading jump at the London PM fix
  (Caminschi and Heaney 2014). Payrolls dominate gold's reaction to 8:30 ET US data (Elder,
  Miao and Ramchander). One thesis finds gold drifting up in Asian hours and down in Western
  hours (CBS, 2019; weak evidence). Gold's link to real yields loosened after 2022, when central
  bank buying became the marginal flow.
- **Stop orders cluster just beyond round numbers, and take-profits at them** (Osler 2003,
  2005). This gives a mechanism for both squeezes (stops triggered in a cascade) and reversals
  at round levels. It is the best-grounded explanation of support and resistance.
- **Tests that try many variants find "winners" by luck.** The expected best Sharpe ratio grows
  with the number of trials (Bailey and López de Prado 2014). Every rule added to the radar
  should be judged on data it was not tuned on, with the number of variants tried written down.
- **Retail short-term trading has a hard base rate.** 74 to 89% of EU retail CFD accounts lose
  money (ESMA 2018). In Brazil, 97% of people who day-traded index futures for more than 300
  days lost money, with no sign of learning (Chague, De-Losso and Giovannetti 2020). This is a
  design fact for the radar, not a judgement: a tool that mostly says "not now" is fighting the
  right enemy.

## What Aurum's own data says

The data is a read-only snapshot of `aurum.db`, taken 2026-12-11. It holds XAUUSD 1m bars for
6 days, 5m for 3 weeks, 15m for 8 weeks, 1h for 7 months, and 4h and daily for a year. Weekend
bars (the broker's synthetic 24/7 gold) are left out of the radar tests. The scripts are in
`tools/radar-research/`.

**Method.** `sim.py` replays `build_setup_radar`'s verdict table on every bar, with the forming
higher-timeframe bar closed at the current price, as `analyze_tf` does with the live bid. It
runs at three scales: as built (1m wave, 15m tide, 1h confirm) and the same logic one and two
scales up (15m/1h/4h, 1h/4h/1d). After each verdict it measures the forward move in tide-ATR
units, signed by the verdict's side, plus a ±1 ATR bracket net of the bar's spread. `stats.py`
compares each verdict's *onsets* (the bar where it first appears) with 10,000 random entries on
the same side drawn from the same days. That removes the market's drift, which was strongly
down in every window.

**Verdict onsets against random same-day entries** (excess in tide-ATR at the longest horizon:
60 min, 4 h, 16 h):

| Verdict | 1m/15m (5 days) | 15m/1h (8 weeks) | 1h/4h (5 months) |
|---|---|---|---|
| BuyDip, all | −0.64 (p .003, n 41) | +0.13 (n 43) | +0.06 (n 28) |
| BuyDip, A+ 92 | −1.28 (p <.001, n 22) | −0.41 (p .08, n 20) | −0.16 (n 14) |
| SellBounce, all | −0.31 (p .045, n 58) | −0.81 (p .007, n 23) | +0.20 (p .11, n 62) |
| SellBounce, A+ 92 | −0.12 (n 19) | −1.13 (p .002, n 17) | +0.21 (p .10, n 54) |
| Squeeze, as the old sell | −0.04 (n 34) | −0.38 (p .11, n 28) | +0.73 (p <.001, n 41) |
| Breakdown, as the old buy | −0.39 (p .053, n 31) | +0.16 (n 41) | +0.21 (n 39) |
| AlignedUp | −0.44 (p .10, n 20) | −0.40 (p .047, n 38) | −0.34 (p .043, n 46) |
| AlignedDown | −0.56 (p .001, n 54) | −0.23 (n 34) | −0.08 (n 95) |

Read it this way: negative means the verdict's side did worse than a random entry on that side
on the same days. 24 tests were run, so about one p < .05 is expected by chance; there are
eight, mostly negative. Onsets that fall close together share forward windows, which makes the
p-values look stronger than they are.

**Other measurements:**
- **Momentum by itself.** The 1m EMA20-against-EMA50 direction predicted nothing over the next
  hour. The 15m direction predicted about +0.2 ATR over 4 hours beyond random. The 1h direction
  predicted a little. Lag-1 return autocorrelation is within ±0.035 at every scale from 1m to 4h
  (variance ratios 0.93 to 1.05), which is close to a random walk.
- **"Aligned" with the price past the EMA50**, the case Mulla asked about, is too rare to
  matter: 2 to 32 bars and 1 to 4 onsets per scale. AlignedUp underperformed random at all three
  scales regardless.
- **News.** Over 33 high-impact USD releases, the 5m range ran at the median ×1.06 of normal in
  the 15 minutes before, ×1.70 on the release bar, ×1.71 at +5 min and ×1.43 at +15 min, then
  normal by +30 min. The radar's caution today covers only the 15 minutes *before* a release.
- **The clock** (1h bars, 7 months, weekdays). The mean hourly range is largest at 13 UTC
  ($15.2), then 12, 01, 14 and 15 UTC, and smallest at 21 UTC ($3.1). The Asian open (00 to 02
  UTC) is as lively as London-New York. London's morning (07 to 11 UTC) is among the quieter
  hours, although the radar calls London "your historically highest-EV session". Direction by
  hour: 2 of 24 hours pass 2 standard errors, which chance would give about once. 06 UTC is up
  and 15 UTC (the PM fix hour, in winter) is down, which fits the fix literature. That is too
  weak to trade.
- **Costs.** The weekday spread is $0.14 (about 2% of a 15m ATR), but $0.27 to $0.32 around
  rollover (21 to 23 UTC). The weekend synthetic market runs at about $1.85, 13× the weekday
  spread.

## Biases, mine and the method's

- **Mine.** I learned trading from text that is mostly retail chart lore, so my first instinct
  is to explain a chart confidently. I built neon's fix an hour before this research and had
  reason to defend it; the data went against it, and I have reported it as it came. I
  misread a sign once during the work (the Squeeze cases) and corrected it. I chose the
  analyses as I went, so this is exploration, not a test of a stated hypothesis.
- **Trials.** About 180 numbers were looked at in all: three scales of tables, 24 permutation
  tests, 24 hours, 5 news windows and 5 autocorrelations. Only the patterns that repeat across
  scales are worth anything.
- **The data.** There is one regime (gold falling through most of 2026), 5 weekdays of 1m bars,
  one broker's candles, entries at bar close with the bar's spread but no slippage, and a ±1 ATR
  bracket and horizons that I picked. The replay also approximates a few things: the forming
  bar's ATR, Chasing folded into Aligned, and no rounding.
- **The question's framing.** "Make the radar smarter" pulls towards adding indicators. The
  research says each added rule is another trial, and the payoff of a directional rule at minute
  scale is small next to costs and noise. The better question is what the radar can measure
  that is actually predictable: volatility, cost and the clock.

## Proposals for the radar (Mulla decides)

Status, 2026-12-11: Mulla chose proposals 2 and 4 first. They are built on `fix/radar-caution`
(see `docs/ui-rebuild/notes.md`, "Radar: no side on the counter-move, news after-shock").
`fix/radar-reversal` stays unmerged. After seeing a mockup of the scorecard (proposal 1),
Mulla chose to drop the directional calls altogether rather than score them ("if it's worse than
random let's just don't have it"). The radar is now conditions only, and no scorecard is built.
Proposal 5 (the expected-range hint) is built: ATR × the hour-of-day clock, which beat the plain
ATR on Aurum's own bars (log correlation 0.68 against 0.45 for the next 15 minutes).

1. **A radar scorecard, first.** Record every verdict onset, with the price, ATR, spread and
   session, and compute its forward outcome automatically: the replay above, in Rust and
   tested. Show each verdict's measured record (n, hit rate, average move against random) next
   to it, in place of the invented 92/84/66 scores. This is the only way any future rule earns
   its place. Longer 1m history would help; Dukascopy publishes free XAUUSD history, and
   downloading it needs Mulla's yes.
2. **Stop calling the counter-move "A+".** Until the scorecard says otherwise, the 1m-against-15m
   verdicts could be descriptive ("15m down, 1m bouncing") with no score and no favoured side.
   The data says the current wording points real money the wrong way at minute scale.
3. **`fix/radar-reversal`: don't merge it as it is.** It is not harmful (it only lowers scores),
   but it encodes a rule the data does not support, at the cost of a new pair of verdicts. If
   proposal 2 is taken, the fix becomes moot.
4. **News caution that covers the after-shock.** Warn from 15 minutes before a high-impact
   release until 15 to 30 minutes after. This is supported both by the literature and by
   Aurum's own 33 releases.
5. **A volatility-first panel.** Show the expected range for the next 15 and 60 minutes: the
   hour-of-day profile from the database, scaled by the current ATR. Size stop and target hints
   from it. This is the part of the market that forecasts well.
6. **Sessions from data, not labels.** Build the session note from measured range and spread by
   hour, refreshed from the database. Mark the weekend synthetic market and the rollover hours
   by their real spreads. The "London highest EV" line is not supported here.
7. **Round numbers as information.** Show the nearest $10 and $50 levels, where Osler's stop
   clusters predict fast moves through the level and stalls at it. This is display only until
   the scorecard tests it.
8. **Hypotheses for the scorecard to test, not to ship:** with-trend resumption (15m trend
   with the 1m turning back *with* it) in place of fading the counter-move; the 15m trend over a
   multi-hour horizon; quieter entries away from the release window.

## Sources

- Park and Irwin (2007), [What do we know about the profitability of technical analysis?](https://onlinelibrary.wiley.com/doi/abs/10.1111/j.1467-6419.2007.00519.x)
- Bajgrowicz and Scaillet (2012), [Technical trading revisited](https://www.sciencedirect.com/science/article/abs/pii/S0304405X1200116X)
- Neely and Weller (2003), [Intraday technical trading in the foreign exchange market](https://www.sciencedirect.com/science/article/abs/pii/S0261560602001018)
- Moskowitz, Ooi and Pedersen (2012), [Time series momentum](https://papers.ssrn.com/sol3/papers.cfm?abstract_id=2089463)
- Hurst, Ooi and Pedersen (2017), [A century of evidence on trend-following investing](https://papers.ssrn.com/sol3/papers.cfm?abstract_id=2993026)
- Gao, Han, Li and Zhou (2018), [Market intraday momentum](https://www.sciencedirect.com/science/article/abs/pii/S0304405X18301351); replication: [Temperance Capital](https://temperancecapital.substack.com/p/market-intraday-momentum-replicates)
- Baltussen, Da, Lammers and Martens (2021), [Hedging demand and market intraday momentum](https://academicweb.nd.edu/~zda/intramom.pdf)
- Jin et al., [Intraday time-series momentum: evidence from China](https://mpra.ub.uni-muenchen.de/97134/1/MPRA_paper_97134.pdf)
- [Gold price dynamics around the clock](https://research.cbs.dk/files/59803241/651553_Thesis_Contract_13383.pdf) (CBS thesis, 2019)
- Caminschi and Heaney (2014), [Fixing a leaky fixing](https://onlinelibrary.wiley.com/doi/10.1002/fut.21636)
- Elder, Miao and Ramchander, [Impact of macroeconomic news on metal futures](https://mountainscholar.org/bitstreams/21623442-a01d-45a6-879d-d645e781e52a/download)
- Osler (2003), [Currency orders and exchange rate dynamics](https://onlinelibrary.wiley.com/doi/abs/10.1111/1540-6261.00588); Osler (2005), [Stop-loss orders and price cascades](https://www.newyorkfed.org/medialibrary/media/research/staff_reports/sr150.pdf)
- Andersen and Bollerslev (1997), [Intraday periodicity and volatility persistence](https://finance.martinsewell.com/stylized-facts/volatility/AndersenBollerslev1997b.pdf)
- Heston, Korajczyk and Sadka (2010), [Intraday patterns in the cross-section of stock returns](https://arxiv.org/pdf/1005.3535); Bianco and Renò (2006), [intraday serial correlation in futures](https://www.semanticscholar.org/paper/Dynamics-of-intraday-serial-correlation-in-the-Bianco-Ren%C3%B2/caa630c45fa6c00275f28fdcf1189d015b831e2f)
- Bailey and López de Prado (2014), [The deflated Sharpe ratio](https://www.researchgate.net/publication/324663771_The_Deflated_Sharpe_Ratio_Correcting_for_Selection_Bias_Backtest_Overfitting_and_Non-Normality); Bailey et al., [The probability of backtest overfitting](https://www.davidhbailey.com/dhbpapers/backtest-prob.pdf)
- Zarattini and Aziz (2023), [Opening range breakout on QQQ](https://static1.squarespace.com/static/5983d931579fb366729580d8/t/643ed6765176b45506e41a01/1681839734183/SSRN-id4416622.pdf); cost stress test: [replication](https://github.com/giovannibrusco/zarattini-2023-orb-qqq)
- ESMA (2018), [CFD product intervention](https://www.esma.europa.eu/node/84933); Chague, De-Losso and Giovannetti, [Day trading for a living?](https://papers.ssrn.com/sol3/papers.cfm?abstract_id=3423101); Barber, Lee, Liu, Odean and Zhang, [Learning, fast or slow?](https://papers.ssrn.com/sol3/papers.cfm?abstract_id=2535636)
- Gold and real yields after 2022 (commentary, not peer-reviewed): [overview](https://wisewithgold.com/the-gold-lens/real-yields-rising-gold/)
