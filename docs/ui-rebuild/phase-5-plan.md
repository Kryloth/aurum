# Phase 5 build plan: top strip and account strip

Argues from `plan.md` (Phase 5) and `design.md` ("Top strip", "Account strip", "Data and engine
work"); the parity items are B1.1-B1.11 in `parity-old-app.md`. Where they disagree, the design wins.
Started 2026-12-10 on Mulla's "Yes, start Phase 5". Built by Eurielle, a fresh review after each part.

**Phase done check:** `tools/verify-aurum.ps1` exits 0 (PASS) on the final head; the off-screen shots
of the top strip and of each new pop-over (`--demo-open <id>`) show every item of B1.1-B1.11 and
B1.8a-e with their texts; the slot test still passes with the new strip; nothing in the Iron Guard,
the order path or the bridge's trading calls changes.

## Part A: engine figures

- `src/market.rs` (new, pure):
  - `Anchors { change_24h: Option<f64>, today_open: Option<f64>, week_open: Option<f64> }` from
    `anchors(m1: &[Candle], h1: &[Candle], now_utc, tz_offset_mins)`. 24h: last bid (or last M1
    close) minus the last M1 close at least 24 h old (B1.3). Today: open of the first H1 bar at or
    after local midnight (B1.4). Week: open of the first H1 bar at or after Monday 00:00 local (B1.5).
    Yesterday's high and low stay in the radar, which already has them.
  - `SpreadTracker`: the last 600 spreads; `median()`; `state(spread) -> SpreadState { Normal, Wider,
    Wide }` at >= 1.3x and >= 2.0x the median (B1.6).
  - `mcp_connected(heartbeat_utc: Option<i64>, now_utc) -> bool`: within 45 s (B1.11).
- Engine: publishes `anchors`, `spread: Option<SpreadView { now, median, state }>` and
  `mcp_seen_utc` in `LiveSnapshot`. `--mcp` writes `meta` key `mcp.heartbeat` every 15 s.
  The demo fills all three.
- **Done:** unit tests, values worked out by hand: 24h with and without a bar 24 h old; Today and
  Week across a local midnight and a Monday with a non-zero offset; spread states at 1.29x, 1.3x,
  1.99x, 2.0x and with fewer than 10 samples (no median: Normal); median of an even count; heartbeat
  at 45 s and 46 s. `cargo test` green.

## Part B: floating at midnight (bridge)

- `assets/mt5_bridge.py` day parts: `floating_at_start` = carried positions (opened before local
  midnight, closed today or still open) marked to the last M1 close before midnight with
  `order_calc_profit`; `start_equity = balance - realized - moved + floating_at_start`; the day's
  percent against `start_equity` (B1.8d). Read-only calls only (`copy_rates_*`, `order_calc_profit`,
  history reads).
- `AccountInfo` gains `floating_at_start: f64` and `start_equity: f64`, both `#[serde(default)]`, so
  an older bridge still parses.
- **Done:** a Python test with the fake MetaTrader5 module: one position carried over midnight and
  still open, one carried and closed today, one opened today; floating at midnight, start equity and
  percent worked out by hand. `python -I -m unittest discover -s tests` green; a Rust test parses a
  desk payload without the new fields.

## Part C: top strip

- `src/ui/topbar.rs` per design: brand + live dot | price (bid) with ask under it | 24h | Today chip
  (click toggles the chart's Today span) | Week chip (This week span) | Spread chip + pop-over |
  Pressure 5m chip + pop-over | Traders chip + pop-over | Outlook chip "Next 4 hours likely $a - $b"
  (click: Market tab) | next big report countdown | Guard chip | MCP status + pop-over. Every item a
  fixed slot; texts and thresholds as B1.6, B1.9a, B1.9b, B1.10, B1.11.
- Below 1500 px wide, items hide in this fixed order: Traders, Pressure, countdown, MCP, Week; the
  hidden ones show in a "More" pop-over. A pure `hidden_items(width) -> Vec<Item>` decides it.
- Pop-overs: a pop-over opened from inside another (the "More" one) does not close its parent
  (Phase 1 review note). Pop-over ids are added to `OpenAtStart::parse`.
- **Done:** tests for `hidden_items` at 1500, 1499 and 1100 px; the spread, pressure and traders read
  sentences at each threshold; a Harness test that a click inside a child pop-over leaves the parent
  open; the slot test passes with two data sizes; off-screen shots at 1520 and 1100 px wide, and of
  each pop-over, looked at.

## Part D: account strip

- Five cells (B1.8a-e) with their full pop-overs: rows, notes and tips as B1.8. Figures adjusted to
  the live tick (equity, floating and free margin shift by tick-computed profit minus the server's;
  margin level recomputed), account currency for account figures. Free margin coloured below 300%
  (amber) and 150% (red). "Show in Orders" switches the dock to Orders.
- **Done:** tests for the live adjustment, the margin colours at 149.9 / 150 / 299.9 / 300 %, the
  margin-call rows (percent mode, and 0% stop-out wording), and the Today and Open card rows from a
  demo account; off-screen shots of all five pop-overs, looked at.

## Each part

Test first; `tools/verify-aurum.ps1` PASS before its review; a fresh reviewer from the part's start
commit; one scoreboard line per review; notes in `notes.md` under "Phase 5".
