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
