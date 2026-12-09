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
  - `overlay(ui, id, rect, |ui| ..)`: scrim over a section in an `Order::Middle` layer; it blocks
    clicks, drags and hovers to what is under it (tested). Scrolling with the pointer over the
    overlay does not scroll a scroll area under it.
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
