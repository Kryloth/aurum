# Aurum UI rebuild: design

Status: draft for Mulla's approval. Nothing here is built yet.

## Intent

Aurum (egui 0.31) replaced the old web app (React + TradingView Lightweight Charts, commit `e0467b1`),
and it is worse to use. Mulla's words: the chart "lacks basic function like i cant change the price
step, no news on the chart, and no basic information on top like the previous web app", the UI
"moves or changes if the data differs", and "i don't want the current one to be worse than the
previous one".

The rebuild keeps egui and the engine (orders, Iron Guard, bridge), and replaces the screens and the
chart so that:

1. every feature of the old web app is back (the floor);
2. the chart behaves like TradingView's;
3. nothing on screen moves because data changed;
4. it looks like a modern, high-quality trading app (see "Visual system" below).

## Decided by Mulla

- Stay in egui; rebuild the TradingView chart functionality inside it.
- Bring over every feature of the old app: the market view, the richer trading section, the detailed
  open positions, history, news, and the rest.
- A blocked section stays where it is and gets a warning layer on top. It is never replaced or hidden.
  The same holds everywhere: no section appears, disappears or swaps because of data.
- Keep the Iron Guard behaviour as fixed on 2026-12-09 (a817b51); keep the "Emergency Override (not
  recommended)" and "Trade carefully" wording.

## Goals and non-goals

Goals: full parity with `parity-old-app.md` (sections 1-10, every bullet), plus everything Aurum has
today that the old app lacked (`aurum-before.md` Part A: Iron Guard, radar, VWAP, levels, scorecard,
Move SL to BE, +SL, overhold alert, Done for today, keyboard shortcuts, MCP config, services install).

Non-goals (unless Mulla adds them): drawing tools, pending-order placement, partial close, price alerts, multi-symbol charts, light theme. The old app had none of these.

## The two lists this design rests on

- `docs/ui-rebuild/parity-old-app.md`: every feature of the old app, with labels, formats, thresholds,
  and how its data was computed. Section ids (A0.x, B1.x, C2.x, D3.x, E4.x, F5.x, G6.x, H7.x, I8.x,
  J9.x, L10.x) are used below. **Every bullet in sections 1-10 is required** unless listed under
  "Deliberate changes".
- `docs/ui-rebuild/aurum-before.md`: what Aurum shows and has today, including data that exists but is
  not shown (B9), data that does not exist yet (B10) and known bugs (B11).

The old source is in git: `git show e0467b1:frontend/src/components/OrdersPanel.tsx` and so on.
Python logic to port lives in `e0467b1:backend/goldcore/{explain,analytics,queries,sentiment}.py`
and `backend/api/main.py`.

## Visual system

From the design research (TradingView Lightweight Charts docs, Material dark theme, WCAG 2.2, IBM
Carbon, Apple HIG, web.dev CLS, Carbon and Atlassian disabled-state guidance). Mockup:
https://claude.ai/artifact/6kcDm7no3karwm1gRtKbNt

- **Fonts:** Windows' own Segoe UI (Regular `segoeui.ttf`, Semibold `seguisb.ttf`), loaded at
  start from `%WINDIR%\Fonts`; nothing is downloaded or embedded (Mulla, 2026-12-09: "no need to
  dwonload fonts just use the system fonts"). egui 0.31 cannot switch on OpenType `tnum`, so a unit
  test measures the ten digit widths in the loaded font; if they differ, numbers use Consolas
  (`consola.ttf`) instead. If a font file is missing, egui's built-in fonts are used.
- **Type scale (px):** 12 secondary/labels, 13 body and data, 15 section titles, 22 the price. Nothing
  under 12. Sentence case, no ALL-CAPS headings.
- **Surfaces (elevation by lightness, no shadows):** base `#0c0f14`, panel `#11151c`, card `#171c25`,
  raised `#1e2430`, popover `#1e2430` + border `#343d4d`; border `#262d3a`; chart grid `#161b23`.
- **Text:** `#e9edf3` primary, `#a9b2c1` secondary, `#8590a2` muted. All pass 4.5:1 on card.
- **Colour roles:** gold `#e3b341` is the only accent (brand, selection, last price). Up `#2ebd85`,
  down `#f0616d` only for direction and P/L, always with a sign or arrow. Warning `#e8a23a`.
  EMA20 `#4ea8de`, EMA50 `#d99a3e`. News: big `#a855f7`-family purple, medium yellow (old meanings).
- **Spacing:** 4/8 px grid; card padding 14-16; gaps 8/12; panel headers 40 px; corner radius 6-8.
- **Numbers:** right-aligned in columns, fixed decimals (price 2 dp; order levels 3 dp as the old app),
  thousands separators, explicit `+`/`−`, money as `$1,234.56`.

## Layout and the fixed-slot rule

Window: top strip (56 px) | chart column (flex: toolbar, chart, Orders dock) | right panel
(resizable 360-480 px, default 380: account strip, tabs). Mulla asked for no wasted space in the
trading section, so the panel is as narrow as the ticket allows and the chart gets the rest.

The old app's position rows and release desk are wide tables, which a 420 px panel cannot hold. So
they live in a **dock under the chart** (default 260 px, height draggable by the user, never by
data), as Hyperliquid and Binance lay out positions. Dock tabs: `Orders N` (positions then pending
orders, D3.11-D3.23) | `Release desk` (J9.x). Selecting a release switches the dock to it.

**Fixed-slot rule (applies to every screen):**
- Every card, chip and status line has a permanent slot with a fixed height. Empty data shows a muted
  placeholder in the same slot ("No open positions", "-").
- Lists (positions, history, news) scroll inside their slot; the slot never grows.
- Changing numbers live in fixed-width cells sized for their widest realistic value.
- Blocked states are overlays (scrim at ~80% + reason + time left + what still works) drawn over the
  section, which stays laid out underneath. Locks never hide closing or stop editing.
- Pop-overs, menus, the release desk and banners float over content; they never push it.
- If the window is shorter than a tab's fixed content, the tab scrolls as a whole; slots never shrink.
- A widget may change colour or text, never size or position, because of data.

**Top strip** (market facts only, B1.x): brand + live dot | price (bid) with ask under it | 24h |
Today (click: shade today) | Week (click: shade week) | Spread pop | Pressure 5m pop | Traders pop |
Outlook chip "Next 4 hours likely $a - $b" | next big report countdown | Guard chip (state, fixed
width) | MCP status. Below 1500 px wide, items hide in this fixed order (never reflow): Traders,
Pressure, countdown, MCP, Week; hidden ones move into a "More" pop-over.

**Account strip** (top of the right panel, B1.8a-e): Balance | Equity | Free margin | Today P/L |
Open, each a fixed cell that opens its pop-over. Uses the account currency; gold moves stay in `$`.

**Chart column:** toolbar (40 px: timeframes "Each candle =" 1m..1D | EMA menu with 15m trend pill |
VWAP, Levels, Sessions, News toggles | legend toggle | Go to latest) over the chart. Legend (B1.14)
is a one-line strip under the toolbar, toggleable, default on.

**Right panel tabs:** `Trade` | `History` | `Guard` | `Market` | `News` | `Settings`.
- Trade: radar (fixed, room for 3 caution lines), guard status line (fixed), order ticket (fixed,
  lock overlay), book summary tiles (D3.15-D3.16), and a Today card with the target, ceiling and
  loss-limit progress bars.
- Order ticket (compact, Mulla 2026-12-09): Sell/Buy as one 36 px segmented row with live prices;
  Lots, Take profit and Stop loss each have `−5 −1 [value] +1 +5` buttons that change the current
  value (lots move in broker volume steps: +1 = +0.01 lots and +5 = +0.05 lots, never whole
  lots (Mulla, 2026-12-09), with a unit test pinning 0.05 + (+5) = 0.10; TP and SL in dollars), clamped to the
  broker's minimum and the Iron Guard caps; pressing a TP or SL button turns that band on. They
  replace the old preset buttons; "Safe" lot stays. Each band shows price, distance and "if hit" on a
  second line. Then entry, spread cost and value per $1 on one line, the Go button and the note line.
- History: E4.x plus Aurum's profit factor and leak scorecard.
- Guard: as today, restyled, plus the three config fields that have no UI (`default_emergency_sl`,
  `news_block_mins`, `max_spread_warn`).
- Market: Outlook (F5.x) on top, market flow and crowd detail, then Daily summary (G6.x).
- News: segmented `Coming up` (H7.x) | `All news` (I8.x).
- Settings: as today's Setup tab.

**Release desk** (J9.x): the second tab of the Orders dock. Opened from a candle or news click, spike
pill, warning banner, Coming up, All news, Daily summary. Its rows expand inside the dock's own
scroll.

## The chart (TradingView behaviour)

Interaction (C2.x plus what Lightweight Charts gives):
- Time scale: bar spacing (3-40 px) and right offset in bars; wheel zooms around the cursor; drag pans;
  drag on the time axis zooms; right offset default 8 bars; "Go to latest" button.
- Price scale: auto-fit by default (margins top 24% / bottom 10% to leave room for news dots); drag the
  price axis up/down to scale, which turns auto off; double-click the axis or click the "A" button
  to return to auto; vertical drag in the plot pans price when auto is off.
- Nice-number grid steps (1/2/2.5/5 x 10^n) for both axes; local time labels by zoom (year, month,
  day, HH:MM).
- Crosshair with price and time labels on the axes; OHLC + change + volume HUD for the bar under it.
- Last price tag and dashed line (bid), Buy (ask) dotted line with tag (C2.6), countdown to bar close
  under the price tag.
- Volume pane bottom 15%.
- History: initial 140 bars + 30 future slots (C2.3); scrolling left loads older bars from SQLite, then
  from the bridge `rates` with `start_utc` (C2.4/A0.8); live forming bar from bid (C2.5).
- Future slots up to 14 days so scheduled news can be drawn ahead (C2.9).

Overlays (all from the old app unless marked Aurum):
- EMA 20/50 of the chart tf; 15m EMA 20/50 dashed on 1m/5m (C2.8). Aurum: VWAP.
- Yesterday high/low (C2.7); Aurum: today high/low.
- Sessions, as the old app (C2.17) and as Mulla asked on 2026-12-09 ("so i can see the current
  session, overlap session, future session on the chart"): Sydney (teal), Tokyo (orange), London
  (red), New York (blue) in each city's hours with DST, 12% fill, overlaps striped in both colours at
  20%, caption rows at the top (Sydney and London on row 1, Tokyo and New York on row 2) with end
  ticks. Bands continue into the future slots, so the next sessions are visible ahead of price. A
  "Now" chip names the open session(s) and the next open or close ("Now Sydney + Tokyo · Sydney
  closes 13:00 · London opens 15:00").
- News dots, names, stems, click to open the release desk, selected-release highlight with the
  one-hour move arrow and auto-zoom (C2.10-C2.14); news warning banner (C2.25).
- Spike note with the report that explains it (C2.16).
- Day/week shading with AVG fit arrow, channel, wave legs and the day readout card (C2.18-C2.19).
- Order lines for positions (solid) and pending orders (dashed), merged TP/SL labels with sums
  (C2.20); selected order focus with potential ladder and order zone (C2.21-C2.22); closed-trade focus
  (C2.23). Aurum: combined breakeven line.
- Order preview while the ticket is armed (Aurum). Bug B11.1, which Mulla also reported: today the
  line is drawn at price + the dollar amount. The fix draws it where the order's TP and SL will
  actually be: entry (ask for buy, bid for sell) +/- dollars / (lots x `value_per_lot`), since the
  amounts are per order, snapped to tick size, the same maths the bridge uses (`_level_from`). A unit test pins it:
  0.05 lots, $25 target, buy at 3,773.60 gives 3,778.600.
- Draggable stop and target lines (Mulla, 2026-12-09): an open position's TP and SL lines have a grip
  on their tag; dragging shows the new price and its "if hit" amount live, release applies it through
  `modify_sltp`, Esc cancels. Dragging the armed ticket's preview lines changes the ticket's TP/SL
  dollar amounts instead. Moving stops works while trading is locked (a lock blocks new orders only).
  A drop closer than the broker's stops level snaps back with a notice.

## Data and engine work

New or changed engine pieces (all computed off the UI thread, results in the snapshot):
- `anchors`: 24h change, today open (first H1 bar at/after local midnight), week open (Monday), yesterday
  high/low (B1.3-B1.5, C2.7).
- Spread tracker: rolling median of the last 600 spreads; state normal / wider (>= 1.3x) / wide
  (>= 2.0x) (B1.6).
- Calendar window for the chart: events importance >= 1 from the earliest loaded bar to now + 14 days,
  with actual/forecast/previous, refreshed every 5 min and when history loads (A0.9).
- Event reactions and stats: port `analytics.compute_event_reactions` and `event-stats` (ret 5m / 15m /
  1h / 4h, range 1h, surprise; blocks all / beat / missed / in line) into `src/reactions.rs`, cached in
  a new `event_reactions` table, recomputed after each calendar ingest (J9.x, I8.3, G6.4).
- Explain: port the glossary (plain names, region prefixes, what it is, why it matters) and
  `result_vs_forecast` text into `src/explain.rs` (I8.6, J9.4-J9.6).
- Digest: port the 7-day summary (G6.x) into `src/digest.rs`.
- Outlook: extend `estimate_swing` with the old lean (0.4 H1 trend + 0.4 H4 trend + 0.2 headline tone),
  the "why" sentence and the scheduled-news watch list (F5.x).
- Account: show margin block and day parts already in `AccountInfo`. Floating-at-midnight (B1.8d) needs
  a bridge addition (`order_calc_profit` at midnight close for carried positions).
- Book: pending orders, potential, risk, source, swap are already in `AccountTrade`; show them.
- History rows: open/close price, costs, closes, source already in `ClosedTrade`; show them; group by day.
- MCP status: `Aurum.exe --mcp` writes a heartbeat to `meta` every 15 s; the UI shows connected if
  newer than 45 s (B1.11).
- Candles: move to `Arc<Vec<Candle>>` in the snapshot so a frame does not clone ~10k rows.
- Persistence (Aurum addition): timeframe, overlay toggles, active tab, panel width in `config.json`.

Bugs to fix on the way (aurum-before.md B11): preview units (1), shared stale `draft_config` (2),
chart badge P/L differing from the list (3).

## Deliberate changes from the old app

Each is my proposal, for Mulla to confirm or overrule:
1. Positions and the release desk live in a dock under the chart instead of the side panel and a
   panel that pushed the chart up (fixed-slot rule, and they need the width).
2. Default tab Trade, not Outlook, because Aurum is a trading cockpit first.
3. Timeframes and overlays move from the top bar to a chart toolbar, so the top strip holds only
   market and account facts.
4. Old Outlook footer "Not financial advice." dropped; "Based on past price behaviour only." kept.
5. Order ticket keeps Aurum's armed switch, presets, Safe lot and counter-trend warning, and gains the
   old info columns (price, distance, if-hit per band; entry and spread cost; result note).
6. Settings persist (timeframe, toggles, tab); the old app persisted only two EMA flags.

## Testing

- Pure functions get unit tests: scale maths and nice steps, cursor-anchored zoom, price-axis drag,
  anchors, spread state, glossary and result text, reactions and stats, digest sentences, outlook lean,
  potential ladder, AVG fit and wave pivots, spike detection, session hours with DST, preview units.
- A `--demo` flag loads a fixed sample snapshot (positions, pending orders, history, news, guard state
  chosen by `--demo-state normal|cooldown|locked`) so every tab and state can be rendered with the
  existing `--dump-frame` and checked by eye without MT5.
- The fixed-slot rule gets a test: render each tab in demo mode with different data sizes and assert
  every slot's rect is identical.

## Settled after a builder's read (my calls, open to Mulla's overrule)

Architecture and data:
- Candles: an engine-owned `CandleStore` per timeframe with a generation counter; the UI asks for
  "load older" and "ensure range" over a channel. The snapshot carries `Arc`s for the active timeframe
  and M15. Per-frame maths (forming bar, EMA tail, VWAP) stays in the UI; one-shot work (reactions,
  digest, outlook, AVG fit and waves when a span is picked) runs in the engine.
- Backfill: first run and on demand fetch about 730 days for every timeframe through the bridge
  `rates` call with `start_utc` (as the old collector did), and raise the legacy `gold.db` seed cap.
  Without it the release desk would say "Not enough history" almost everywhere.
- Time: axis labels, Today, Week, the digest day split and History grouping use the configured
  `timezone_offset_mins`; sessions use each city's real zone with DST via the `chrono-tz` crate.
  Settings says which zone is in use.
- Bridge: add "floating at midnight" (`order_calc_profit` at the last M1 close before midnight for
  carried positions) so B1.8d is complete.
- Outlook: port the old maths in full (per-release variance, F5.9) so "right about 8 out of 10 times"
  stays true; the MCP tool keeps its fields and gains the new ones.
- Glossary and digest: generate golden strings from the old Python at `e0467b1` for a fixed sample and
  use them as unit-test fixtures.
- Headlines: the four RSS feeds stay; GDELT is out; the old "headline history starts..." line stays.
- Calendar scope: all five currencies, importance >= 2, for Coming up, All news and the chart (as the
  old app). The USD filter stays only for the Iron Guard news block and the radar caution.

Fixed slots in practice:
- Reserve the maximum: radar cautions 3 lines, guard status 1 line (soft warnings rotate in it),
  Outlook watch list 5 rows. Conditional buttons (Stop to entry, +SL) stay in place and are disabled
  when they do not apply. Position rows have one fixed height with "-" placeholders. Topic chips open
  their headlines in a pop-over. Expanding rows are allowed only inside a scroll area whose outer slot
  is fixed (release desk, digest).
- The Trade tab's fixed content scrolls as a whole on short windows; it has no list to squeeze since
  positions moved to the dock. The dock keeps a 160 px minimum.
- Tab and dock labels with counts reserve their width (`Orders 99`).
- Esc closes, in order: a pop-over, then menus, then disarms the ticket and re-locks closing. 1-7, R
  and double-click reset stay; the Settings text about double-click is corrected.
- Toasts (the current notice banner) float at the top of the chart and never push content; the ticket
  also keeps its last result in its note line.

Chart:
- Right offset: 30 future slots on a timeframe's first load (C2.3), 8 on "Go to latest". Future slots
  cap at 1440 bars (the parity list's rule), panning allowed to the last one. Bar spacing 3-40 px.
- Auto-fit margins apply only in auto mode; in manual mode news dots clamp to the plot top.
- Hit priority for a click (under a 4 px move): spike pill, then news dot, then candle.
- "Combined BE" is renamed "Avg entry", since it ignores swap and commission.
- Session overlap stripes are painted as clipped diagonal lines. Volume sits in the same plot, bottom
  15%, no axis.
- Arrows and triangles (▲ ▼ ◆ →) are painted as shapes, not font glyphs.

Trading:
- Ticket keeps Aurum's defaults and presets (0.05 lots, TP $5, SL $35) and gains "Any" (1-20).
- The lock overlay holds the override controls with today's exact strings, including "Already
  overridden once today". Only Locked and Cooldown get the overlay; soft warnings use the status line.
- "Close all" includes pending orders, as before. Iron Guard rules do not change.
- Spread: the relative state (1.3x / 2.0x of the median since Aurum started) colours the strip and
  pop-over; `max_spread_warn` still feeds the radar and guard.
- Sounds stay as Aurum's `sound.rs`.
- MCP pop-over text: "An AI client has the Aurum data server open" instead of naming Cursor.
- History: 7 days default, grouped by day, cap 1000 rows with "Showing the latest N of M".
- Fonts: Semibold registered as its own egui family and used for strong text.
- `--demo` uses a generated sample (no bridge, no engine threads) plus `--demo-open
  popover|desk|ticket|...` for screenshots; a `SlotRegistry` records named slot rects for the test.
- Config: one draft re-synced on save and on external changes (fixes B11.2); UI state (timeframe,
  toggles, tab, widths) saved in a separate `ui_state` section, so it never touches guard rules.

## Open questions for Mulla

1. Build by helpers (a fresh builder and reviewer per phase) or by me with one review at the end?

Answered on 2026-12-09: draggable stop and target lines are in; drawing tools stay out; system fonts
instead of downloading any.
