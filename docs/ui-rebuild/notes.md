# Build notes

Interfaces, names and deviations each phase leaves for the next.

## Phase 1

### Screenshots (every phase)

- `--dump-frame` opens its window at (-20000, -20000), out of the taskbar and without focus, and
  does not read or write the saved window position, so a screenshot run never flashes a window at
  whoever is using the PC (Mulla, 2026-12-09). Keep it that way; do not add visible test windows.
- Batch screenshots into one script run rather than many separate launches. Always pass
  `--demo` (any `--demo-*` flag implies it).
- Flags: `--demo`, `--demo-state normal|cooldown|locked`, `--demo-open <popover-id>|desk|ticket`,
  `--tab trade|history|guard|market|news|settings`, `--dump-frame <file.ppm>` (PPM, 12th frame).

### Where things live

- `src/ui/theme.rs`: every colour, size and number format. Surfaces `BG_BASE`, `BG_PANEL`,
  `BG_CARD`, `BG_RAISED`, `BG_POPOVER`, `BG_HOVER`, `BORDER`, `BORDER_POPOVER`, `CHART_GRID`,
  `SCRIM`; text `TEXT`, `TEXT_SECONDARY`, `TEXT_MUTED`, `TEXT_ON_ACCENT`; roles `GOLD`, `UP`,
  `DOWN`, `WARNING` and tints `GOLD_BG`, `UP_BG`, `DOWN_BG`, `WARNING_BG` (16% over the card, via
  `mix`); series `EMA20`, `EMA50`, `VWAP`, `NEWS_BIG`, `NEWS_MEDIUM`. Type scale `FONT_SMALL` 12,
  `FONT_BODY` 13, `FONT_TITLE` 15, `FONT_PRICE` 22; fonts `font(size)`, `font_semibold(size)`,
  `font_numbers(size)`. Spacing `SPACE_XS/S/M/L` (4/8/12/16), `CARD_PADDING` 14, `RADIUS_S/M`
  (6/8), `CONTROL_H` 28. Layout `TOP_STRIP_H` 56, `TOOLBAR_H` 40, `ACCOUNT_STRIP_H` 52,
  `TAB_BAR_H` 40, `DOCK_DEFAULT_H` 260, `DOCK_MIN_H` 160, `PANEL_DEFAULT_W` 380,
  `PANEL_MIN_W/MAX_W` 360/480.
- Formatters: `fmt_price` "3,773.46", `fmt_level` "3,773.460", `fmt_money` "$1,234.56" /
  "−$1,234.56", `fmt_signed_money` "+$1.00" / "−$1.00" (a value rounding to zero is "+$0.00"),
  `fmt_signed` "+1.25", `fmt_duration` (countdown, "3m 05s"), `fmt_duration_short` ("45s", "12m",
  "1h 5m", "2d 3h"), `fmt_age` ("5m ago"). Minus is `theme::MINUS` (U+2212); unknown values show
  `theme::PLACEHOLDER` ("-").
- `src/ui/fonts.rs`: `install(ctx)` loads `segoeui.ttf` / `seguisb.ttf` (and `consola.ttf` only if
  Segoe UI digits are not tabular; on this PC they are, so numbers use Segoe UI). Families:
  `Proportional`, `Name("semibold")`, `Name("numbers")`; `Monospace` = the numbers fonts, so
  `RichText::monospace()` gets tabular digits.
- `src/ui/widgets.rs`:
  - `slot(ui, name, size, |ui| ..)`; `SlotRegistry::{begin_frame, record, current, get, names}`.
    Slot names are dotted paths (`top.price`, `panel.account.equity`, `dock.body`). Record every
    new fixed region with `slot` or `SlotRegistry::record` and the slot test covers it.
  - `card`, `card_frame`, `tinted_frame`.
  - Pop-overs: one open at a time, by string id. `popover(ctx, id, anchor_rect, width, |ui| ..)`,
    `toggle_popover`, `set_open_popover`, `open_popover`. Closes on a press outside it or its
    anchor, and on Esc.
  - `handle_escape(ctx) -> Escape` implements the Esc order (pop-over, then egui popup, else
    `Unhandled`); the shell calls it once per frame. **Build menus as a `popover` or an egui popup
    (`Memory::open_popup`)** so Esc sees them.
  - `overlay(ui, id, rect, |ui| ..)`: scrim over a section, in the same layer and registered after
    it (call it after drawing what it covers); it blocks clicks, drags and hovers to what is under
    it, and wheel scrolling still reaches a scroll area around it (both tested; Phase 6).
  - `segmented(ui, size, &mut value, &[(v, label)])`, `switch(ui, &mut bool)`.
  - Stepper: `StepRule::lots(volume_step, volume_min, per_order_cap)`, `StepRule::dollars()`,
    `rule.apply(value, steps)`, `rule.describe(steps)` (tooltip, e.g. "Add 0.05 lots"),
    `stepper(ui, id, &rule, &mut value, value_width) -> bool` (true when a button was pressed,
    even at a clamp, so the caller turns the TP/SL band on). Tests pin 0.05 + (+5) = 0.10,
    0.01 + (−5) = 0.01, $25 + (+1) = $26.
  - `two_step_button(ui, id, enabled, |armed| Button) -> bool` (3 s window, 400 ms guard; pure
    core `two_step_click`). The dock's close buttons use it; "Done for today" keeps its own 4 s.
  - `stat_cell`, `progress_bar`, `pill` (sized to its text, never stretched), `dot`, and painted
    `triangle_up`, `triangle_down`, `diamond`, `arrow`.
  - Items not used yet carry `#[expect(dead_code, ...)]` (or `cfg_attr(not(test), ...)` when tests
    use them). When your phase uses one, rustc warns "unfulfilled lint expectation": delete that
    attribute.
- `src/ui/test_support.rs` (tests only): `Harness::new(size)`, `run(events, |ctx| ..)`,
  `frame(|ui| ..)`, `click_after(|ui| -> Pos2)`, `press_key(key, |ui| ..)`.
- `src/ui/shell.rs`: the window. `Shell::new(UiState, Option<OpenAtStart>)`, `show(ctx, engine)`,
  `flush_ui_state(engine)` (on exit). `DockTab::{Orders, ReleaseDesk}`. Account strip cells open
  pop-overs `balance`, `equity`, `margin`, `today`, `open` (`ACCOUNT_POPOVERS`). Notices are a
  floating toast at the top of the chart (8 s). The slot test lives here.
- `src/ui/cockpit.rs`: tab bodies as before, `render_tab` dispatches on `DeskTab`
  (`Trade, History, Guard, Market, News, Settings`; `id()`, `from_id()`, `label()`, `ALL`) and
  `render_orders` is the dock's Orders body. `CockpitState::disarm()`, `sync_draft(snap)`.
- `src/ui/topbar.rs`: `render_top_strip` (brand, price, session, guard chip in fixed slots) and
  `toggle_chip`. `src/ui/chart.rs` gained `render_toolbar`, `ChartState::reset_view`,
  `TIMEFRAME_LABELS`.
- `src/demo.rs`: `snapshot(DemoState, now) -> LiveSnapshot` (pure; 3000 bars on each timeframe,
  bid 3,773.46 / ask 3,773.60, 3 positions, 2 pending orders, 14 closed trades, 8 calendar events,
  18 headlines). `positions(now, n)` and `headlines(now, n)` build bigger samples. The guard state
  comes from the real `update_and_snapshot` on an in-memory DB; the sample config sets
  `allow_override = true` so the override strings render.
- `src/engine.rs`: `Engine::demo(snapshot)` (no threads, in-memory DB, `Mt5Bridge::disabled`),
  `is_demo()`, `DEMO_REFUSAL`. Every action returns `Result<(), String>` and refuses with
  `Err("demo")` in demo mode: `place_orders`, `close_tickets`, `move_to_breakeven`,
  `set_position_sltp`, `lock_for_today`, `try_override_lock`, `done_for_today`,
  `save_new_config`, `set_history_days`, `trigger_install_services`, and the new
  `launch_mt5_terminal` and `save_ui_state`. Add the same `self.ensure_live()?` to any new action.
  `place_orders` also returns the guard's refusal as `Err`, `save_new_config` a write failure.
- `src/config.rs`: `UiState { timeframe, overlays: ChartOverlays, tab, dock_height, panel_width }`
  in the `ui_state` section of config.json; `load_ui_state`, `save_ui_state`. `ChartOverlays`
  moved here from chart.rs. `save_config` keeps the `ui_state` section and `save_ui_state` keeps
  the rest; both lock one mutex and write through a temp file + rename. `save_ui_state` refuses
  to touch a file that is not valid JSON. `ConfigDraft { edit, .. }`: `new`, `sync(live)` (every
  frame; untouched fields follow the live config), `saved()` after a successful save.

### Deviations from the plan

- Account strip cells already open small pop-overs listing the `AccountInfo` facts that exist
  (needed to exercise `popover` and `--demo-open <id>`). Phase 5 replaces their content with
  B1.8a-e.
- The top strip still holds today's session pill (the design's strip has no such item); Phase 5
  decides. The guard chip keeps today's ALL-CAPS text.
- "Go to latest" calls today's reset (offset 10 bars, 9 px); Phase 2 makes it 8 bars.
- The lock panel still replaces the ticket inside the scrolling Trade tab (it is not yet an
  overlay); pending orders are not listed in the dock yet; the legend strip does not exist yet.
  These are Phase 2 and Phase 6 work; the widgets they need exist.
- Old content now uses the type scale (nothing under 12 px). In the 380 px panel the old ticket's
  lots row and Go button run a few px past the panel's right edge (clipped, still clickable). The
  Phase 6 ticket replaces them.
- `fmt_duration_short` / `fmt_age` carry a remainder that rounds up ("2h", never "1h 60m"), which
  the old JS did not.
- `Mt5Bridge` gained a `disabled` flag checked in `call` and `spawn_proc` (defence in depth for
  demo mode). No other bridge or Iron Guard behaviour changed.

## Phase 1 review (main session)

Fixed: unknown or malformed flags now exit 2 (ea7d1b3); `OpenAtStart::parse` returns `None` for an
unknown id, so a phase that adds pop-overs must add their ids there. The demo refusal test no longer
calls `done_for_today(true)`, `launch_mt5_terminal` or `trigger_install_services`.

Minor findings left for later phases (from the Phase 1 review):
- Phase 5: a pop-over closes on any press outside its own area, so a dropdown or area opened from
  inside one (the "More" pop-over, menus) closes its parent. Handle child areas.
- Phase 6: `widgets::overlay` swallows wheel scrolling, so the Trade tab cannot scroll as a whole
  while the pointer is over the lock overlay on a short window. Let wheel events through.
- Phase 4: the chart colours big news with `DOWN`; use `NEWS_BIG`.
- Final pass: `fmt_duration_short` / `fmt_age` give "24h" and "24h 0m ago" (should roll to days);
  the config write has no `sync_all` before the rename; shrinking the window overwrites the saved
  dock height; an unknown saved timeframe leaves the chart empty (fall back to M1).

## Phase 2

### Where things live

- `src/candles.rs`: `CandleStore` (engine-owned, one contiguous run per timeframe, a
  `generation` that changes when a run is replaced wholesale: `replace`, `reload`;
  `merge_within` for gap bars inside the run), `ChartCandles` (what the snapshot carries:
  `tf`, `generation`, `bars` and `m15` as `Arc<Vec<Candle>>`, `older_exhausted`),
  `CandleRequest::{Older, Range}`, `serve` (walks back one 2,000-bar window at a time, SQLite
  when it holds the window whole, else the bridge through `RatesSource`; stale generations
  dropped), `catch_up` (SQLite up to now from the newest saved bar, 2,000-bar chunks), `sync`
  (catch_up plus the merge into the store, dropped if the run was replaced meanwhile),
  `backfill` (730 days back), `fill_gaps` and `closure_explains` (holes, below),
  `learn_weekend_trading`, `CHUNK_PAUSE`, `live_bar` (C2.5 forming bar), `merge`, `tf_seconds`
  (the one copy; demo and chart use it). Tests use a `FakeBroker` (closures, a served symbol,
  a hook inside each call, the bridge's 5,000-bar refusal).
- `LiveSnapshot.candles` is gone; `LiveSnapshot.chart: ChartCandles` replaces it. The radar
  reads the store directly. `Engine::select_timeframe(tf) -> ChartCandles` (sync, allowed in
  demo), `load_older(tf)`, `ensure_range(tf, from, to)` (both refused in demo; `ensure_range`
  has no caller yet: Phase 3 calls it for day shading and closed-trade focus, then deletes its
  `expect(dead_code)`). `Engine::demo(snapshot, store)`; `demo::engine(state, now)` and
  `demo::candle_store(now)` build both.
- Bridge: `Mt5Bridge::fetch_rates_range(tf, from, to) -> Rates { symbol, rows }` (`rates`
  with `start_utc` and `end_utc`, both required now) replaces `fetch_rates`; `parse_rates`
  accepts only `connected: true` with a symbol and well-formed rows. The Python `rates`
  raises for "not connected" and a failed `copy_rates_range` (never an empty answer), names
  the symbol it served, and refuses a window wider than `MAX_RATES_BARS` (5,000); its `count`
  form is gone.
- `db.rs`: `candles_before(tf, before, floor, limit)`, `first_candle_time`, `candle_times`;
  `upsert_candles(symbol, tf, rows) -> Result` (refused unless SQLite's candles belong to
  `symbol`), `use_candle_symbol`, `candle_symbol`, `set_candle_meta(symbol, key, value)` (same
  check). The legacy seed copies every candle of the last 730 days (was 5,000 rows per
  timeframe), and only into a database that never recorded a candle symbol.
- `meta` keys for candles, all under `candles.` so a symbol change clears them together:
  `candles.symbol`, `candles.backfill_reached.<tf>`, `candles.gaps_checked.<tf>`,
  `candles.trades_weekends`. Add any new candle bookkeeping key under the same prefix.
- `src/ui/chart/`: `mod.rs` (`ChartState`, `render_chart -> ChartOutput { wants_older, action }`,
  grid, candles, volume, price tags, crosshair, HUD, "A" button), `scale.rs` (`TimeScale`,
  `PriceScale::{Auto, Manual}`, `PriceMap`, `auto_fit`, `future_slots`, constants),
  `ticks.rs` (`nice_step`, `price_ticks`, `time_ticks`, `bar_countdown`, `crosshair_label`),
  `frame.rs` (`BarView`, `ChartFrame`, `tag_rect`), `toolbar.rs` (`render_toolbar`, EMA menu,
  `render_legend`, `Trend`, `ema_cue`, `CHART_POPOVERS`), `overlays/` (below).
- `ChartOverlays.show_legend` (default on). Theme: `SESSION_SYDNEY/TOKYO/LONDON/NEW_YORK` (old
  colours), `PRICE_AXIS_W` 76, `TIME_AXIS_H` 26, `CHART_LEGEND_H` 24, `fmt_count`.
- Keys: R = first-load view, A = price auto, double-click plot = Go to latest. Settings still
  lists only R and double-click; Phase 7 adds A when it corrects that text.

### The overlay interface (for Phase 3 and 4)

- An overlay is a function of `&ChartFrame` called from one of the passes in
  `overlays/mod.rs`: `paint_under` (after the grid, before volume and candles),
  `paint_over` (after candles, before tags, crosshair and HUD), `interact(ui, &f, &mut
  OverlayState) -> Option<ChartAction>` (pointer input). Add the new overlay's call there;
  delete the matching `legacy::` call when it replaces one.
- Geometry: `f.plot`, `f.price_axis`, `f.time_axis`. Transforms: `f.x(index)`,
  `f.index_at(x)`, `f.x_of_time(t)` (any UTC time: inside a bar, pinned to the bar end in a
  weekend gap, extrapolated into future slots and before the first bar),
  `f.time_of_index(i)` (future slots included), `f.y(price)`, `f.price_at(y)`,
  `f.price.lo/hi`, `f.time.bar_spacing`. Visible bars: `f.first_bar..=f.last_bar` (always
  valid indices). Data: `f.bars` (`get`, `len`, `last`, `index_at_or_before`,
  `index_containing`), `f.snap`, `f.overlays`, `f.tf`, `f.bar_secs`, `f.tz_offset_secs`,
  `f.ema20/ema50` (empty when the EMA toggle is off). Painters: `f.painter` (clipped to the
  plot), `f.axis_painter` (price axis), `f.axis_tag(y, text, bg, fg)` for a price tag.
- Pointer: `f.hover` is the pointer over the plot. To take input, register a rect with
  `ui.interact(rect, id, sense)` inside `overlays::interact`: it runs after the chart registered
  its plot / axis responses, so egui gives the overlay's rect the press and the chart does not
  pan (tested: `an_overlay_rect_registered_after_the_chart_takes_the_drag`).
- State and actions: drag state goes in a field of `overlays::OverlayState`
  (`ChartState::overlay_state`, kept across frames). What the overlay wants done it returns
  as a `ChartAction` (today `SetPositionSltp { ticket, sl, tp }`; add variants as needed);
  `render_chart` passes it out in `ChartOutput::action` and `shell.rs` turns it into the engine
  call (`engine.set_position_sltp`, which reports the result in a notice). The test-only
  `overlays::probe` overlay shows the whole path (drag kept across frames, action on release,
  no pan: `an_overlay_keeps_its_drag_across_frames_and_its_action_reaches_the_caller`); Phase 3
  replaces it with the real TP/SL grips (and then drops the `expect(dead_code)` on
  `SetPositionSltp`).

### Screenshots

- `--tf 1m|5m|15m|30m|1h|4h|1D` (or `M1`..`D1`), `--demo-chart
  spacing=<px>,offset=<bars>,price=<lo>:<hi>,pointer=<x>:<y>` (implies `--demo`; any key may be
  left out). `--demo-open ema` opens the EMA menu. The pointer is injected each frame through
  `App::raw_input_hook`.
- PPM to PNG: no Pillow on this PC; a 40-line zlib/struct converter does it (Phase 2 kept it in
  its scratchpad, not in the repo).

### Deviations and things to know

- `R` now resets to the first-load view (140 bars + 30 slots, price auto); double-click and
  "Go to latest" keep the zoom and set the offset to 8 (design). Changing timeframe always
  gives the first-load view and auto price (the old app reset everything on a timeframe
  change).
- `load_older` dedupes per oldest bar: one request per (timeframe, generation, oldest bar). A
  request that failed (bridge down) is not retried until the timeframe or the oldest bar
  changes; `older_exhausted` stops it for good.
- The 15 s sync (`candles::sync`) replaces its whole run with the newest 3,000 bars after an
  absence of more than 3,000 bars (instead of holding everything since). The first sync after
  start no longer refetches the last 1,500 bars by count: it catches up from the newest saved
  bar.
- The legacy seed copies about two years in one transaction on first launch, synchronously in
  `Engine::start` (a few seconds once, if the old gold.db holds that much).
- The legend strip leaves out whole items that do not fit (never cut mid-word): at the
  default 1520 px window on 1m/5m (with "15m EMA" shown) "buy price (ask)" and the hint are
  left out. Phase 3 or the final pass may shorten labels or let the strip scroll.
- For Phase 3: the legacy session tints look far stronger than their alpha (5-8) suggests,
  because `Color32::from_rgba_unmultiplied` premultiplies in gamma space. Use
  `color.gamma_multiply(0.12)` (as volume does with 0.28) for the design's 12% / 20% fills.
- The demo's H4 and D1 bars are aligned to UTC multiples of the bar; live MT5 bars may open at
  the broker's midnight. `live_bar` keeps the series' own alignment, so both work.

### Fix pass after the Phase 2 review (e90737d..d6a782a)

- No empty history from a terminal that cannot answer: the bridge raises for "not connected"
  and for a failed copy, so nothing is marked done while MetaTrader 5 is closed. History ends
  (backfill marks its floor, `older_exhausted` is set) only after `HISTORY_END_SECS`, a week,
  of empty windows from a connected terminal, because a weekend, a holiday or a hole in the
  terminal's history leaves a 2,000-bar M1 window (33 hours) empty too. If a real terminal
  answers a range before its earliest bar with `None` rather than an empty array (not checked
  against a live MT5), history is simply never marked exhausted: one failing call per run.
- One symbol per store: SQLite records `candles.symbol`; a symbol change (Settings or the
  bridge's auto-detect) deletes the candles and every `candles.*` key in one transaction and
  reloads the empty store under the store's lock; writes of another symbol's bars or
  bookkeeping are refused. A database from before this fix keeps its candles for the
  configured symbol. Switching back and forth refetches; that is the price of the simple rule.
- Holes: a hole is missing time that `closure_explains` does not explain: up to 90 minutes is
  any symbol's daily break; a weekend (missing span inside Friday 18:00 to Monday 02:00 UTC)
  only for a symbol that does not trade at weekends. `learn_weekend_trading` asks once per
  symbol for one H1 Saturday (XAUUSD247 trades 24/7, most brokers' gold does not) and keeps the
  answer in `candles.trades_weekends`; until then weekends count as holes (asked for, never
  missed). A window is served from SQLite only when its bars join their neighbours without a
  hole; otherwise it comes from the bridge (or, with the bridge down, only the part that joins
  the bars above). `fill_gaps` asks the bridge for each hole once: `candles.gaps_checked.<tf>`
  keeps how far the check got, so a hole the broker cannot fill either (a holiday, an outage)
  is not asked again and later runs only look at newer bars. Neither a 24/7 nor a
  weekday-only symbol can refetch forever.
- History upkeep (engine loop 4): after a sync reaches the bridge, `keep_history` learns
  weekend trading, then per timeframe (daily first) backfills and fills holes. It runs until
  it completes for the current candle symbol, again after a symbol change, and 5 minutes
  after a failure (`HISTORY_RETRY`); the `meta` bookkeeping lets each run resume where the
  last stopped.
- Bridge traffic and order latency (fault 6): every history request (`load_older`,
  `ensure_range`, backfill, catch-up, gap fill) goes through windows of at most `CHUNK_BARS` =
  2,000 bars, with `CHUNK_PAUSE` = 100 ms between bridge calls; the bridge itself refuses
  more than 5,000. Measured on this PC with the fake terminal: 4.8 ms of bridge time for a
  2,000-bar M1 chunk (numpy structured array to JSON, 76 KB; 12 ms for 5,000), 0.58 ms to
  parse the 104 KB reply in Rust (release). `copy_rates_range` in a real terminal adds its own
  time, not measured (no live MT5 may be used). So a chunk holds the bridge for well under
  100 ms and history uses a small share of it. On top, `TradeFirst` in `mt5.rs`: a
  `place_orders`, `close_trades` or `modify_sltp` call registers before it asks for the
  bridge, and a `rates` call waits while one is registered, so an order waits at most for the
  call already holding the bridge. Ticks and desk reads are not held back (they were not the
  problem, and an order still queues behind at most one of them). Chose a counter over a
  priority queue: it needs no change to how every other call takes the bridge.
- One request may return a little more than asked: `load_older` stops after the window that
  reaches 2,000 bars, `ensure_range` after the one that reaches 20,000.

## Phase 2 review (main session)

Fixed in the fix pass (d6a782a..0490858): empty `rates` replies as errors, history end only after
7 days of genuinely empty windows, gap filling, per-symbol candle store, bounded 2,000-bar chunks,
trades before history (`TradeFirst`), and the overlay interface (`interact` gets `&mut OverlayState`
and returns `Option<ChartAction>`).

Minor findings left (from the Phase 2 review):
- Phase 3: while scrolled back, the view drifts one bar left each time a new bar arrives
  (`right_offset` counts from the newest bar, scale.rs). Lightweight Charts shifts only when the
  newest bar is on screen. Fix it with the drag work, since dragging lines needs a stable view.
- Phase 3: no test covers double-clicking the price axis, the A key, or "Go to latest".
- Final pass: `publish_chart` writes the snapshot after releasing the store lock, so an overlapping
  sync can briefly overwrite freshly loaded older bars (engine.rs `publish_chart`); edge time labels
  are cut in half (chart/mod.rs, no edge skip like the price axis); at 1520 px on 1m/5m the legend
  drops "buy price (ask)" and the hint; an auto-detected symbol change deletes candle rows inside the
  desk loop (tick stall not measured).

## Phase 3

### Where things live

- `src/sessions.rs` (chrono-tz): `City` (`name`, `hours` 08-17 local, Tokyo 09-18, `row`),
  `session_on(city, local date)` (none on the city's own Sat/Sun), `bands(from, to)`,
  `segments(bands)` (split into parts with one set of open cities; neighbours with the same set
  joined), `now_text(now, tz_offset_secs)` ("Now Sydney + Tokyo · Sydney closes 13:00 · London
  opens 15:00"; a time on another local day gets its weekday). Phase 5 can use it for the top
  strip's session item.
- `src/order_math.rs`: `Level::{Target, Stop}`, `snap_to_tick`, `level_for_amount(buy, lots,
  entry, dollars, level, value_per_lot, tick)` (the bridge's `_level_from`: entry +/- dollars /
  (lots x value_per_lot), snapped), `amount_at`, `check_stop_distance` (a buy closes at the bid,
  a sell at the ask; the level must be on its own side and at least `stops_level_usd` away).
  **Phase 6's ticket should take its band prices from `level_for_amount`** so ticket and chart
  agree.
- `src/ui/chart/overlays/`: `mod.rs` (passes, `ChartFocus`, `Drag`, `OverlayState { drag, grips
  }`, `ChartAction`), `sessions.rs`, `series.rs` (EMAs, 15m EMA, VWAP), `levels.rs` (Yday /
  Today high and low from the radar), `day.rs` (`ChartSpan`, shading, fit drawing, readout card),
  `dayfit.rs` (pure: `fit_day`, `swing_pivots`, `day_waves`, `percentile`), `order_lines.rs` (pure:
  which lines, labels, merging, ladder `potential_prices` / `move_profit`, preview
  `preview_amount`, `live_profit`), `orders.rs` (painting, tags, zone, grips), `draw.rs`
  (`hline`, `label`, `fat_arrow`, `thin_arrow`), `news.rs` (the old news markers and banner,
  unchanged, for Phase 4 to replace). `legacy.rs` is gone.
- Order of passes in `render_chart`: `overlays::interact` first (so a drag is drawn where the
  pointer is this frame), then grid, `paint_under`, volume and candles, `paint_over`, tags,
  crosshair, HUD.
- `ChartFrame` gained `now`, `focus`, `span`, `preview`; `BarView::position_of_time` (the logical
  position of any time; `x_of_time` uses it).
- `ChartState` gained `focus: Option<ChartFocus>` and `span: Option<ChartSpan>` (pub; set them
  from anywhere), plus private bookkeeping (`zoomed_to`, `range_asked`, `newest`).
  `ChartFocus::toggle(&mut slot, pick)` is a row click (again clears). `ChartSpan::today`,
  `yesterday`, `this_week` (configured offset). **Phase 5's Today/Week chips and Phase 7's daily
  summary set `shell.chart.span`**; the card's × clears it (`ChartAction::ClearSpan`, handled
  inside `render_chart`).
- `ChartOutput` gained `wants_range: Option<(from, to)>`; the shell calls
  `engine.ensure_range` (its `expect(dead_code)` is gone).
- `ChartAction`: `SetPositionSltp { tickets, sl, tp }` (one price for every position on a merged
  line; the shell calls `engine.set_positions_sltp`, one notice for all; see the fix pass),
  `SetTicketAmount { level, dollars }`
  (`CockpitState::set_amount`), `Refused(text)` (shell: `engine.set_notice(text, true)`),
  `ClearSpan`.
- `cockpit::render_tab` and `render_orders` take `&mut Option<ChartFocus>`; dock rows (gold
  border when selected) and History rows (gold tint) toggle it. Phase 6/7 rebuild those rows and
  keep the toggle.
- Theme: `TARGET` (sky, TP lines), `LEVEL_HIGH` / `LEVEL_LOW` (the old pink/green); stops use
  `WARNING`.

### Behaviour worth knowing

- Sessions show on every timeframe (since the fix pass; a session too narrow for its name gets
  no caption row). Layout from the plot top: HUD (8), "Now" chip (36), caption rows (70, 86), cards from
  `sessions::BELOW_CAPTIONS` (100). The day readout card sits there at the left.
- Order tags sit at the plot's right edge, prices on the axis (3 dp); both columns are stacked
  by `labels::stack` (see the fix pass), so a merged or nearby line never hides another. Draggable tags
  carry three grip bars. Only positions move: a merged line with pending orders on it moves its
  positions only; a line with only pending orders has no grip.
- Dragging: the line follows the pointer (keeping where it was grabbed), snapped to the tick;
  its tag reads "TP 3,778.000 · if hit +$74.00". Release checks every position on the line with
  `check_stop_distance` against the live bid/ask; a refusal snaps back with a red notice. Esc
  cancels (the shell skips its own Esc handling while `overlay_state.is_dragging()`). Nothing
  checks the guard: moving stops works while locked (design).
- Preview grips: the ticket amount is the dragged distance in whole dollars, at least $1; while
  dragging, the line sits where that rounded amount puts it.
- "Avg entry" is drawn per side with two or more positions on it ("Avg entry buy · 0.10
  lots"); Aurum's old line needed every position on one side.
- Merged SL lines carry the summed risk too ("SL ×2 −$74.00"); the old app showed only the
  count.
- Entry-line P/L is `order_lines::live_profit` (move to bid/ask in cents plus swap), the same
  figure the dock shows today.
- Zoom: a closed-trade focus (pad max(6 bars, 20% of max(12 bars, span))) and a span (pad
  max(4 bars, 6%)) zoom the view once per timeframe and set price auto; if the bars are not
  loaded the chart asks for `from - 8 bars .. to + 8 bars` once and zooms when they arrive
  (`older_exhausted` zooms with what there is). Order focus does not zoom (as the old app).
- New bars: `TimeScale::on_new_bars` keeps a scrolled-back view still (Phase 2 review item).

### Screenshots

- `--demo-chart` gained `focus=order|closed` (first position / newest closed trade) and
  `span=today|week|yesterday`. `spacing`, `offset` and `price` now set the view only when one of
  them is given (otherwise the first-load view, so focus and span can zoom).
- Demo runs no longer carry egui memory (panel sizes, scroll offsets) from one run to the next:
  the creator clears it and `persist_egui_memory` is false in demo mode. A stale demo
  `app.ron` had scrolled the dock in one batch.
- The commands used: `--demo --tf 15m --demo-chart spacing=5,offset=90` (sessions), `--tf 1m
  --demo-chart price=3758:3786` (order lines), `... price=3758:3792,focus=order` (ladder and
  zone), `--tf 5m --demo-chart focus=closed --tab history`, `--tf 15m --demo-chart span=today`,
  `--demo-open ticket --tf 1m --demo-chart price=3758:3786` (preview), `--tf 1h --demo-chart
  span=week`.

### Deviations

- Demo data: the first two positions share target 3,775.20 and stop 3,763.20 (as a batch does)
  so merged lines show; the sell's target and the fourth template's target moved to the right
  side of the price; closed trades enter at their M1 bar's close.
- The plan says EMA/VWAP/levels "as tagged lines"; only the four high/low levels carry tags
  (EMA values are in the HUD, as the old app had no EMA labels).
- `ChartAction::SetPositionSltp` carries a ticket list (merged lines), not one ticket.

### Fix pass after the Phase 3 review (1f465f8..011807c)

- **Label board** (`src/ui/chart/labels.rs`, `ChartFrame::labels`). Every price-axis tag goes
  through `f.axis_tag(..)` or `f.labels.axis_tag(AxisTag {..})`: bid (with countdown), ask,
  crosshair, order lines, levels, ladder are one column, stacked by `stack` (weighted 1-D
  push-apart: `WEIGHT_TAG` 1, ask 4, bid `WEIGHT_PRICE` 8, a dragged line `WEIGHT_HELD` 20, the
  crosshair `WEIGHT_POINTER` 200, so it stays at the pointer) and painted last, above the grid's
  price labels; a grid label under a tag is skipped. Tags far from free room drift from their
  price (as on TradingView); the line itself stays exact.
- In-plot order of `render_chart` / `overlays::paint_over`: lines (series, levels, day fit,
  order lines, news, bid/ask, crosshair) -> furniture that reserves its rect (HUD via
  `hud_rect`, "Now" chip, readout card) -> labels by priority: right-edge column (order tags +
  "Buy (ask)", `orders::column`), session captions (name in the middle or the first free place
  along it, rule broken around anything placed: `free_spans`), level names (`place_along`, slid
  right past the chip/card), day-fit labels and the zone amount (`place` with up/down
  candidates). A label with no free place is left out. **Phase 4's news names, dots and banner
  must take their places from `f.labels` the same way** (news.rs still paints freely).
- Grips: `Drag::Pressed` until the pointer moves `DRAG_START_PX` (4 px) — egui starts a
  drag-only widget's drag on the press, so a click used to end a "drag" and send a modify per
  position. A drop asks only for positions whose level changes after tick snapping (`None` when
  none do); a preview drop that keeps the amount sets nothing.
- A focused order is left out of the merge: its own TP (gold) and SL (2 px) are lines whose grips
  move only it; the others stay merged ("TP ×N" moves all N when nothing is focused).
- Draggable lines off the visible price range keep their tag, pinned to the plot edge, so they
  can be grabbed and a drag past the edge goes on (the tag reads the landing price). The auto
  price range is not stretched to them (stretching it during a drag would grow it every frame the pointer sits past the edge; not built).
- `Engine::set_positions_sltp(tickets, sl, tp)` replaced `set_position_sltp`: one background
  run, requests one after another, one notice from `sltp_notice` ("Moved TP on 2 positions." /
  "Moved TP on 1 of 2 — #51000101: Invalid stops"). The bridge answers 10025 "No changes" on
  `modify_sltp` as success (placement keeps its strict check).
- `ensure_range` asks are keyed on the selection (`RangeAsked`: zoom key + generation), retried
  after 10 s, then doubling to 5 minutes.
- `CockpitState::order_lots(volume_step)` is the one half-up lots snap; the ticket and the
  preview both use it, and invalid lots draw no preview. **Phase 6's ticket keeps using it.**
- The 15m EMA applies the live bid with `candles::live_bar` (a new 15m bar once the last
  closed), as the old `liveEmaRead`.
- Readout card: the candle count is its own row; the footer is "High $x · low $y".
- Sessions on 1D at the widest zoom: `bands` over 414 days took 13 ms in a debug build (called
  twice a frame); release not measured.
- Screenshots: only through `tools/hidden-shot.ps1` (plan, Global constraints).

## Phase 4

### Where things live

- `src/explain.rs` (port of the old `explain.py`): `describe(name, currency) -> Described
  { plain_name, what_it_is, why_it_matters }`, `region`, `fmt_value(v, unit, multiplier)`
  (units as Aurum stores them: `percent`, `currency`, `job`, ... lower case),
  `result_vs_forecast(&CalendarEvent) -> Option<(label, sentence)>`, `result_text`,
  `gold_move(v, "hour")`, `history_sentences(&EventStats)`, `short_name` (the chart's).
  **Phase 7** uses `gold_move` (All news reaction line) and `history_sentences` (Coming up);
  both carry `expect(dead_code)` until then: delete it when used.
- `src/reactions.rs` (port of `compute_event_reactions`, `event_reaction_stats`, `_dist`):
  `Reaction`, `Series`, `pick_series`, `react`, `surprises`, `compute` (whole series),
  `refresh(db, now)` (the `event_reactions` table: a release is re-read, from a window of
  bars around it, when it has no settled 4-hour move or M1/M5 bars were saved inside its window
  since the last pass; surprises recomputed; only changed rows written), `Dist`, `DistBlock`, `EventStats { samples, all, beat, missed, in_line }`,
  `dist`, `event_stats`, `round_dp` (Python's `round`). Sums are numpy's pairwise sum
  (`np_sum`), as pandas' mean and std.
- Golden fixtures: `tests/fixtures/make_news_golden.py <backend dir> tests/fixtures` writes
  `explain_golden.json` (the old `explain.py` run as is, numpy and its siblings stubbed) and
  `reactions_golden.json` (numpy/pandas are not installed, so the analytics are transliterated
  in the script; inputs are in the fixture). Tests parse them with serde_json's
  `float_roundtrip` (a dev-dependency feature only).
- `src/calendar.rs`: `NewsBook` (the chart's calendar window, A0.9): `window(first_bar, now)`,
  `build`, `load(db, first_bar, now)`, `events`, `between(from, to)`, `get(value_id)`,
  `stats(event_id)`, `typical_move_1h(event_id)`, `in_bar(bar, step)` (candle click),
  `bundle(value_id)` (any other entry point: every medium/big release at that moment),
  `upcoming(now)` (A0.11, for Phase 7's Coming up), `big_soon(now) -> BigSoon` (C2.25).
  `NewsEvent { event, plain_name, what_it_is, why_it_matters, reaction }`, `ret_1h()`.
- `LiveSnapshot.news: Arc<NewsBook>` (all five currencies, importance 1+; the chart, desk and
  banner draw 2+). **`LiveSnapshot.upcoming` stays the Iron Guard's and radar's USD/big list;
  do not feed the chart or tabs from it.** The engine rebuilds the book in loop 6 after each
  calendar ingest and `reactions::refresh` (every 3 min), and in `publish_chart` when older bars
  reach past the window. The window starts at the oldest bar loaded in any timeframe
  (`CandleStore::earliest`), so a timeframe switch never narrows it and needs no rebuild.
- Chart: `overlays/news.rs` (columns of dots, names, stems, selected-release highlight and
  `hour_move`, banner, `click`), `overlays/spike.rs` (`explain_move`, mark, pill).
  `ChartState.releases: Vec<i64>` (the desk's selection; the first is highlighted, the view
  zooms once per timeframe and release to 4 h before / 8 h after, first asking
  `ChartOutput::wants_range` for those bars when they are not loaded). `ChartAction::OpenReleases
  (ids)`; the shell's `Shell::open_releases(ids)` sets the selection, resets the desk and
  switches the dock. **Phase 7's Coming up, All news and daily summary call
  `shell.open_releases(book.bundle(value_id))`**. `ChartFrame` gained `releases` and `click`.
- `render_chart(.., now)` takes the frame's time; the shell passes the wall clock, tests a
  fixed `NOW`. The bar countdown reads `f.now` too.
- Clicks: `plot_click` in `chart/mod.rs` counts a press that began on the plot widget itself
  (not on a grip or card registered over it) and was released within `DRAG_START_PX` (4 px).
  `overlays::OverlayState.news: news::Hits` keeps last frame's banner, pill and dot rects;
  priority banner > spike pill > dot > candle.
- `src/ui/release_desk.rs`: `render(ui, book, selection, &mut DeskState, now, tz) ->
  Option<DeskAction::Close>` (fills `ui`: header and column names fixed, rows in its own
  `ScrollArea`; the shell does not wrap it in one), pure text in `row_lean`,
  `scenario_text`, `subtitle`, `countdown`, `shared_move`, `footer_note`, `loaded` (tested).
  `Shell.desk: DeskState` (`expanded`, `tables`). `chart::news_dot_color(importance)`.
- Demo: `demo::minute_bars` and `coarser` (M5 is made of the M1 bars, M15 of M5, ... D1 of
  H4; older bars walk on backwards), so every timeframe tells one price story.
  `demo::calendar_events` (a table of releases at quarter hours, past ones repeated
  daily so each has a record; `RELEASES`), `news_book` (reactions measured by the real
  `reactions::compute` on the demo bars), `upcoming` derived from the book. The newest M1 bar
  is a $3.40 spike and ADP sits at the last quarter hour (spike note); CPI, Core CPI and retail
  sales are due at the next quarter hour (banner, always within 15 minutes).
- Screenshots: `--demo-chart release=past|next` (opens the newest big release whose hour is
  over, or the next big one, with its bundle) and `expand=<row>`. Used: `--tf 15m`, `--tf 1m`,
  `--tf 1h`, `--tf 15m --demo-chart release=past`, `--tf 15m --demo-chart
  release=past,expand=0`.

### Label board

- Each dot column reserves its whole stack (furniture, after the "Now" chip and the readout
  card); then, in the labels pass, order tags, the spike pill, news names (nearest ahead first,
  then the most recent behind; centred over the top dot, to either side, or a floor higher),
  the banner (top rows under the HUD, else along the plot's bottom over the volume; then
  `place_along` those rows; the top centre as a last resort, since it is a warning), the
  one-hour arrow's label, then the Phase 3 labels. A name with no free place is left out (the
  selected column's name is often crowded out by the "Now" chip on 15m, and on 4h when the
  floor grid lifts a tall stack to the top margin).
- Dots stand on a grid of floors 22 px apart with one floor halfway between the two session
  caption rules (`news::dot_floor`, `sessions::CAPTION_RULES`): the stack moves up at most one
  floor (or down onto the grid under the top margin), and no caption rule runs through a dot.

### Deviations and things to know

- The calendar window is rebuilt every 3 minutes (loop 6's cadence) rather than every 5.
- The window's earliest bar is the oldest loaded in any timeframe (fix pass; it was the active
  timeframe's, so a switch from 1D to 1m dropped older releases at the next pass, the desk's
  selection included). With D1 backfilled, the book spans about two years of releases.
- Event reactions in a window of bars per release (not the whole M1 history as the old code
  loaded): the same values (tested against the golden table), far less memory. The old code
  recomputed every reaction each pass, so a release first measured over a hole in M1, before
  M1 history reached it (M5 instead), or while MetaTrader 5 was away (the last bar before it
  standing in for every later close) was corrected once the bars arrived. Aurum keeps settled
  reactions, so it learns which bars changed instead: `upsert_candles` records the spans of
  bars it saved per timeframe in `candles.written.<tf>` ("n|a:b,c:d", spans within a day
  joined, `n` counting writes), in the bars' own transaction; `refresh` re-reads every
  release whose window (`t - 5 min` .. `t + 4 h`) meets an M1 or M5 span, then clears the
  record it read unless more bars were saved meanwhile (`Database::written_spans`,
  `clear_written_spans`). The 15 s sync keeps re-reading only the last few hours; a backfill
  or a long gap fill re-reads the releases it reaches once. (Fix pass: before it, a settled
  reaction was never read again, and a release over a hole kept the bar before the hole as
  every close.) Old reactions are kept across a symbol change.
- Column mapping: a release maps to the bar containing it, or the next bar after a gap (old:
  `floor(t / step) * step` then the next bar), so broker-aligned H4/D1 bars work.
- The release desk loads from the snapshot, so "Loading..." / "Checking history..." states do
  not occur; unknown ids show "These releases could not be loaded."
- The future subtitle shows the weekday ("Wed, Dec 09, 14:30"), as the parity list says (the
  old `fmtTime` had none).
- `upcoming(now)` exists for Phase 7 with `expect(dead_code)`.
- The banner's countdown and the desk's subtitle use the wall clock each frame (20 Hz repaint).

### Fix pass after the Phase 4 review (841c1fe..a528a25)

- Dashes: every dashed or dotted line on the chart goes through `overlays::draw::dashes`
  (`hdash`, `vdash`), which keeps a dash at least `MIN_DASH_PX` (2 px): epaint 0.31 shrinks an
  axis-aligned segment by a quarter pixel per end and snaps the ends to pixel centres, so 1 px
  dashes (the news stems) never reached the screen. The stems are now 2 px dots, 2 px apart.
  The legend's swatches (toolbar.rs) draw their own 2 px dashes at width 2 and were fine.
- One-hour arrow (`news::hour_move(bars, release, step, now)`, `HourMove { start, end, base,
  change, done }`): from the reaction's base price at the release time to `base + ret_1h` an
  hour on, labelled with `ret_1h` (the release desk's "Gold +$x"); before the hour is measured,
  from the base (else the close of the last chart bar before the release) to the bar closing
  the hour, or "so far" to the newest price. No arrow on 1h and longer candles.
- One typical move: the banner, the desk and the News tab all read `stats.all.ret_1h.median_abs`
  of the event's `event_reactions`; `upcoming_with_reactions` builds each item with
  `UpcomingItem::new(event, &stats)` (its M5 re-measurement is gone). Which releases the Iron
  Guard's list holds is unchanged. The MCP `get_upcoming_news` keeps its fields; its numbers now
  come from the same statistics (median to the cent, `samples` = measured releases).
- Medians follow pandas (`(a + b) / 2` for an even count); p10/p90 keep numpy's lerp. The golden
  fixture was regenerated (one value moved: event 30's 5-minute median -0.32 to -0.31).
- The banner and the spike note show with News off (the toggle hides dots, names and stems).
- `NewsBook::get` is a map lookup (`by_value`).
- Release desk: the fixed columns give way together toward their minimums (report 170,
  numbers 74, lean 150) while "What it measures" keeps 120 px, then it gives way and is left
  out below 60 px; every cell elides with "…". It fits the 704 px dock of the 1,100 px window.
- Screenshots: `--demo-window WxH` (at least 1100x680; implies `--demo`) and
  `--demo-chart news=off|on`. eframe 0.31 reads a saved window (size and place) whatever
  `persist_window` says, and a demo run had saved 1520x920 at (260, 260), so screenshot runs
  were not off-screen (the hidden desktop kept them unseen) and could not change size; they now
  keep their eframe state in `%TEMP%/aurum-screenshot-state.ron`, which never holds a window.
- Commands used: `--tf 15m` (stems), `--tf 15m --demo-chart release=past,expand=0` (arrow =
  desk), `--tf 4h --demo-chart release=past` (no arrow; captions and dots), `--tf 1m` (the
  announced name), `--tf 1m --demo-chart price=3774:3775.33` (banner vs the TP tag),
  `--tf 1m --demo-chart news=off`, `--demo-window 1100x680 --tf 15m --demo-chart
  release=past,expand=0` (the desk at the smallest window).

## Phase 4 review (main session)

Fix pass a528a25..d0461d9 verified (209 tests). Left for the final pass: the spike note can name a release that has not come out yet when it falls exactly at the candle close (fix4-next15); at 1100 px the chart toolbar is cut off after the News chip.

## Checks before Phase 5

Design: `checks-before-phase-5.md`. What later phases must know.

### Where things live

- `docs/features/`: one note per settled feature (sessions and overlays, draggable order lines,
  order ticket and steppers, off-screen screenshots). Update the matching note when a phase
  changes one of them.
- `src/model/mod.rs`: the shared data (candles, calendar events, headlines, ticks, positions,
  closed trades, account, desk, symbol spec, tick flow). The UI imports these from `crate::model`
  only; `db.rs` and `mt5.rs` re-export them for their own callers.
- `src/model/money.rs`: `Price`, `Dollars`, `Lots`. In with `new`, out with `get`. A dollar amount
  becomes a price only in `order_math::level_for_amount`, a price becomes dollars only in
  `order_math::amount_at`. `Dollars`: `+ - neg Sum max scale round_cents ratio`; `Lots`:
  `+ - Sum times exceeds snap_half_up is_finite`; `Price` has no arithmetic. Each serializes as a
  bare number.
- Typed: order maths, `AccountTrade` and `ClosedTrade` levels and sizes, order lines, `ChartAction`
  (`SetPositionSltp` prices, `SetTicketAmount` dollars), the ticket (`order_lots -> Lots`, amounts
  `Dollars`), the engine's `place_orders`, `move_to_breakeven`, `set_positions_sltp`, the guard's
  config limits, `check_order_allowed`, the lock triggers and `GuardSnapshot`'s money fields.
  Plain `f64`: everything display or statistics, `AccountInfo`, `Tick`, candles, `max_spread_warn`.
- Settings fields for typed limits use `cockpit::drag_typed` (a `DragValue` over the number inside).
- `tests/fixtures/config/`: inputs and the exact files today's code writes; the test
  `config_files_are_written_exactly_as_before` (config.rs) holds every config change to them.

- `tests/architecture_boundaries.rs`: fails on `crate::db`, `crate::mt5`, `rusqlite`, `reqwest` or a
  write lock on engine state anywhere in `src/ui`; on egui's `dashed_line*` outside
  `overlays/draw.rs`; and on any path in `money.rs` or `order_math.rs` beyond std, serde,
  `super::*` and the money types. Known gaps (minor): a `//` inside a string hides the rest of
  that line; block comments and strings that mention a forbidden name fail loudly; a path
  spelled through `super::` (e.g. `use super::super::super::db`) and a state write through a
  variable (`let s = &e.state; s.write()`) get past it (final review, 2026-12-10).
- Dashed lines: `overlays::draw::hdash`, `vdash`, `dashed_polyline` (a path, dashes measured
  through its corners). Never egui's own.
- `tests/compile_fail/`: a separate tiny crate compiling `money.rs` and `order_math.rs` as they are;
  the mistake behind `--features bad` / `bad-add` must fail with E0308 / E0369.
- `tools/verify-aurum.ps1`: the done check for every phase from now on (doctor, release build,
  `cargo test`, bridge tests, compile proof, five off-screen demo shots, frame check, PASS/FAIL,
  exit 0 or 1). About a minute. Output in `target/verify/<stamp>/`, PNGs included.

### Things to know

- **Phase 6:** the "+SL -$N" button on an open position (cockpit.rs, marked) still turns dollars
  into a stop price by hand, rounded to 3 dp, not through `level_for_amount` (tick-snapped). Kept
  as it was in this refactor; rebuild it on `level_for_amount` when the dock is rebuilt.
- The guard still checks orders against a volume step of 0.01 (`engine.rs`, `Lots::new(0.01)`),
  not the symbol's own step; changing that changes the guard.
- Demo screenshots follow the wall clock (`main.rs`), so two runs of one shot are never
  pixel-identical; compare shots by eye, or by values.

## Phase 5

Plan: `phase-5-plan.md`. Built by Eurielle part by part, a fresh review after each.

### Where things live

- `src/market.rs`: `anchors` (24h as the old app: last M1 close against the last close a day
  before the last bar, to the cent, so a weekend still shows Friday's move; Today and Week from
  the first H1 bar at or after local midnight and Monday), `SpreadTracker` (last 600 spreads,
  median from 10, wider at 1.3x and wide at 2.0x, spreads compared to a millionth),
  `mcp_connected` (45 s). The engine publishes `anchors`, `spread` and `mcp_seen_utc`;
  `--mcp` writes `meta` `mcp.heartbeat` every 15 s.
- Bridge day parts: `floating_at_start` (positions held over midnight, each marked to its own
  symbol's last M1 close before midnight; only closes from midnight on count; unknown when an
  entry cannot be read or priced), `start_equity`, `today_pct` against it (else against the start
  balance), `stop_mode_pct` (unknown when the terminal does not say).
- `src/ui/topbar.rs`: the strip, `hidden_items` (by window width, fixed order, at least one below
  1500 px), the Spread, Pressure, Traders, MCP and More pop-overs with the old app's texts.
- `src/ui/account.rs`: the account strip and its five cards; `live_account` moves equity,
  floating and free margin by each position's tick value minus the server's (no shift without a
  quote or a value per lot); `margin_tone`, `stop_text`, `margin_call_estimate`.
- Pop-overs are a stack (`widgets::open_popovers`): one opened while another's content is drawn
  opens on top of it; a press inside a child keeps the parent; Esc closes the innermost; the shell
  closes every pop-over not drawn in a frame (`close_undrawn_popovers`).

### Things to know

- **Iron Guard input, fixed here with Mulla's yes (2026-12-10):** `realized_today` is now exactly
  MT5's: every trade deal made since the day's start (opens, closes, close-bys, netting reversals),
  summed as MT5 records it, the same total as its History for the day and the balance's move.
  Mulla's rule: "we should not calculate anything on our own, and if we do calculate it should be
  based on MT5 data". Each closing deal is one result for wins, losses and the streak. It used to
  add every deal of a position whose last close was today, so a part closed before midnight counted
  today too. The live app (`gold-mcp`, a817b51) still has the old sum until this branch is merged.
- Non-USD account figures ("2,542.10 EUR") are wider than a 76 px account cell and will clip.
- The Open cell names its count in the label ("Open 3") so the floating total fits under it.

## Phase 6

Plan: `phase-6-plan.md`. Built by Eurielle part by part, a fresh review after each.

### Where things live

- `src/ui/ticket.rs`: the order ticket. Pure parts: `ticket_plan` (entry at the ask for a buy,
  the bid for a sell; each band's level from `order_math::level_for_amount`, its amount from the
  snapped level; spread cost and value per $1 for every order together), `go_label`,
  `note_hint`, `band_text`, `result_note` (the old ticket's D3.9 texts), `can_send`. The card has
  a fixed height (`TICKET_H`) and a fixed two-line note room; its clip is narrowed, never
  widened, so it cannot draw or take clicks outside a scrolled tab.
- `CockpitState`: `sendable_lots(snap)` (snapped, inside the broker's minimum and maximum and
  today's per-order cap; the chart preview uses it too), `band_on`, `set_band` (turning the stop
  on starts it at the profit amount), `amount`, `set_amount_value` (a step turns its band on),
  `count_any`, `sent_at` (ms), `send_error`.
- Engine: `LiveSnapshot.last_order: Option<OrderOutcome>` (`fills: Vec<Fill>`, `error`, `want`,
  the bands asked for, `at_ms`), written when a send comes back, kept until the next send. This
  is recorded inside `place_orders`; the call to the bridge is unchanged (a deliberate addition).
- `widgets::StepUnit::Count` and `StepRule::count()` (1-20) for "Any".
- `--demo-open ticket-many`: the ticket armed with Any and 7 orders, for screenshots.
- `src/ui/trade.rs`: the Trade tab (Part B) as five named slots, `trade.radar`, `trade.status`,
  `trade.ticket`, `trade.tiles`, `trade.today`, required by the shell's slot test on that tab.
  Pure parts: `shown_cautions` (all cautions up to three; past three, two and "+N more
  cautions"), `status_text` (the guard's soft warnings take turns, five seconds each, only while
  trading is open; otherwise the state in a few words), `book_tiles` (D3.15-D3.16, the chart
  symbol's positions only).

### Things to know

- The radar card is 128 px, not the plan's 112: three caution lines need 127 at the narrowest
  panel. Every radar row is one line, cut with "…" and shown in full on hover; a test renders
  long text with 0-5 cautions and checks it stays inside the card.
- The four account tiles keep their places with "-" while no account is connected. The old app
  hid them, which would move every tile below (the fixed-slot rule wins).
- egui grows a Ui's max rect along with its content, so a "does it fit" check compares against
  the rect taken before drawing, never `ui.max_rect()` afterwards.
- Without the broker's symbol spec the Per $1 and Spread total tiles show "-": they never price
  from a guessed 100 oz per lot (review of Part B).
- Left from the Part B review (minor): a long status warning is cut at the slot edge without
  "…" (full text on hover); the tiles and the Today card have no fit test like the radar's (the
  label "Per $1 move down" and a long stops value are close to the edge at the narrowest panel);
  a float residue in net lots could pair "Flat" with the label "Per $1 move down"; a position
  with a stop but no risk figure from the bridge drops out of "All stops hit".
- `src/ui/orders.rs`: the Orders dock (Part C) as two slots, `orders.head` (fixed) and
  `orders.list` (rows of one fixed height, positions then `desk.orders`, scrolling inside).
  Pure parts: `Book` (the desk as the dock reads it: live P/L per row as the chart shows it, the
  live equity, `bulk()`), `count_text`, `of_equity`, `Bulk::label` / `tooltip` (the old texts),
  `row_figures` (D3.17-D3.20), `stop_to_entry` and `plus_sl` (each says why it does not apply),
  `side_title`, `kind_text`, `source_title`.
- Engine: `close_tickets(tickets, CloseJob)`; `CloseJob` (Losers, Winners, All, One) only shapes
  the notice, through the pure `close_notice` (the old app's words, D3.13 and D3.21). The bridge
  call is unchanged (a deliberate addition, like `last_order`).
- `widgets::two_step_button` now draws in a given rect, returns the response with the
  confirmation, and forgets an armed click while it is disabled.
- `--demo-open closing-live`: the dock with closing unlocked, opened 560 px tall to show every
  demo row.

### Part C things to know

- Results are the engine's notice (the toast over the chart, design "Toasts"), not a line in
  the dock as in the old app.
- A partial close's warning is added to a bulk close's notice too (the old app showed it only
  for a single row's close).
- Stop to entry is disabled when the stop already sits at or past the entry: pressing it there
  would loosen a stop that locks in profit (the old Aurum button allowed it).
- +SL is disabled, with the reason, when the broker would refuse that stop now (wrong side or
  too close), for another symbol's position, and before the symbol spec arrives. Its level is
  `order_math::level_for_amount`, on the broker's tick (it was a hand formula, rounded to 3 dp).
- Stop to entry and +SL are not behind the closing lock (they only add protection), as before.
- The dock tab's count stays the open positions ("Orders 3"); waiting orders show in the header.
- Fixed after the Part C review: below an 880 px dock the header takes two lines (the bulk
  closes on the second), so no button sits over the closing lock (egui lets a click on a
  disabled button fall through to what is under it); the list takes only what is left of the
  dock, so the last row's buttons scroll into view at the 160 px minimum; a single partial close
  says only the bridge's warning; +SL's tooltip prices the snapped level ($35 on 0.03 lots is
  −$35.01). A test checks the header and the list at the smallest dock.
- Left from the Part C review (minor): Stop to entry is not gated on the symbol or the broker's
  stop distance (the broker refuses, and the notice says so); a sell stop limit shows a BUY badge,
  because the bridge names both stop-limit types "order" (the bridge stays unchanged); "To stop
  reached" and the progress clamp at 0 have no test; the header is tinted while closing is Live,
  not while Locked as D3.12 says (Live is the state to notice).

## Phase 7

Plan: `phase-7-plan.md`. Built by Eurielle part by part, a fresh review after each.

### Where things live

- `src/ui/history.rs`: the History tab (Part A) as four slots, `history.range`,
  `history.tiles` (nine, always), `history.scorecard`, `history.list` (460 px, scrolls inside).
  Pure parts: `status_text` (E4.2), `latest` (newest first, at most 1000, and the count),
  `day_groups` and `day_label` (close day in the configured zone), `held_text`, `reason`,
  `extra`, `stat_tiles` (win rate leaves flat trades out; "No losses" for the profit factor
  without a loss), `bucket_text` (the scorecard rows).
- Engine: `HistoryStatus` (Loading, Ready, NotConnected, Failed) in `LiveSnapshot`;
  `HistoryStatus::after` keeps trades already shown when a refresh fails. A range switch clears
  the list and shows "Loading..."; a load for a range that has since changed is dropped.
  `Mt5Bridge::fetch_history` reads the bridge's `connected` flag (`Ok(None)` when it is false).
  The bridge is unchanged.
- `widgets::pill_in` and `widgets::arrow_right`: a painted pill and arrow, shared by the dock and
  the History rows.

### Things to know

- The bridge sends at most 1,500 closed trades, so on a busy 30 days "of M" and the tiles count
  at most 1,500. The bridge's cap is unchanged.
- In `--demo` the range does not switch (the demo engine refuses every action).
- Fixed after the Part A review: a failed refresh after data marks the history `Stale` (the
  rows stay under "Could not load the trade history. These are the last trades loaded."), and
  the status, trades and figures change together under one lock.
- Left from the Part A review (minor): the bridge's history rows carry no magic number, so an
  EA trade's tooltip says "Expert Advisor" without it (the bridge is unchanged); no test drives
  the stale-range guard or a row's fit at the narrowest panel.
- `src/outlook.rs` (Part B): the old `estimate_swing_range` and `explain.outlook` ported in full
  as one pure `estimate(&Inputs)`, and `from_db` that reads its inputs. `SwingEstimate` keeps
  the MCP tool's old fields and gains the old app's figures and texts; it replaces
  `analytics::estimate_swing`, which is gone. Golden test: `the_outlook_matches_the_old_app`
  on `tests/fixtures/outlook_golden.json`, made by `tests/fixtures/make_outlook_golden.py` (the
  old `outlook` as it is, over a transliterated `estimate_swing_range`).
- `src/ui/market.rs`: the Market tab as `market.horizon`, `market.outlook` (fixed boxes per
  paragraph, five watch rows always), `market.flow`. A watch row opens its releases in the
  Release desk through `CockpitState.open_releases`, which the shell takes after the tab draws.

### Part B things to know

- The old Outlook read the last 60 days of bars with no cap; Aurum's database caps a read at
  15,000 bars, oldest first, and 60 days of M5 are 17,280, so the stand-in it replaces silently
  left out the newest eight days. `from_db` reads the 60 days in two halves.
- The stand-in also widened by a fixed 12 % per event (at most four), counted only USD or big
  releases, and leaned on H1 alone with a $2 threshold; all of that is gone.
- The band is drawn around the live bid when there is one (the old app: the last M1 close, at
  most a minute older).
- The demo's Outlooks are made by the real `estimate` from the demo's bars and releases.
- Fixed after the Part B review: the Outlook rounds as Python does (exact ties to even,
  `reactions::round_dp`), the bar count uses Python's `round`, `{h:g}` keeps six significant
  digits, and the EMA skips an update when the close equals it, as pandas does (in the port and
  in the fixture's transliteration; the fixture came out unchanged).
- Deviation: a watch-list row opens its releases in the Release desk (which also brings the
  chart to them), where the old panel only centred the chart; the same path as the chart's news
  clicks.
- Left from the Part B review (minor): the event variances use a plain sum (Python's `sum` is
  compensated since 3.12; last bit only); the golden sample does not reach the neutral lean, "no
  strong signals", the regime fallback, more than five watch rows or the MCP-only fields, and
  nothing tests `from_db`; with no crowd data the crowd cells' "-" keeps its green and red.
- `src/digest.rs` (Part C): the old `day_digest` ported as a pure function, `from_parts` (the
  last seven days from bars, releases and headlines read once) and `digest` (from the database).
  Golden test `the_daily_summary_matches_the_old_app` on `tests/fixtures/digest_golden.json`,
  made by `tests/fixtures/make_digest_golden.py`: the old `day_digest` runs unchanged over a
  minimal stand-in for the one-day H1 frame (pandas is not installed).
- The Market tab's `market.digest` slot (620 px) scrolls the seven cards, which grow inside it
  (the design allows expanding rows there). A title or change chip toggles that day's shading
  on the chart (`ChartSpan`, which also zooms to it); a key-news row opens its releases in the
  Release desk; a topic chip unfolds its example headlines in place.

### Part C things to know

- The digest is worked out with the calendar every three minutes (the old panel reloaded every
  five) and at start; the demo's comes from the real code on the sample.
- The old title click only centred the chart and the chip shaded the day; here both shade and
  zoom to the day (one action instead of two near-identical ones).
- Left from the Part C review (minor): the fixture's numpy stand-in (`statistics.fmean`, from
  `make_news_golden.py`) sums exactly where numpy does not, so a sample on a mood threshold
  would get a wrong golden (the Rust `mood` follows numpy; no current sample is on one); the
  sample misses the "drop" sentence, "leaning negative", more than four key releases and the
  "released together" cap; a key-news row is not highlighted while its release is open; one
  topic is open at a time across all days, unfolded in place where the design says pop-over;
  the change chip always shows two decimals of the percent and a flat reaction line is muted
  (the old panel: raw percent, green); day titles follow the screen clock while the cards can
  be up to three minutes old, so just after midnight no card says "Today" for a moment; no test
  scrolls a digest taller than its slot; headline links open whatever URL the feed gave.
- `src/ui/news.rs` (Part D): the News tab as `news.view` (Coming up | All news), `news.controls`
  and `news.list` (620 px, scrolls inside). Pure parts: `countdown`, `when`, `coming_meta`,
  `coming_up` (importance 2 and up, next seven days, unpublished; "big news only"), `all_news`
  (kind, size, the chart's visible range, search on names and titles, newest first, 400 at
  most), `release_meta`, `reaction_line` (up to two decimals, a flat hour counted as risen, as
  the old list), `outcome_color`, `tone_color`. A release row opens its bundle (J9.9) in the
  Release desk. `ChartState.visible` carries the chart's shown time range each frame.
- `--demo-open all-news`: the News tab on All news with "match chart" off.

### Part D things to know

- A headline row's click does nothing beyond its link (the old row also centred the chart on
  its time; Aurum's chart has no "centre on a time" request outside releases and spans).
- Left from the Part D review (minor): small reports (importance 1, under "All reports") get the
  medium dot's colour, not the old grey; no test covers the 400 cap, the amber threshold, the
  meta lines or the time zone; `all_news` lowercases every event's names each frame even with
  an empty search; the reaction line has no thousands separator; `ChartState.visible` keeps the
  last range if the chart stops drawing; a release click opens the Release desk (which brings
  the chart to it) rather than only centring it; a very long plain name beside the countdown
  was not tried at the narrowest panel.
- `src/ui/guard.rs` (Part E): the Guard tab as `guard.status` (always there: the state and its
  reason in full), `guard.curve`, `guard.actions`, `guard.rules`; the rules card gains
  `default_emergency_sl` ("Emergency stop, +SL"), `news_block_mins` and `max_spread_warn`, saved
  with the other rules. The lock, Done for today (its 400 ms and 4 s windows) and saving behave
  as before; the texts are in sentence case.
- `src/ui/settings.rs`: the Settings tab as `settings.general` (with "In use: UTC+7 (420
  minutes)"), `settings.services`, `settings.mcp`, `settings.shortcuts`. The shortcut list says
  what the code does: double-click the chart goes to the latest bar keeping the zoom (it said
  "Snap to live"), A and a double-click on the price axis put the price scale back to auto.
- `widgets::fixed_card`: a card in a slot that reports how far its content runs past it, down
  or to the right; the Guard and Settings fit tests use it at the narrowest panel.
- `cockpit.rs` now holds only `CockpitState`, `DeskTab` and `render_tab`; every tab has its own
  module.
- `tools/verify-aurum.ps1` shoots eleven frames: the five before, plus Market, News, All news,
  Guard in cooldown, Settings and the dock with closing unlocked.
- Fixed after the Part E review: the rules card now says when each new rule applies, as the
  engine does it. The news block waits for the next day with the other limits; the emergency
  stop and the spread warning apply as soon as they are saved (the engine reads them from the
  live config), under their own "These two apply as soon as you save:" line, and the button is
  "Save rules" with a tooltip that says both. Freezing those two would change the guard, which
  this rebuild may not do. A test ties the grouping to `daily_limits_differ`. The three new
  rows take the guard's own ranges, so drawing them never clamps a stored value. The news
  block's tooltip says what the check does (from N minutes before until up to 5 after), the
  spread tooltip names only the radar, and the services status wraps in full again; its
  restart message names the real button.
- Left from the Part E review (minor): the round-trip test does not go through the card's rows;
  the lock and the services button now show the demo's refusal as a notice; "Peak +$42" is
  clipped at the top of the curve (as before).

## Final review and fix pass

Final review of a817b51..c521fe3 (one fresh reviewer, the whole branch): the gate passed; one
standing-rule finding is for Mulla to decide (below).

Fixed in the fix pass:
- The chart's order overlays priced lines from a guessed 100 per lot and a 0.01 tick when the
  symbol's details were missing; now no priced overlay is drawn until they arrive (`priced`,
  tested), as the ticket and the dock already did.
- The Guard rules card is built from one table, `RULES`, each rule under "From the next
  trading day:" or "As soon as you save:"; a test changes each field alone and checks the
  engine agrees (`daily_limits_differ`). The scalp overhold alert and the counter-trend warning
  join the emergency stop and the spread warning under "As soon as you save".
- "Go to latest" is pinned at the toolbar's right and the rest scrolls sideways on a narrow
  window, so no control is cut off at 1,100 px (tested at the narrowest chart).
- A saved timeframe the chart does not know opens on 1m instead of an empty chart (tested).
- Ages and short durations that round up to 24 hours read "1d ago" / "1d" (tested).
- The config file is flushed to disk (`sync_all`) before it replaces the old one (no test: a
  power cut cannot be simulated here).
- A test-only unreachable match arm is gone; the build is warning-free.

For Mulla to decide:
- `assets/mt5_bridge.py` `cmd_modify_sltp` treats MT5's 10025 "No changes" as success (since
  the Phase 3 fix pass): moving a stop onto where it already is reads "Moved SL on #..." instead
  of an error. Nothing is resent. The plan's rule says the bridge's order commands do not
  change, so it stays only with Mulla's yes; otherwise it goes back to a817b51's behaviour.
  **Decided 2026-12-11: Mulla keeps it as it is ("Yeah keep it whatever").**

Left for Mulla (minor, from the final review and earlier "final pass" notes):
- History's "Today" groups whole positions by close day; the account strip and the guard sum
  today's deals from the guard's day start, so a position partly closed before midnight shows
  two different "today" figures.
- Changing the symbol deletes every candle and the legacy seed never runs again, so M1 history
  older than MT5 still serves is gone for good.
- The demo's Today P/L (+$42.10) and its History "Today" (+$15.44) disagree.
- Older Guard rows still clamp a stored value outside their ranges when drawn (as before).
- `publish_chart` can briefly overwrite freshly loaded older bars; edge time labels are cut in
  half; the legend drops items that do not fit at 1,520 px on 1m/5m; an auto-detected symbol
  change deletes candles inside the desk loop; the spike note can name a release not yet out
  at the exact candle close; shrinking the window overwrites the saved dock height.
- After the fix pass's re-check: with nothing priced (no symbol details, as while MT5 is
  disconnected) the chart's grips are cleared and any drag in progress ends, so Esc works again
  (the fix pass had returned before that clean-up). No Harness test drives a disconnect mid-drag.
- Left for Mulla (minor): at 1,100 px the toolbar's Sessions, News and Legend are reached by
  scrolling it sideways, and nothing hints that it scrolls.

## UI polish (after the rebuild)

Mulla likes the rebuilt look ("it has its own soul") and wants it polished one part at a time,
every figure kept. Mockups live on the private design canvas "Aurum UI directions".

### Orders dock: "Path" (Mulla's pick, option C)

- Each row is a card in three blocks. Left: the side badge (with the kind for a pending order),
  lots, the symbol pill for another symbol, OVERHELD; the P/L large with its share of equity;
  source, time and age. Centre: a track from the stop to the target with ticks for the entry
  (`Waits at` while pending) and now (the closing price and its side), the stretch between them
  green when winning and red when losing, and the levels with what they make under the bar;
  "No stop" in amber and "No target" muted at the ends that have none. Right: a small ledger (to
  target and to stop, then per $1 · spread and swap, in two columns) with Stop to entry, +SL and
  Close/Cancel on one line under it (Mulla: "make it so that the buttons are aligned horizontally below the information").
- The header: count chips (open, waiting), the floating total chip tinted by its sign, the
  closing lock just left of the bulk closes, and the three bulk closes with tinted borders.
- Pure parts: `track` (each marker 0-1 from the losing end; the track spans every level the
  order has, a missing stop or target leaves a quarter of the span as room), `label_lefts`
  (labels centred on their ticks, kept inside, 16 px apart, `None` when they cannot fit, and then
  the key words are dropped), `row_columns` (the three blocks grow with the dock's width between
  floors and ceilings; Mulla asked for it to be responsive, not bunched).
- Fixed slots: `ROW_H` 74 (was 92; Mulla: "reduce the height by 30%" of the 106 px first build),
  so the default 260 px dock shows two rows and a half. A track narrower than 420 px puts what a
  level makes under its price; that follows the width, never the data.
- A row's buttons are placed in a child Ui of the card (`new_child`), because `scope_builder`
  allocates in the list and moved its cursor back to the buttons' bottom: before this the cards
  sat 2 px apart, not `ROW_GAP`. `a_card_is_thirty_percent_shorter_and_holds_its_buttons` pins it.
- Moved, not dropped: "Closes at" is the Now marker; the stop level is the Stop marker; the way
  to the target ("67%") is the track's tooltip; the old "If stopped" / "If hit" figures sit by
  the Stop and Target markers.
- The controls, "Accented" (Mulla's pick of three, 2026-12-11): the count and total chips are dark
  cells with a colour edge (green for open, grey for waiting, the total's sign); the bulk closes and
  the row buttons are outlined in their colour, a light wash while armed, and a dashed outline in
  their colour, faded, while they cannot act (`accent_chip`, `outline_button`, `decorate`). The
  row buttons carry painted icons (a shield with a check for Breakeven, as in the mockup Mulla
  liked; plus; cross) and centred words (`centred_child`).
- Title Case on the controls (Mulla: "let's use capitalize lowercase for the text"): "3 Open",
  "2 Waiting", "Close Losers 0", "Close Winners 3", "Close All 5". "Stop to entry" is now
  "Breakeven" and "+SL −$35" is "Add Stop −$35" (`BREAKEVEN`, `plus_sl_label`); what they do and
  their tooltips' reasons are unchanged. The tooltips, notices and track labels keep their case.
- The right block's floor is 296 px so the three labelled buttons fit at the 1,100 px window; the
  track there is about 180 px, so its top labels show the prices without "Entry" / "Now".
- No order path changed: the buttons call the same engine functions with the same guards.

### Top strip: the mix (Mulla's pick, 2026-12-11)

- Mulla mixed three mockups: C's left (the price with an arrow for the last tick's direction, and
  "Ask 3,773.60 · spread 0.140" under it; 24h, Today and Week with up/down triangles), A's middle
  (Pressure 5m and Traders with their thin bars, the 4-hour outlook as text, hairlines between the
  moves, the market and what is ahead), and C's right (the next big report as a purple pill with a
  clock, MCP as a plain dot and word, the Guard chip outlined in its state's colour with a shield).
- The Spread cell is gone: the spread is on the price's second line, its state word ("wider",
  "wide") after it, and a click there opens the same spread card. The 24h text is the amount
  ("$11.75"); its triangle says which way (`change_arrow`, `change_text`).
- The price arrow: the bridge sends only the newest tick, so the strip remembers the last price
  it saw in egui's memory (`tick_dir`); a different price sets the direction, the same price
  keeps it, and there is no arrow until the price first moves (so none in demo shots).
- Widths (still within 1,500 px): price 200, report pill 176, MCP 56, Guard 156, two 1 px
  hairlines; the second hairline is left out when Pressure and Traders are both in More. The hide
  order is unchanged. `widgets::shield` and `widgets::triangle` are shared (the dock's Breakeven
  uses the same shield).

### Chart column: "B · Outlined" (Mulla's pick, 2026-12-11)

- Toolbar: the timeframes are one outlined control (`toolbar::timeframes`), the one in use in
  gold on a light gold wash; the EMA button and the VWAP, Levels, Sessions, News and Legend
  toggles are outlined in their colour while on and dashed while off (`topbar::toggle_chip`);
  Go to latest is outlined.
- Chart: the HUD (O H L C, change, volume, EMAs) and the "Now" sessions chip are dark tiles with
  a colour edge (gold; the first open session's colour), as the top strip and the dock. The HUD
  keeps a fixed 12 px room before the change for its up or down triangle (`HUD_ARROW_W`). The
  big-news banner is a purple pill with a painted clock (`BANNER_CLOCK_W`), like the top strip's
  report pill.
- The banner is 16 px wider, which no longer fit beside the "Now" chip, so it fell to the bottom
  of the plot. It now tries the top first, anywhere along it, and only then the bottom.
- Unchanged: the candles, the session bands, rules and names, the overlap stripes, the news dots
  and names, the order lines and tags (already outlined), and the price-axis labels.

### Account strip: "B · Edged tiles" (Mulla's pick, 2026-12-11)

- Each of the five cells is a dark tile with a 3 px colour edge, as the chart's HUD and the dock:
  Balance neutral; Equity, Today P/L and Open green or red by their sign (neutral when flat or
  unknown); Free margin green when safe and amber or red with its margin warnings (`tile_edge`,
  `TILE_NEUTRAL`). The three lines, the cards and the fixed cell widths are unchanged. "Free
  margin" is the tightest label at the 380 px panel.

### Setup radar: the gauge with outlined trend chips (Mulla's mix, 2026-12-11)

- Mulla mixed C's gauge and B's trend chips: the score is a ring at the left (`gauge_arc`, the
  verdict's colour on a raised ring, the number and "/100" inside, the score on hover); beside it
  the header with RSI and ATR at the right, the headline in at most two lines (cut with "…", the
  whole on hover), the timeframes as small chips outlined in their direction's colour with a
  painted triangle (a dash when flat), and the cautions after a painted warning sign.
- The two-line headline leaves room for two cautions, not three (`RADAR_CAUTIONS` = 2): with
  more, one shows and "+N more cautions" carries the rest on hover. A long caution is cut and
  shows in full on hover.
- The verdict-to-colour match is unchanged on purpose: the radar fix (`fix/radar-reversal`, its
  own session) may add a verdict there, and the two branches should merge without a clash.

### Guard status line: "C · Timer" (Mulla's pick, 2026-12-11)

- A dark tile with the state's colour as its edge (open green, target gold, cooldown amber,
  locked red, a soft warning amber), the Guard's shield (a warning sign for a soft warning), the
  words at the left and a figure at the right (today's P/L, the cooldown left, or "1/2" while
  warnings take turns). `status_view` replaces `status_text` and holds all of it.
- The bar along the bottom runs down through a cooldown (left over today's
  `effective_rules.loss_cooldown_secs`, clamped, so no Guard change was needed) and through each
  warning's five-second turn when there is more than one. While a bar shows, the line asks for a
  repaint every 250 ms.

### Ticket steppers: the buttons say their real steps (Mulla, 2026-12-11)

- "Make the increment button to reflect the actual incremented value": the stepper's buttons read
  the amount they add or take off (`StepRule::button_label`): lots in the broker's volume step
  ("−0.05 −0.01 +0.01 +0.05" at 0.01), dollars ("−$5 −$1 +$1 +$5"), counts ("+5"). Each button
  is as wide as its label, in 11 px numbers.
- The wider Lots row no longer had room for the Safe button, and it already ran 11 px past the
  ticket at the narrowest panel (323 of 312 px). Safe now sits under "Lots" in the label column,
  gold and clickable (`lots_label`); the label column is 64 px and the lots box 40 px.
  `the_lots_row_fits_the_narrowest_ticket` pins the row at 312 px.

### Order ticket: the mix (Mulla's pick, 2026-12-11)

- Mulla mixed three mockups: C's top (Sell and Buy as two price tiles, `side_tiles`, the chosen
  side outlined in its colour on a light wash), B's middle (Lots with Orders, Take profit and Stop
  loss each in a dark tile with a colour edge, `edged_tile`: neutral for lots, sky blue for the
  target and amber for the stop while each is on; each band's switch moved into its tile, at the
  right of its stepper), and C's bottom (the Go button with the side's triangle and its words at
  the left, the target and stop figures at the right, `go_parts`; `go_label` is its tooltip).
- The stepper's value box has a border of its own, so it reads on the dark tiles. The Lots row
  fits inside its tile at the narrowest panel (297 px), pinned by
  `the_lots_row_fits_the_narrowest_ticket`.
- No order path changed: the same `can_send`, the same `place_orders` call, the same lock overlay.
- (Fix after Mulla's look) The tiles were sized from `ROW_H` (30), but a row of 28 px controls
  lays out 32 px inside a tile, and the Orders row with "Any" on 36 px, so the Orders buttons were
  cut at the tile's bottom. Tiles now use `TILE_ROW_H` (32) and room for the Any row; the ticket
  is 424 px (was 404). `every_row_of_the_ticket_fits_its_tile_and_the_card` measures every tile
  and the note, with Any off and on, at the narrowest panel.
- Take profit is green and Stop loss red on the ticket (`band_color`, Mulla). The chart's target
  lines keep their sky blue.

## Radar: no side on the counter-move, news after-shock (fix/radar-caution)

From `docs/radar-research.md` (2026-12-11): Mulla chose its proposals 2 and 4. The replay
scripts are in `tools/radar-research/`.

- The 1m-against-15m verdicts no longer favour a side. `SetupVerdict::BuyDip` and `SellBounce`
  ("A+ Setup ...", 92 with the H1 agreeing, else 84) are gone. In their place are
  `SetupVerdict::Pullback`, "15m Up, 1m Pulling Back — No Edge, Wait", and `Bounce`, "15m Down,
  1m Bouncing — No Edge, Wait". Both score `COUNTER_MOVE_SCORE` 30 with no favoured side. Why:
  replayed on Aurum's own bars, the old A+ calls did worse than random entries on the same side
  on the same days (1m/15m BuyDip −0.64 ATR at 60 min, p .003). With no side, the ticket's
  counter-trend warning stays quiet for them. The card tints them amber, as Chop.
- The news caution now covers the after-shock. A new radar input, `recent_high_mins` (minutes
  since the latest high-impact USD release, from `NewsBook::big_usd_since`), adds "High-impact
  USD news Nm ago — swings run hardest for 30m." from the release until 30 minutes after it
  (`calendar::AFTER_SHOCK_SECS`). It counts a release whether or not its actual figure has
  arrived, because the upcoming list drops a release as soon as it does. The "in Nm" line before
  the release is unchanged, except that a release under a minute old reads "just out" only.
  Why: over 33 releases the 5m range ran 1.7x normal at and after the release, 1.4x at +15 min,
  and back to normal by +30.
- Unchanged: the Iron Guard's news block and its own `next_high_mins`; Aligned, Chasing, Chop
  and Danger; the scores' Caution and spread penalties. The MCP radar passes no news in either
  direction, as before; its description names the new verdicts, and they serialise as
  `"pullback"` / `"bounce"`.
- Tests: `indicators::tests` (both verdicts, the news window's edges at 0, 12, 30, 31 and 16
  minutes, and both lines at once) and `calendar::tests::big_usd_since_...` (released or not,
  the 30-minute edge, not USD, not big, the latest of two). All were watched failing first.
- For the UI polish: the radar card has two new amber verdicts, and its cautions can now carry
  an after-release news line.

## Radar: conditions only (fix/radar-caution, second commit)

Mulla, 2026-12-11, after the scorecard mockup: "if it's worse than random let's just don't have
it". So the radar names no side to trade and keeps no score, and no scorecard is built.

- `SetupRadar` loses `verdict` (`SetupVerdict` is gone), `favored_side` and `quality_score`,
  and with them the Caution-session and wide-spread score penalties. It gains `alert`
  (`RadarAlert::Clear | Caution | Danger`): Danger in the rollover hour, Caution whenever any
  caution line shows, else Clear. It also gains `trend_15m` (the plain 15m EMA20-against-EMA50
  direction).
- The headline describes the market: `describe(15m, 1m)` gives "15m Up, 1m Pulling Back",
  "15m Down, 1m Bouncing", "15m Up, 1m Up", "15m Flat, 1m Down" and so on. The rollover's "Daily
  Rollover — Do Not Trade" and "Waiting for enough candle history…" stay.
- The radar card is tinted by `alert`: Clear grey on the plain card, Caution amber, Danger red.
  The header's right side shows the session name where "Score N/100" was. The arrows, RSI, ATR
  stretch and cautions are unchanged.
- The ticket's counter-trend line reads `trend_15m` (Mulla agreed: "Ok yeah that's fine"):
  "[!] Counter-trend: the 15m trend is UP, you selected SELL." (`ticket::counter_trend_warning`).
  It is still only a reminder, behind the same Guard switch, whose label ("Warn on entries
  against the 15m trend") now says exactly what it checks.
- MCP `get_setup_radar` sends `alert`, `trend_15m` and the descriptive headline, with no
  verdict, side or score; its description says so.
- Tests: `indicators::tests::the_radar_describes_the_trend_and_favours_no_side` (six trend
  pairs, and none of the three old fields in the JSON), `the_alert_is_clear_caution_or_danger`
  and `ticket::tests::the_counter_trend_line_reads_the_plain_15m_trend`. All were watched
  failing first.
- For the UI polish session: the radar card has no score and no verdict colours now (only the
  three alert tints), a session name in the header, and descriptive headlines. The Pullback and
  Bounce entry above is superseded.

## Radar: the usual range (fix/radar-caution, third commit)

Proposal 5 of `docs/radar-research.md`; Mulla approved the design ("Yes, build it").

- `indicators::expected_ranges(m15, now) -> Option<(f64, f64)>`: the usual high-to-low range
  over the next 15 minutes and the next hour, in dollars. It takes the current 15m ATR (Wilder
  14), scales it by the clock (each UTC quarter-hour's mean weekday range against the mean of
  all, from the 15m bars given), and multiplies by one constant per horizon. Each constant is the
  median over the same history of what happened next against what the ATR and clock would have
  said. The next 15 minutes centre on now + 7.5 min; the hour averages the four quarters from
  there. It is None on weekends and with fewer than `MIN_CLOCK_WEEKDAYS` (10) weekdays of bars.
  The engine's store holds about a month of 15m bars, so no new query or download is needed.
- Why: replayed on 8 weeks of Aurum's bars with only past data, ATR × clock forecast the next
  15m range with log correlation 0.68 (plain ATR 0.45, clock alone 0.57) and fell within ×2 of
  the real range 89% of the time. For the next hour it was 0.63 against 0.36, and 90%.
- `SetupRadar` gains `expected_range_15m` and `expected_range_1h`. The radar card shows "Usual
  range: next 15m ~$4.20 · next hour ~$9.80" under the trend row when both are known. To keep
  `RADAR_H` at 128, `RADAR_CAUTIONS` goes from 3 to 2 (two lines, or one and "+N more"; all on
  hover). Mulla agreed to that cap in the design.
- MCP: the two fields are in `get_setup_radar`, and its description names them.
- Tests: `the_usual_range_follows_the_clock` (a quarter-hour twice as wide gets twice the 15m
  forecast and 1.25x the hour), `the_usual_range_is_blank_on_weekends_and_with_little_history`,
  `the_radar_carries_the_usual_range`, and the card-fit test with the row showing. The caution-cap
  test now checks two lines. The two forecast tests were watched failing first; the blank-case
  test passed against the stub too.
- For the UI polish session: the radar card gained a fourth text row and shows at most two
  caution lines.

### Setup radar after the conditions-only change: "A · Status disc" (Mulla's pick, 2026-12-11)

- `fix/radar-caution` (the radar names no side and keeps no score) is merged into `ui-polish` on
  Mulla's yes; its radar card replaced the score gauge, which had nothing left to show.
- The card: the alert as a ring with its sign at the left (a tick when clear, "!" for caution,
  a cross for danger, the word under it), tinted and bordered by the alert as the radar branch
  set it; beside the ring the header with the session at the right, the headline (red in
  danger), the trend chips with RSI and ATR at the right, and the usual-range row; under the
  ring, across the whole card, the two caution lines (Mulla: "the notice should be extended
  further"). Long text is cut with "…" and shows whole on hover (`one_line`).
- The fit test now also fails when RSI and ATR would run into the trend chips.

### Book tiles and the Today card: "A · Edged tiles" (Mulla's pick, 2026-12-11)

- Each book tile is a dark tile with a colour edge, as the account strip (`book_tile_edge`):
  Sells red and Buys green while there are any, Net by its side (neutral when flat), Equity red
  below the balance and green otherwise, Free margin and Margin level by their margin warnings,
  the two outcomes by their sign (amber with no stops set), everything else neutral. Labels,
  figures and the grid are unchanged.
- The Today card is a dark card with a gold edge. `widgets::progress_bar` now draws its empty
  track in `BG_RAISED` (it was `BG_BASE`, the dark card's own colour); the Guard tab's bars use
  it too and read as before.

### History tab: "C · Pictures" with folding days (Mulla's pick, 2026-12-11)

- The nine tiles became one summary card in the same slot (`history.tiles`, now `SUMMARY_H`
  196): "Net this period" and the net, the period's running P/L as a curve from its first trade
  to its last with the zero line (`pnl_curve`), wins against losses as a split bar, and win rate,
  best win, worst loss, avg win, avg loss and profit factor three to a row. The card's edge
  follows the net's sign.
- The scorecard has a gold edge, and each row draws its net as a bar between its label and its
  figure: right of the middle when it made money, left when it lost, against the largest net of
  the rows (`bar_fraction`). The bar is left out when the room is under 24 px.
- The trades are dark rows with their side's colour as the edge, as the Orders dock.
- Each day folds (Mulla: "i want the per day history be able to be folded so i can see better"):
  a click on its header (a painted arrow, the day, its count and net) folds or opens it. The
  newest day starts open and the earlier days folded; a choice is kept in egui's memory for the
  session (`day_open`). No Harness test clicks a header yet; the choice logic is unit-tested.

### Guard tab: "B · Gauges", changed by Mulla (2026-12-11)

- Mulla: "Let's do B but move the gauge below the line chart, remove the done for today button,
  just lock for today button is enough".
- Status: a dark card with the state's colour as its edge, the Guard's shield and the state's
  word in a ring of that colour, the title with today's P/L at its right, the reason under it.
- Today's P/L curve (gold edge) with the target, ceiling and loss-limit gauges under it
  (`widgets::ring`, `widgets::arc_points`), then the rules in force and the pending note. The
  "Peak" label moves under its line when the line is near the top (it was cut off there).
- The lock for the rest of today alone, outlined in amber with a painted padlock (ACTIONS_H 40).
  "Done for today" left the tab, with its Settings checkbox; `Engine::done_for_today`,
  `close_mt5_terminal` and the `close_mt5_on_done` field stay (the shared config file keeps its
  shape) so the button could come back.
- The rules fold into two groups, "From the next trading day" and "As soon as you save", both
  folded until opened (`CockpitState::guard_rules_open`); the slot's height follows only that
  choice (`rules_h`). Save rules stays under both groups.
- (After Mulla's look) A hairline separates the curve from the gauges. The rules in force are
  four tiles under "Active today, frozen until the next day" (`active_tiles`: loss limit,
  give-back lock with where it arms, per order, per batch), Mulla's idea; the wrapping line they
  replace left empty room at the default width. The pending note is one line (the whole sentence
  on hover). The card is 384 px at any width. During a cooldown the status ring drains with the
  time left and shows it inside, "7m 00s left" (`ring_words`, `cooldown_fraction`; Mulla: "add a
  time for the cooldown active").
- (Mulla: "The tile design looks shit, redo it", then "A, i think it's better to show the full
  currently active rules / name the section Active Rules") The four plain tiles became their own
  card, "Active Rules" (`guard.active`, between the curve and the lock): every rule in force as
  an edged tile, two to a row, under "Frozen until the next trading day" (the thirteen frozen
  limits, from the guard's `effective_rules`) and "Live, from the saved settings" (the four that
  apply at once, from the saved config) (`active_rules`). Edges: target green, ceiling and the
  peak lock gold, loss limit and +SL red, cooldown and the alerts amber, news purple, the rest
  neutral. The pending note moved here. The curve card is 264 px again.
- (Mulla) The lock sits above the Active Rules card, right under the curve.

### Market tab: "B · Pictures" (Mulla's pick, 2026-12-11)

- Outlook (gold edge): the range as an upright ladder with high, low and now in gold beside it
  (now kept clear of the other two labels), "8 / 10 times right, last 60 days" beside it (the band
  is the 10th to the 90th percentile, as its paragraph says); the swing as one figure, "~$8", with
  "swing · $12 or more about 1 in 5 times" under it (the paragraph on hover) (`swing_figure`,
  `swing_note`); the lean as a dial whose needle follows `bias_score` (-1 to +1, red and green
  past the outlook's ±0.25) (`dial_angle`), the lean's words under it; hairlines between parts.
- The watch list keeps three rows (was five): past three, two show and "+N more releases" lists
  every one on hover. One or two is usual, and five left the card mostly empty.
- Flow and crowd (blue edge): buying against selling and the crowd long against short as split
  bars, then activity, the 5-minute move and the source on one line.
- Daily summary: each day folds from a painted arrow or its name (today open, the rest folded,
  kept for the session via `history::day_open`); its change chip still shades the day.

## News tab: B · Timeline with C's Next big release (2026-12-11)

Mulla's pick: "Do B but also with Next Big release of C".

- Both views are now a timeline grouped by local day ("Today, Fri Dec 11", "Tomorrow, …",
  "Yesterday, …", otherwise "Wed Dec 09"). Each row has the time at the left, a dot on a rail
  (its size colour for releases, its tone for headlines) and the words to the right.
- Coming up opens with an edged purple "Next big release" card: the name, a large countdown
  (amber inside the hour), how far gold usually moves within the hour, and the date with the
  expected figure. That release leaves the timeline below it (`split_next`).
- Outcome pills in All news are outlined. "Big news only" and "Match chart" are toggle chips,
  like the chart's. The kind and size dropdowns and the search stay.
- The slots (`news.view`, `news.controls`, `news.list`) keep their sizes. The card lives inside
  the scrolling list.
- Pure parts with tests: `local_day`, `clock`, `day_heading`, `day_groups`, `split_next`,
  `move_figure`, `expected_line`. `release_meta` drops the date, which the timeline now shows.
  `widgets::dot` is removed, because the rail paints its own dots.

## Settings tab: B · Settings list (2026-12-11)

Mulla's pick: "B · Settings list".

- General, MetaTrader 5 and AI clients are groups of one dark card that spans three slots. The
  slots touch and each paints its own part of the corners. Shortcuts are a second card.
- Each setting is a row: its name over a muted description at the left, its controls at the
  right, and thin lines between rows. Sounds is now a switch (`widgets::switch`) with Win and
  Alarm test buttons.
- Save is gold with "Unsaved changes" while the shared draft differs from the live config
  (`ConfigDraft::changed`). Otherwise it is dashed and grey with "No unsaved changes". Only its
  colour changes. The draft is shared with the Guard's rules, and Save writes all of it, as
  before.
- The MT5 row has a status dot read from the bridge's message (`service_state`): green when
  installed, grey while checking, amber otherwise. Its button is now "Install or verify", and
  `mt5::RESTART_TO_INSTALL` names it that way. A test keeps the two in step.
- Shortcuts are key caps at the right of what they do ("1 to 7" is two caps).
- Slot heights come from the fit test at the narrowest panel with the longest MT5 message:
  general 214, services 124, MCP 94, shortcuts 254.
- `widgets::fixed_card` is removed, because Settings was its last user.

## Release desk: B · Scorecards (2026-12-11)

Mulla's pick: "B".

- A summary strip of edged tiles replaces the header:
  - Release desk with its subtitle.
  - Gold's shared move in the next hour, or "Due in" before the release.
  - How many reports came in above forecast (`beat_tally`).
  - The lead report's past lean (`lean_word`).
  - The × stays at the right.
- Each report is a dark card. It has its dot, name and size pill, with what it measures under
  them (the official name moves to the hover). Next comes a gauge (`gauge_points`): the forecast
  as a tick, the published number as a dot in green or red, joined to the forecast by a band,
  and the previous release as a ring. Then the three numbers, and the lean as an outlined chip
  with its case dots. The old column header and its repeated labels are gone.
- The open report joins its row:
  - The two scenarios are tiles. The one that happened is outlined in gold with "This time",
    which drops under the heading in a narrow tile. The other is dimmed.
  - The track record is a third tile.
  - The news is one muted paragraph under them, and the full table is unchanged.
  - Tiles share the tallest one's height from the frame before. `set_min_height` after the
    content would add the whole height again, so the tile adds only the difference. A test
    holds every tile to the tallest content plus its padding.
- A legend for the gauge sits beside the footnote.
- The track record's bars take the room they have, so the open row fits the dock of a
  1,100 px window.
- `--demo-open desk-full` opens the tall desk on the demo's busiest bundle of big releases,
  with the first one open, for screenshots.

## Done for today removed; README refreshed (2026-12-11)

- Mulla asked to remove "Done for today" entirely: `Engine::done_for_today`,
  `mt5::close_mt5_terminal` and the config switch `close_mt5_on_done` are gone. Old
  `config.json` files that still carry the key load as before; the input fixtures keep it to show
  that, and the expected outputs drop it. The Guard's lock button is the one manual lock.
- The README describes the polished app: the Path dock's Breakeven and Add Stop, a radar that
  states conditions without picking a side, the Outlook's ladder and dial, the News timeline, the
  Release desk's gauge, and History's folding days. The screenshots were retaken from the demo,
  and a Release desk shot (`docs/screenshots/desk.png`) was added.

## Iron Guard: no lock on a failed read; the lock text follows the day (2026-12-11)

- The cause: when MetaTrader 5's history call failed, the bridge still sent the account with
  today's result as 0.0 (`history_deals_get(...) or ()`). The guard compared the peak with $0.00
  and locked: "peaked at +$134.58, dropped $134.58 to +$0.00" on 2026-12-11 at 13:52 (the real
  lock would have come at 14:38:41), and the same on 2026-12-10 at 19:08. Reproduced with the
  bridge's fake terminal; today's real figures were read from MT5 and match Aurum's −$146.08.
- The bridge now sends `realized_known: false` after a failed read. The engine keeps the last
  good day figures on screen (`AccountInfo::keep_last_day`) and checks the guard only against a
  day MT5 reported, on each desk refresh and after a settings save.
- Mulla's call: a lock's words follow today's result, counting every trade closed after it
  fired, winners and losers. Automatic locks (give-back, loss limit, ceiling) are rebuilt from
  the peak, today's result and the frozen limits on each snapshot (`live_reason`); a lock by hand
  keeps its words. Money in the guard's lines carries its sign (`signed`: "−$146.08").

## Top bar and order ticket: both "B" (2026-12-12)

Mulla asked for a roomier top bar with larger text, the account figures moved up into it, and a
calmer order ticket ("the button is on top of a button", "my eye just slide around when i wanted
to manually input the value"). Picks: "Both B".

- Top strip, 56 to 64 px. Labels are 13 px and values 15 px (`TOP_LABEL`, `TOP_VALUE`), and
  every market cell is wider. After a hairline sit the account's Balance, Equity, Free margin,
  Today P/L and Open as plain columns (`account::top_cell`); Today P/L alone is an edged tile
  with its percent beside it. Their cards open as before. The right panel's account strip is
  gone, and its height went to the ticket.
- The full strip needs `FULL_WIDTH` 2,440 px (Mulla's 2,560 shows everything). Narrower, items
  fold into More in `HIDE_ORDER`, the market's first, then Open, Balance, the Outlook, Equity
  and Free margin. Today P/L never hides, and it fits at the 1,100 px minimum. The first hairline
  shows only when market items follow it.
- Ticket, 424 to 608 px. Lots, Take profit and Stop loss each have a heading line (Safe, or the
  band's own switch, at the right), a value box to type into with one step of − and + on its sides
  (`widgets::value_box`; it keeps digits and one point and tidies onto the rule's grid when it
  loses focus), and quick amounts as chips (lots 0.01-0.10 inside the broker's minimum and today's
  cap; target $3 $5 $10 $20 $50; stop $10 $20 $35 $50 $100). Typing, a step or a chip turns its
  band on. The fit test now checks the right edge too, at 340 and 560 px.
- `widgets::stat_cell` and the strip's `cell` are removed (no users left).

## Orders dock: what is checked sits beside Close (2026-12-12)

Mulla: the row was long, so checking an order meant looking left (profit, OVERHELD) and right
(Close) every time. Picks: "Header 1" and right block "2", then "B" for Close, with the profit
and Breakeven swapped.

- Without a stop, a track no longer adds empty room at the losing end. It starts at the lower of
  now and the entry: while losing, now is the left end and the entry sits along the bar; while
  winning, the entry is the left end and now moves.
- Rows are 74 to 86 px. At the left are the details (to target and to stop, per $1 and spread,
  swap; who and when under them); the track stays in the middle. At the right, one column has
  the side, lots and OVERHELD over the profit (one size larger, with its share of equity);
  beside it, Breakeven over Add Stop; then a tall solid red Close (white words, brighter while
  it asks to confirm, dashed while closing is locked). `row_columns` and `action_columns` set the
  widths. Below a 900 px dock the details give their room to the track, and who and when move to
  the profit's tooltip.
- Header is 40 to 48 px (84 on two lines). The closing lock sits at the far right, with the bulk
  closes just left of it. "3 open · 2 waiting" and the floating total sit large in the middle
  after a hairline, centred while they clear the buttons. The old count chips are removed.
