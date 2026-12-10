# Phase 7 build plan: History, Market, News, Guard and Settings tabs

Argues from `plan.md` (Phase 7) and `design.md` ("Right panel tabs", "Engine and data", "Settled
after a builder's read", "Fixed slots in practice"), with parity items E4.1-E4.8, F5.1-F5.9,
G6.1-G6.5, H7.1-H7.4 and I8.1-I8.6 in `parity-old-app.md` and Aurum's own features in
`aurum-before.md` (profit factor, leak scorecard, Guard tab, Setup tab). Where they disagree, the
design wins. Started 2026-12-10 on Mulla's "Just finish aurum first until everything is done".
Built by Eurielle, a fresh review after each part.

Standing rules for this phase: figures come from MT5's and the database's own data, and anything
computed is built from them (Mulla, 2026-12-10); the Iron Guard's rules and behaviour do not change
(the Guard tab only gains the three missing config fields); no order path is touched; every tab
keeps the fixed-slot rule (lists scroll inside their slot; empty data shows a muted placeholder in
the same slot).

**Phase done check:** `tools/verify-aurum.ps1` exits 0 on the final head, with its shots extended
to the Market, News, Guard and Settings tabs; the slot test passes for every tab with empty,
sample and long data; the golden tests for the digest and the outlook pass against fixtures made
from the old code at `e0467b1`; no change to `discipline.rs` rules, the engine's order calls or
the bridge's order commands.

Golden fixtures follow the precedent in `tests/fixtures/make_news_golden.py`: the old module runs
as it is where it needs only the standard library (numpy stubbed with `statistics`), and where it
needs pandas, which is not installed and may not be, a line-for-line transliteration keeps pandas'
semantics and says which ones (quantile with linear interpolation, `std(ddof=1)` for a Series,
`idxmax` taking the first maximum, NaN skipped).

## Part A: the History tab (E4.1-E4.8, design "History")

- Range `Today | 7 days | 30 days` as one segmented control (range start = local midnight minus
  0 / 6 / 29 days in the configured zone); "Loading..." while a switch reloads; the states "Could
  not load the trade history.", "MetaTrader 5 is not connected.", "No closed trades in this
  period.".
- Stat tiles (E4.3, fixed cells): Net, Wins, Losses, Win rate (tooltip), Best win, Worst loss,
  Avg win, Avg loss; plus Aurum's profit factor. The leak scorecard (aurum-before "DISCIPLINE &
  LEAK SCORECARD": hold buckets and with / counter the 15m trend) as a fixed card.
- The list grouped by close day (`Today · 5`, `Yesterday · N`, `Wed, Dec 9 · N` with the day net),
  rows of one fixed height (E4.5: badge, lots, open -> close, reason pill, source label with the
  D3.21 tooltip, `HH:MM · held`, net; the extra line only when it applies), scrolling in its slot;
  row click toggles `ChartFocus` (E4.6); footer "Showing the latest N of M." past 1000 rows.
- **Done:** unit tests for the day grouping in the configured zone (a trade at 23:30 local lands
  on its own day), the tiles (win rate leaves flat trades out; thresholds +/-0.005), the held
  format, the reason pill words, the extra line; the slot test; shots with sample and empty data.

## Part B: the Outlook, ported in full (F5.1-F5.9)

- Engine: `estimate_swing` replaced by the old `estimate_swing_range` maths: same-regime forward
  moves over 60 days (M5 up to 6 hours, H1 beyond), sample standard deviation as the base sigma,
  one sigma per release time from that event's median absolute 1-hour move / 0.674 (at least 3
  samples, else half the base sigma for a big release, 0 otherwise), quantiles scaled by
  sqrt(1 + sum(sigma^2) / base^2); the lean 0.4 x H1 trend + 0.4 x H4 trend + 0.2 x 24 h headline
  tone (> 0.25 up, < -0.25 down), each trend from EMA20 vs EMA50 and the EMA20 slope over 5 bars.
  It replaces today's fixed 12 % per event widening and the H1-only lean.
- Texts (F5.2-F5.8) from the old `explain.outlook`: the headline, the 8-in-10 paragraph, the swing
  paragraph, the lean badge and "Why", the events note and the watch list (5 rows, by time; a row
  click centres the chart there). "Not financial advice." dropped, "Based on past price behaviour
  only." kept (design decision 4).
- The MCP tool keeps its fields and gains the new ones (design "Outlook").
- Market tab: Outlook on top with `Next hour | Next 4 hours | Next 12 hours`, then the market
  flow and crowd detail (as today, restyled into fixed cells), then the Daily summary slot (Part C).
- **Done:** a golden test of the maths and the texts on a fixed candle, event and headline sample
  against the old code's output; the slot test; shots.

## Part C: the Daily summary (G6.1-G6.5)

- `src/digest.rs`: the old `day_digest` and `digest` (seven days, today first, in the configured
  zone): the summary sentences (rose / fell, range, the biggest hour after a release, no releases,
  the news topics and mood, the weekend note, the fallback), the key news (up to 4, grouped by
  release time, the lead chosen as the old code chooses it), the topic chips (the old topic
  regexes, top 4, up to 3 example headlines in a pop-over).
- Computed in the engine every 5 minutes (design "one-shot work runs in the engine").
- Day cards in the Market tab under the flow: title (click centres the chart), change chip (click
  shades the day), the summary, key news rows (click opens the Release desk), topic chips; the
  footer "Headline history starts from when the app was first run, so older days show calendar
  news only."
- **Done:** a golden test of every sentence form against the old code's output on a fixed sample;
  the slot test (cards are fixed height; the digest scrolls in its slot); shots.

## Part D: the News tab (H7.1-H7.4, I8.1-I8.6)

- `Coming up | All news` as one segmented control.
- Coming up: the hint and "big news only"; rows (importance dot, plain name, meta with expected
  and last time, "Usually moves gold about $N within an hour", the live countdown, amber and bold
  under an hour); a click opens the Release desk; the empty text.
- All news: the type and size filters, "match chart" (default on, the chart's visible range), the
  search box; past releases and headlines merged newest first, capped at 400; release rows with
  the outcome pill and the reaction line; headline rows with the tone dot and the title as a
  link; the empty text.
- **Done:** unit tests for the filters (type, size, match chart, search on names and titles), the
  merge order and cap, the countdown text and its amber threshold; the slot test; shots.

## Part E: the Guard and Settings tabs

- Guard: today's tab restyled into fixed cards, plus `default_emergency_sl`, `news_block_mins`
  and `max_spread_warn` in the rules card (saved for the next day like the other rules). The
  rules, the override and "Done for today" behave exactly as now.
- Settings: today's Setup tab restyled; it says which time zone is in use; the shortcut text is
  corrected (double-click resets the chart view, design "Esc closes...").
- **Done:** a unit test that the three fields round-trip through the draft and saving; the slot
  test; shots of both tabs, the Guard tab in the three guard states.

## Each part

Test first, watched failing; a break-check of each new test; `cargo test` in debug as well as
release; `tools/verify-aurum.ps1` PASS before its review; a fresh reviewer from the part's start
commit; one scoreboard line per review; notes in `notes.md` under "Phase 7".
