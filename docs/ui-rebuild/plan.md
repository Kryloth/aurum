# Aurum UI rebuild: build plan

Argues from `docs/ui-rebuild/design.md` (approved by Mulla on 2026-12-09). Where this plan and the
design disagree, the design wins. Feature ids (B1.4, C2.17, ...) refer to `parity-old-app.md`;
"aurum-before" refers to `aurum-before.md`.

## Global constraints (every phase)

- Work only in the worktree `C:/Users/Kryloth/Documents/gold-mcp-ui`, branch `ui-rebuild`. Never
  touch `C:/Users/Kryloth/Documents/gold-mcp` (the live checkout; Mulla's Aurum.exe runs from it) and
  never replace any `Aurum.exe`.
- **Safety:** never run Aurum against a live MetaTrader 5. Run the app only with `--demo`. Never call
  the bridge's `place_orders`, `close_trades` or `modify_sltp` outside unit tests with the fake
  MetaTrader5 module. The Iron Guard (`src/discipline.rs`) rules and behaviour do not change.
- Checks for every phase: `cargo build --release` with no new warnings, `cargo test` (whole suite),
  `python -I -m unittest discover -s tests` (whole suite). Report any failure by name.
- Test first: write the test, watch it fail for the right reason, then write the code. Expected
  values are worked out by hand.
- Look at what you built: render the relevant screens with
  `target/release/Aurum.exe --demo --demo-state <s> [--demo-open <x>] --tab <t> --dump-frame <file.ppm>`
  (Phase 1 adds the demo flags) and view the image. Describe what you saw in the report.
  **Every screenshot run goes through the hidden desktop** so nothing appears on Mulla's screen:
  `powershell -NoProfile -ExecutionPolicy Bypass -File tools/hidden-shot.ps1 target/release/Aurum.exe
  --demo ... --dump-frame <file.ppm>` (Mulla, 2026-12-09: the off-screen windows were still
  distracting). Never launch Aurum.exe directly.
- Commits: small, single-purpose, imperative subject, body says why, last line
  `Co-Authored-By: Eurielle`. Do not push, open pull requests or merge.
- Write anything a later phase must know (names, interfaces, deviations) into
  `docs/ui-rebuild/notes.md` under your phase's heading. If the plan is wrong, take the smallest
  change that still meets the design and write it there with the reason.
- No improvements outside the phase. No new crates except `chrono-tz` (Phase 3).

## Phase 1: Foundations

Goal: the new look, the fixed layout skeleton, and the tools every later phase uses.

- `src/ui/theme.rs`: replace colours and sizes with the design's tokens (Visual system). Constants for
  the type scale (`FONT_SMALL = 12.0`, `FONT_BODY = 13.0`, `FONT_TITLE = 15.0`, `FONT_PRICE = 22.0`),
  spacing, radii. Formatting helpers with thousands separators: `fmt_price(f64) -> "3,773.46"`,
  `fmt_level(f64) -> "3,773.460"`, `fmt_money(f64) -> "$1,234.56"`, `fmt_signed_money(f64) ->
  "+$1.00" / "−$1.00"` (U+2212 minus), `fmt_signed(f64)`, `fmt_duration_short` (old "45s / 12m / 1h 5m
  / 2d 3h"), `fmt_age` ("5m ago").
- `src/ui/fonts.rs`: load Segoe UI (`segoeui.ttf`) and Semibold (`seguisb.ttf`) from
  `%WINDIR%\Fonts` at start; register Semibold as `FontFamily::Name("semibold")`; a function that
  measures the ten digits' advance widths and, if they differ, routes numbers to Consolas
  (`consola.ttf`); fall back to egui's fonts if files are missing. Test: digit widths equal in the
  chosen number font.
- `src/ui/widgets.rs`: `slot(ui, id, size, |ui| ..)` (allocates exactly `size`, records the rect in a
  `SlotRegistry` stored in egui memory, clips content), `card`, `popover` (anchored, floats, closes on
  outside click or Esc), `segmented`, `stepper` (see Phase 6 contract below; build the widget here),
  `switch`, `two_step_button` (3 s confirm, 400 ms anti-double-click; port of today's logic),
  `overlay(ui, rect, ..)` (scrim ~80% + content, blocks input to what is under it), `stat_cell`,
  `progress_bar`, `pill`, painted shapes `triangle_up/down`, `diamond`, `arrow` (no font glyphs).
- `src/main.rs` layout skeleton per design: top strip 56 px; chart column = toolbar 40 px + chart +
  Orders dock (default 260 px, user-resizable, min 160); right panel default 380 px (360-480),
  account strip + tabs `Trade | History | Guard | Market | News | Settings`. Existing content moves
  into its new home as-is for now (later phases rebuild it). Esc order: pop-over, menus, then disarm
  ticket and re-lock closing.
- `src/demo.rs` + flags `--demo`, `--demo-state normal|cooldown|locked`, `--demo-open
  <popover-id>|desk|ticket`: a generated, deterministic `LiveSnapshot` (all 7 timeframes ~3000 bars,
  positions, pending orders, history, calendar, headlines, guard state) with no bridge and no engine
  threads; engine actions in demo mode return `Err("demo")` and do nothing.
- Config: one draft re-synced on save and when the live config changes (fixes aurum-before B11.2); a
  separate `ui_state` section (timeframe, overlay toggles, tab, dock height, panel width) saved on
  change, debounced, never through the guard's `save_new_config` path.
- Slot test (`tests` in `src/ui`): render each tab headless (`egui::Context::run`) in demo mode with
  two different data sizes (e.g. 0 and 8 positions, short and long headline lists) and assert the
  SlotRegistry rects are identical.

## Phase 2: Chart engine

Goal: TradingView-grade navigation and axes (design "The chart", Interaction).

- Split `src/ui/chart.rs` into `src/ui/chart/` (`mod.rs` render, `scale.rs` time and price scales,
  `ticks.rs` nice steps and labels, `overlays/` for Phase 3-4). Pure maths in `scale.rs`/`ticks.rs`
  with unit tests: cursor-anchored zoom keeps the bar under the cursor; bar spacing clamp 3-40; right
  offset 30 on a timeframe's first load, 8 on "Go to latest"; future slots cap 1440; price-axis drag
  scales and turns auto off; double-click axis or "A" restores auto; plot vertical drag pans price only
  in manual mode; nice steps 1/2/2.5/5 x 10^n; time labels by zoom (year, month, day, HH:MM) in the
  configured offset.
- Crosshair with price and time tags; HUD with O H L C, change and %, volume, EMA values of the bar
  under the cursor; last-price tag and dashed line with bar-close countdown; Buy (ask) dotted line with
  tag; volume in the bottom 15%; toolbar ("Each candle =" timeframes, EMA menu with 15m trend pill,
  VWAP / Levels / Sessions / News toggles, Legend, Go to latest); legend strip (B1.14).
- `src/candles.rs`: engine-owned `CandleStore` per timeframe with a generation counter; UI requests
  `load_older(tf)` and `ensure_range(tf, from, to)` over a channel; snapshot carries `Arc<Vec<Candle>>`
  for the active timeframe and M15. Backfill about 730 days per timeframe through the bridge `rates`
  call with `start_utc` (first run and when history is missing), and raise the legacy `gold.db` seed
  cap. Live forming bar from bid (C2.5). Tests for merge, generation drop of stale replies, range
  bookkeeping.

## Phase 3: Chart overlays

- EMA 20/50, 15m EMA on 1m/5m (C2.8), VWAP, yesterday H/L (C2.7) and today H/L as tagged lines.
- Sessions exactly as the design (C2.17 + Mulla's request): `chrono-tz` city hours with DST, 12% fill,
  20% two-colour stripes for overlaps, caption rows with end ticks, continuing into future slots, "Now"
  chip. Tests: session hours across a DST change for each city; segment splitting into single and
  overlap parts.
- Order lines (C2.20): positions solid, pending dashed, TP/SL merged with counts and sums, "Avg entry"
  line; selected-order focus with potential ladder and zone (C2.21-C2.22); closed-trade focus (C2.23)
  driven by a `ChartFocus` value the dock and History set.
- Ticket preview fix (aurum-before B11.1, Mulla's report): price = entry +/- dollars / (lots x
  `value_per_lot`), snapped to tick size; test: 0.05 lots, $25, buy at 3,773.60 -> 3,778.600.
- Draggable TP/SL: grip on the tag; drag shows new price and "if hit"; release calls
  `engine.set_position_sltp`; Esc cancels; dragging the preview lines edits the ticket amounts; allowed
  while locked; a drop inside the broker stops level snaps back with a notice. Test the price/amount
  maths and the stops-level check as pure functions.
- Day/week shading with AVG fit, channel, waves, day readout card (C2.18-C2.19); tests for the fit,
  percentiles and pivot selection against hand-worked series.

## Phase 4: News data, release desk, chart news

- Engine: calendar window for the chart (A0.9: all five currencies, importance >= 1, earliest loaded bar
  to now + 14 days, refresh 5 min and on history load).
- `src/reactions.rs` + `event_reactions` table: port reactions and stats (J9.8: ret 5m/15m/1h/4h,
  range 1h, surprise, blocks all/beat/missed/in line, n, median, p10, p90, median_abs, pct_up),
  recomputed after calendar ingest.
- `src/explain.rs`: port the glossary, plain names, region prefixes, what it is / why it matters,
  `result_vs_forecast` with unit formatting (I8.6). Golden fixtures generated from the old Python at
  `e0467b1` for a fixed sample of events, checked in under `tests/fixtures/`.
- Chart news (C2.10-C2.14, C2.25): dots, names, stems, click (hit priority spike pill > dot > candle,
  4 px drag threshold), selected-release highlight with 1h arrow and auto-zoom, 15-minute big-news
  banner. Spike note (C2.16).
- Release desk as the dock's second tab (J9.1-J9.9).

## Phase 5: Top strip and account strip

- Engine: anchors (24h change, today open, week open, yesterday H/L) in the configured offset; spread
  tracker (median of last 600, wider >= 1.3x, wide >= 2.0x, "since Aurum started"); bridge addition
  for floating-at-midnight (B1.8d) with a Python test using the fake MetaTrader5 module; MCP heartbeat
  written by `--mcp` to `meta` every 15 s.
- Top strip per design (B1.2-B1.6, B1.9, B1.10, countdown, Guard chip, MCP) with the fixed priority
  hiding into a "More" pop-over below 1500 px. Account strip with the five pop-overs (B1.8a-e), account
  currency for account figures.

## Phase 6: Trade tab and Orders dock

- Trade tab: radar (112 px, cautions up to 3 lines), status line, compact ticket, book tiles (D3.15-16),
  Today card. Lock overlay over the ticket only, holding today's override controls and strings.
- **Stepper contract:** buttons `−5 −1 +1 +5`. Lots: one step = the broker `volume_step` (0.01 on
  this broker), so +1 = +0.01 lots and +5 = +0.05 lots, never whole lots; clamp to `volume_min` and
  the frozen Iron Guard per-order cap; tooltip states the exact amount. TP/SL: one step = $1; minimum
  $1; pressing turns that band on. Tests: 0.05 + (+5) = 0.10; 0.01 + (−5) = 0.01 (clamped); $25 +
  (+1) = $26.
- Ticket keeps Aurum defaults (0.05 lots, TP $5, SL $35), Safe lot, Orders 1-5 + Any (1-20), armed
  switch, counter-trend warning, D3.4-D3.9 info, result note line.
- Orders dock (D3.11-D3.23): header counts and floating total, closing lock, bulk close two-step,
  rows of fixed height for positions and pending (source label, age, entry -> target, if stopped, if
  hit, progress, P/L with % equity, facts line, Stop to entry, +SL, Close/Cancel); P/L shown the same
  in the dock and on the chart (fixes aurum-before B11.3); OVERHELD marker in place.

## Phase 7: History, Market, News, Guard, Settings tabs

- History (E4.1-E4.8 + profit factor + leak scorecard): day grouping, row click sets `ChartFocus`.
- Market: Outlook port (F5.1-F5.9, old maths in full, MCP tool fields kept and extended), flow and
  crowd detail, Daily summary port (G6.1-G6.5) with golden fixtures from the old Python.
- News: Coming up (H7.x) and All news (I8.x) as a segmented control.
- Guard tab restyled plus `default_emergency_sl`, `news_block_mins`, `max_spread_warn` fields; Settings
  restyled, showing which time zone is in use and the corrected shortcut text.

## Final

One fresh reviewer reads the whole branch against this plan and the design. Then one fix pass for
critical and major findings, a full test run, demo screenshots of every tab and state, and the
handover to Mulla (nothing merged without Mulla's yes).
