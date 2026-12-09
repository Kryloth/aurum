# Aurum (egui 0.31) - feature and data inventory

Repo: C:/Users/Kryloth/Documents/gold-mcp (master). All paths relative to repo. Read-only investigation.
Window: title "Aurum - Gold Trading Desk", 1520x920 initial, min 1100x680 (src/main.rs:201-205). Layout = TopBottomPanel top (topbar) + SidePanel right "aurum_cockpit" (default 420, min 360, max 540, resizable) + CentralPanel (chart) (main.rs:113-162). Repaint every 50 ms (main.rs:81). The whole LiveSnapshot is cloned from the RwLock every frame (main.rs:83).
CLI flags: `--mcp` (stdio MCP server), `--dump-frame <path>` (PPM screenshot after 12 frames then exit), `--tab guard|history|news|settings` (initial tab) (main.rs:176-196).

---------------------------------------------------------------
# PART A - UI FEATURES TODAY
---------------------------------------------------------------

## A1. Global
- Theme (src/ui/theme.rs): dark; BG_VOID 8,10,15 / BG_PANEL 13,17,25 / BG_CARD 19,24,36 / BG_ELEVATED 26,33,48 / BORDER 36,46,66; text BRIGHT/BODY/MUTED; accents GOLD 245,196,81, GREEN 34,197,94 (+SOFT, BG), RED 239,68,68 (+SOFT, BG), AMBER 245,158,11 (+BG), SKY 56,189,248, VIOLET 192,132,252. Helpers: card_frame, tinted_frame, pill, dot (painted circle), diamond (brand mark), fmt_signed ("+$1.23"/"-$1.23"), fmt_money, fmt_duration ("42s", "3m 05s", "1h 02m"). Fonts: egui defaults (proportional + monospace); no custom font. Glyphs deliberately avoided (arrows rendered as "UP"/"DN"/"--").
- Keyboard shortcuts (main.rs:86-111), only when no text field has focus (`!ctx.wants_keyboard_input()`):
  - Esc: disarm order ticket (`ticket_armed=false`) and re-lock close buttons (`close_unlocked=false`).
  - R: reset chart zoom/pan (right_offset_bars=10, bar_px=9).
  - 1..7: timeframe M1, M5, M15, M30, H1, H4, D1.
  - Documented in Setup tab "KEYBOARD SHORTCUTS" card (cockpit.rs:1405-1413). That text also claims "Double-click chart: Snap to live".
- Transient notice banner (cockpit.rs:150-171): shown at top of cockpit under tab bar for 8 s after `Notice.at_utc`; green (ok) or red (error) tinted frame, text + small "x" button (engine.clear_notice). Only one notice at a time (last wins). Notices come from: order fill/partial/err, close results, breakeven, SL/TP modify, settings saved, auto-detected symbol, lock/override, MCP config copied, bootstrap error, service install.
- Sounds (src/sound.rs; Windows PlaySoundW, in-memory synthesized WAV; no-op if `sound_enabled=false`; non-Windows no-op): WinClose (880 Hz then 1318.5 Hz), LossClose (587 then 392 Hz), ScalpWarn (740 Hz double beep), GuardLock (523/392/330 Hz descending). Triggers (engine.rs):
  - Win/Loss chime when a ticket disappears from desk.positions between desk steps; sign from last cached `profit+swap` of the vanished tickets summed (engine.rs:341-368). Fires for any close (manual, SL, TP, other client), not only Aurum closes.
  - ScalpWarn once per ticket when held >= `scalp_time_warn_secs` AND floating P/L < 0 (engine.rs:370-385). Disabled when secs=0.
  - GuardLock when guard state transitions into Locked (engine.rs:399-403) and on manual lock (engine.rs:772).
  - Test buttons in Setup tab (Test Win Chime, Test Alarm; always audible).
- Not present: no tooltips beyond a few on topbar/ticket buttons, no right-click menus, no modal dialogs, no window/layout persistence, no theme/light mode, no localization, no tray, no notifications outside the app.

## A2. Top bar (src/ui/topbar.rs; `horizontal_wrapped`, wraps to extra lines when narrow, margin 10x6)
Left to right:
1. Brand: gold diamond + "AURUM" (gold, strong 14 pt) + connection dot (green when `tick_live`, red otherwise; hover text "MT5 live prices connected" / "Disconnected from MetaTrader 5").
2. Price block, three mutually exclusive states:
   - tick present: big `$<bid:.2>` monospace 16 pt + `Sp $<ask-bid:.2>` (11 pt; red-soft when spread > `discipline.max_spread_warn`, else muted). Ask is NOT shown as a number in the top bar.
   - no tick and `bootstrap_status` Some: gold pill with setup message (e.g. "Checking MT5 bridge runtime...", python/venv install progress).
   - else: "MT5 Offline" + "Open MT5" button (hover "Launch MetaTrader 5 terminal" -> `launch_mt5_terminal`).
3. Separator, then Session quality pill (from radar.session): text = `session.label` ("London-NY Overlap", "London Session", "Asia Session", "Late NY / Chop", "Daily Rollover", "Weekend CFD"); colors Prime=green, Normal=sky, Caution=amber, Danger=red. Session `note`, `active_markets`, `local_hour` are NOT shown anywhere.
4. Account HUD (only when `desk.account` exists; each pair "label + monospace value"): `Bal $x.xx`; `Eq $x.xx` (red-soft if equity<balance, green-soft if >, bright if equal); `Today +$x.xx` (realized today, green/red/body by sign). No margin, floating, % today, currency, login.
5. Iron Guard pill-button (only when `guard` Some; clicking switches cockpit to Guard tab), per state:
   - Open: "GUARD OPEN" or, if peak lock floor exists, "GUARD . Floor +$<floor:.0>" (green)
   - TargetReached: "TARGET HIT (+$<realized:.0>)" (gold/amber bg)
   - Cooldown: "COOLDOWN <fmt_duration remaining>" (amber)
   - Locked: "LOCKED TODAY" (red)
6. Right-aligned (right_to_left layout, so rendered in reverse order of code): timeframe buttons 1m 5m 15m 30m 1h 4h 1D (selected = gold fill, black text) then separator then overlay chips (right-most first in code order): News (red-soft), Sess (gold), Lvl (green-soft), VWAP (violet), 15m (amber), EMA (sky). Visual order left->right: [1m..1D] | EMA 15m VWAP Lvl Sess News? NOTE: because of right_to_left, the last-added item (EMA) ends up leftmost of the chip group and timeframes are iterated in `.rev()` so appear 1m..1D left->right after the chips group. Chips are toggle buttons: tinted+accent border when on, muted when off. Default: all six on.
   - Chip state is not gated by timeframe in the UI (VWAP/Sess chips stay "on" but draw nothing on > H1; 15m chip draws only on M1/M5).

## A3. Chart (src/ui/chart.rs; central panel; custom-painted, single `allocate_exact_size(click_and_drag)`)
Geometry: right price axis 72 px, bottom time axis 24 px; plot min 120x120. Background BG_VOID.
Data: bars = `snap.candles[tf]` clone (<=1500 per TF from DB); live tick merged into the forming bar by BID (close=bid, high/low extended); if the tick is in a later bucket exactly ONE new synthetic bar is appended (open=prev close, tick_volume=1) - gaps are not filled (chart.rs:127-147). Ask only used for the green ask line and y-range.
Empty state: if no bars -> centered text "Waiting for MetaTrader 5 candles...\nOpen MetaTrader 5 and log in to start streaming." and nothing else (no axes labels, no crosshair).

Interactions
- Drag horizontally = pan (`right_offset_bars -= dx/bar_px`, clamp -100 .. bars+30). Vertical drag does nothing (Y is always auto-fit to visible bars; no manual price scaling).
- Mouse wheel (when hovered) = zoom: bar_px *1.12 or /1.12, clamp 3..28 px. Zoom is anchored to the right edge, not the cursor. No ctrl/shift modifiers, no pinch.
- Double-click = reset pan/zoom (offset 10 bars, 9 px). Key R does the same. No single-click behaviour (no click-to-trade, no right-click, no drag of order lines).
- Crosshair when hovering the plot: dashed horizontal + solid vertical line (gray-blue alpha 90); price tag on right axis (BG_ELEVATED, `{:.2}`); time tag on bottom axis (`MM-DD HH:MM` in configured timezone, clamped within plot). Hover snaps the HUD to the bar under the cursor.
- Pan state is shared across timeframes; switching timeframe keeps the offset/zoom.
- Y range: min/max of visible bars (+ tick ask/bid if last bar visible) padded 14% top, 16% bottom; if range < 0.05 widened +-2.
Overlays (drawing order)
1. Session shading (toggle "Sess"; only TF <= H1; skips Sat/Sun): per-bar tinted full-height column by UTC hour: 00-07 Asia teal, 07-12 London red, 12-16 London-NY overlap gold, 16-21 NY blue, 21-24 none. No labels, no legend.
2. Horizontal grid + right-axis price labels (nice step from 0.25..100, targets ~8 lines), vertical grid + bottom time labels every ~84 px (`HH:MM`, or `Mon DD` for D1) in configured timezone offset (config.timezone_offset_mins, default +420 = UTC+7).
3. Volume bars (tick_volume, bottom 14% of plot, green/red alpha 42, scaled to visible max). No volume axis/labels.
4. Key levels (toggle "Lvl"): dashed lines + left labels "YH/YL/TH/TL <price>" from `radar.yesterday_high/low`, `today_high/low` (computed from H1 candles over the guard's local day; today's extended by live bid). Only drawn if inside the visible y-range. Colors: YH rose, YL green, TH gold, TL sky.
5. Candlesticks: wick 1.2 px + body (min 1.2 px), green/red (theme GREEN/RED), body width = 0.66*bar_px clamped 1.5..18. No border/hollow style, no heikin-ashi, no line/area mode.
6. EMA20 (sky, 1.8 px) and EMA50 (amber, 1.8 px) of the chart's own TF closes, solid (toggle "EMA"). EMAs are computed over the whole (<=1500) bar array every frame, seeded from first close (ema_series, indicators.rs:72).
7. "15m" EMA overlay (toggle; only when TF is M1 or M5): M15 EMA20/EMA50 as dashed polylines (sky / amber, alpha 165), last M15 close replaced by live bid; mapped to lower-TF bars by M15 bucket. Note `draw_dashed_polyline` draws every other point pair, so "dashes" are per-bar segments.
8. VWAP (toggle; only TF <= H1): intraday VWAP violet 1.4 px, reset at guard-local midnight (`local_day_bounds` with current tz setting), typical price x tick_volume.
9. Open positions (always on, no toggle): for each position with symbol == desk.symbol: solid entry line (green-soft BUY / red-soft SELL) full width + right badge "BUY|SELL <lots> <+$pl>" (uses bridge `profit`, NOT swap-adjusted and NOT tick-recomputed; 130x17 badge at plot.max.x-134); dashed TP line (sky) + right label "TP <px>"; dashed SL line (amber) + "SL <px>". Pending orders (`desk.orders`) are NOT drawn. If >= 2 positions all same side: gold dashed "COMBINED BE <avg entry> (<total lots>L)" line (volume-weighted entry; ignores swap/commission/spread so it is "average entry", not true breakeven).
   Lines outside the y-range are not drawn and do not expand the range (no off-screen arrows).
10. Order preview (only while ticket is ARMED): dashed sky line "PREVIEW TP <px> (+$<..>)" and amber "PREVIEW SL <px> (-$<..>)" anchored at ask (buy) / bid (sell). BEWARE (probable bug): main.rs:139-153 passes the ticket's TP/SL inputs as `tp_pts/sl_pts` and chart.rs:554-582 treats them as PRICE DISTANCE in USD/oz and labels `tp_pts*100*lots`. But the ticket fields are labelled "TP $"/"SL $" and the bridge treats them as DOLLAR P&L per order (`_level_from`, mt5_bridge.py:585). E.g. TP $5 @0.05L: bridge puts TP ~ $1.00 from entry; preview draws it $5.00 away labelled "+$25". Rebuild should compute the preview from `value_per_lot`.
11. Live price: dashed gold bid line + gold price tag on right axis (`{:.2}`, black text); dashed green-soft ask line (no tag). If no tick, last bar close is used for the bid line. No spread-shaded zone, no countdown-to-bar-close.
12. News (toggle "News"): vertical hairline + badge with currency code ("USD") at bottom for events with importance >= 2 whose time falls inside the visible bar range and whose bar exists (binary search), min 36 px spacing (red=high/amber=medium). Source = `snap.upcoming` only, which contains ONLY future (>= now-15min) events without `actual` -> there are never markers for past events (see Part B). Plus a top-centre amber pill "HIGH-IMPACT NEWS IN <m>m <ss>s - <name> (<CCY>)" when an importance>=3 event is within 30 min (first in list order; any currency since upcoming already filtered to USD or imp>=3).
13. Top-left HUD box: "<SYMBOL> <TF>  O H L C   EMA20  EMA50" of the hovered bar (or last visible bar when not hovering), width auto-measured, monospace 10.5. No volume, no change/%.
No chart legend for overlays; no trade markers (past entries/exits), no drawing tools, no indicator panes (RSI etc.), no price-axis click, no "scroll to latest" button other than R/double-click.

## A4. Cockpit side panel (src/ui/cockpit.rs)
Tab bar: Trade (shows "Trade (N)" when N>0 open positions) | Guard | History | News | Setup (Settings tab, label "Setup"). Active = gold fill. Then notice banner, then a vertical ScrollArea (auto_shrink false) holding the active tab. State kept in `CockpitState` (not persisted).

### A4.1 Trade tab (render_trade_tab, cockpit.rs:186)
Order from top:
1. SETUP RADAR card (hidden only if radar None; radar exists from startup). Tint by verdict: BuyDip green; SellBounce red; AlignedUp/Down sky; Chasing/Chop amber; DangerSession red. Contents: title "SETUP RADAR", right "Score N/100"; headline (e.g. "A+ Setup: 1m Pullback in 15m Uptrend (Buy-Dip Zone)", "Flat / Choppy EMAs - Sit on Your Hands", "Waiting for enough candle history...", "Daily Rollover - Do Not Trade"); MTF pills for each available TF `1m/5m/15m/1h/4h` + `UP|DN|--` (trend from EMA20 vs EMA50 with 0.08xATR flat band); "RSI <n>" (M1 RSI14; red >=70, green <=30); "ATR +1.2x" stretch of price from M1 EMA20 in ATR units (amber when |x|>=1.5); cautions list each "[!] ..." in amber (wide spread, high-impact USD news within 15 min, session Caution/Danger note, extension >= 1.8 ATR).
2. Either the LOCK PANEL or the ORDER TICKET (mutually exclusive on `guard.can_trade`):
   - If guard exists and `!can_trade` (state Locked or Cooldown): red frame "IRON GUARD - TRADING LOCKED FOR TODAY" or "IRON GUARD - ANTI-TILT COOLDOWN"; reason text (lock_reason, else "<cooldown_reason> (<remaining> left)"); if `allow_override`: either muted "Already overridden once today. This lock holds until tomorrow." (override_count >= 1) or a collapsing "Emergency Override (not recommended)" with prompt "Type exact phrase: I ACCEPT THE RISK", a text field, error label and "Unlock Override" button. The ORDER TICKET IS NOT RENDERED in this state (open positions card still is).
   - Else: amber "[!] <warning>" frames for each guard warning (target hit, close to peak give-back floor, >= 60% of loss limit used), then the NEW ORDER card.
3. NEW ORDER card: title + right-aligned arm toggle "LOCKED"/"ARMED" (gold when armed). Everything below is disabled (greyed) until ARMED (also chart preview lines only appear when armed; Esc disarms). Contents:
   - SELL | BUY two-column toggle (selected SELL=red fill, BUY=green fill), min height 30.
   - If `warn_counter_trend` and radar.favored_side differs from chosen side: amber bold "[!] COUNTER-TREND: 15m favours BUY - you selected SELL." (this is a warning only, not a block).
   - "Lots" text field (54 px) + presets 0.01 0.03 0.05 0.10 + "Safe <radar.suggested_lot>" (tooltip "Auto-scaled to your current equity"; = equity/4000 clamped 0.01..0.10 floored to 0.01). Default "0.05".
   - "Orders" 1..5 buttons (batch count; gold when selected). Resets to 1 after each submit. (Backend allows up to 20.)
   - Checkbox "TP $" + text (default "5") + presets $2 $5 $10 $20 (also enable it). Default on.
   - Checkbox "SL $" + text (default "35") + presets -$25 -$40 -$60; red "NO STOP" label when unchecked. Default on. (Config `require_stop_loss` blocks submit when off; default off.)
   - Info line: "Entry <ask|bid:.3> . Spread cost -$<..> . $<..>/$1 move" (monospace, muted). Spread cost = spread x snapped_lots x value_per_lot x count; "$/ $1 move" = lots x value_per_lot x count.
   - Big submit button label, e.g. "BUY 2x 0.05L  +$10 / -$70" (TP/SL dollar totals multiplied by count) or "Sending..." while `busy_trade`; green (BUY, black text) / red (SELL, white). Disabled unless: snapped lots > 0, TP/SL fields parse > 0 when checked, a live tick exists, not busy. Lots are snapped half-up to `spec.volume_step` before send. No confirmation step for opening (the ARMED toggle is the safeguard). Backend then checks Iron Guard (check_order_allowed) before touching MT5: lock/cooldown, 1..20 count, per-order and per-batch lot caps (frozen rules), max open positions (default 3), max total open lots (default 0.20), require SL, news block window (news_block_mins default 0 = off; no UI field).
   - Result shown only via notice banner: "Filled 2x BUY 0.05L @ 3xxx.xxx" or "k of n filled - <error>"; bridge warnings (partial fill, levels not set) surface as errors.
4. OPEN POSITIONS card (always shown; header "OPEN POSITIONS (N)"):
   - If any: total floating "+$x.xx (+y.y%)" (sum of tick-recomputed P/L + swap; % of equity) colored by sign.
   - Right-aligned "LOCKED"/"CLOSE LIVE" toggle: close buttons are disabled until unlocked (Esc re-locks).
   - Batch close row (when >=1 position): "Close losers (n)", "Close winners (n)", "Close all (n)" - each two-step: first click arms (label becomes "Confirm?" / "Confirm ALL?" for 3 s), second click executes; clicks within 400 ms of arming are ignored. Winners/losers evaluated using live-tick P/L + swap.
   - Empty state: "No open positions."
   - Per-position row (tinted frame; border red when overheld, else red/green at 40%): pill BUY/SELL, "<lots>L", held time (fmt_duration, amber after 120 s, red "<dur> OVERHELD!" once held >= scalp_time_warn_secs and P/L < 0), right-aligned P/L (live recomputed: bid/ask vs entry x lots x value_per_lot, rounded to cents, plus swap, shown as one net number); second line "In <entry:.2> -> TP <tp|None> . SL <sl|NO SL>" (amber when no SL); third line buttons: "Move SL->BE" (only if P/L > $1.50; sets SL to entry +/-0.05, i.e. ~+$0.05 on the winning side; tooltip "Lock stop-loss just past your entry price"), "+SL -$<default_emergency_sl>" (only if sl<=0; sets SL at `default_emergency_sl / (lots x value_per_lot)` from entry; hardcoded default 35 and not editable in UI), and right-aligned "Close"/"Confirm?" (two-step, disabled unless CLOSE LIVE). No ticket number, no per-position TP/SL edit fields, no partial close, no reverse, no commission/swap breakdown, no source tag ("Aurum"/"Manual"/EA), no pending orders list, no drag-to-modify.

### A4.2 Guard tab (render_guard_tab, cockpit.rs:805)
1. If `!can_trade`: red banner "LOCKED FOR TODAY" / "COOLDOWN ACTIVE" + reason.
2. Card "TODAY'S P&L CURVE & IRON GUARD FLOOR": 110 px custom plot. Zero line (only when curve non-empty), gold "Peak +$N" line (peak>0), red "Lock Floor +$N" line (armed), green/red polyline of cumulative realized P&L per closed trade today (x evenly spaced by trade index, not time; starts at 0). Empty state text "No closed trades today yet". Y-range at least -20..+20.
   Under it (if guard): three progress bars with % labels: "Daily Target (+$X)" green, "Hard Ceiling (+$X)" gold, "Daily Loss Limit (-$X)" red (from frozen `effective_rules`). Text "ACTIVE TODAY (frozen until next day): Loss -$.. . Give-back $.. (arms +$..) . Caps 2.00L/ord 5.00L/batch". If `has_pending_rule_changes`: amber "[!] Pending rule edits saved - will take effect next trading day (cannot loosen mid-session)."
3. Card "WALK AWAY CLEAN": "Lock Trading For Rest of Today" (one click, no confirm; sets locked + GuardLock sound + notice) and "Done For Today (Lock + Close Aurum & MT5)" / "(Lock + Exit Aurum)" depending on `close_mt5_on_done`; first click arms for 4 s with label "Click again: Lock + ...", second click (>=400 ms) locks, optionally kills MetaTrader (`close_mt5_terminal`) and closes Aurum window.
4. Card "IRON GUARD RULES (CHANGES APPLY NEXT DAY)": DragValue grid: Daily profit target ($), Hard daily ceiling ($), Peak lock arms at (+$), Peak give-back lock ($), Daily loss limit ($), Post-loss cooldown (sec), Max open positions, Max total lots, Max lots / order, Max lots / batch, Scalp overhold alert (sec); checkboxes "Require Emergency SL on every order", "Warn on counter-15m entries", "Allow deliberate override phrase (next day)"; button "Save Rules for Next Day". NOT editable in UI although in config: `default_emergency_sl` (35), `news_block_mins` (0), `max_spread_warn` (0.45). The Guard tab and Setup tab share one `draft_config` (cloned once from the snapshot on first visit, never refreshed) and each Save button saves the whole draft including symbol/timezone/sound toggles; a later auto-detected symbol change could be overwritten by a stale draft.
   Sanitisation: values forced positive; mid-day edits do not alter today's frozen rules; a notice "Saved - Iron Guard limit changes take effect next trading day (today's limits remain frozen)." appears when limits differ.

### A4.3 History tab (render_history_tab, cockpit.rs:1065)
- Range buttons "Today" | "7 Days" | "30 Days" (history_days 1/7/30; changing triggers immediate refetch). Window = from guard-local midnight minus (days-1) days. Default 7 on start.
- If `history_stats` Some: KPI card (3 columns) "Net P&L", "Win Rate <x.x% (w/n)>", "Profit Factor <x.xx>" (green >= 1.2 else amber); (2 columns) "Avg Win / Loss +$/-$", "Best / Worst".
- "DISCIPLINE & LEAK SCORECARD": rows "0-10s (Instant)", "11s-3m (Scalp)", "3m+ (Overheld)", separator, "With 15m Trend", "Counter 15m Trend"; each "<net> (<count> . <win%> . PF <x>)" colored by net sign. (Note: hold buckets are hard-coded 10 s/180 s; trades whose M15 bar is missing are excluded from the 15m rows.)
- "RECENT CLOSED TRADES" card: up to 60 rows (newest first from bridge, capped at 1500 by the bridge): "B|S  <lots>  <MM-DD HH:MM close time in cfg tz> . <hold duration>  <reason>  <net>" where reason in {target, stop, stop out, closed, closed here}; "stop out" red. Empty state "No closed trades in this window." No open/close price, no costs, no symbol, no source, no ticket, no sorting/filtering, no export, no per-day grouping, no equity curve, no calendar heat-map.
- Refresh: every 10 s and after each close.

### A4.4 News tab (render_news_tab, cockpit.rs:1192)
1. "MARKET FLOW & CROWD": line "5m Tick Pressure: Buy x% / Sell y%  (Activity 1.2x . Net +0.35)" (green >= 56% buy, red <= 44%); line "Retail Sentiment (FXSSI): x% Long / y% Short"; if both missing: "Open MetaTrader 5 for live 5m tick pressure . Fetching FXSSI crowd sentiment...". No bars/gauges; per-broker FXSSI breakdown not shown.
2. "EXPECTED SWING RANGE (80% BAND)": rows "Next 1h/4h/12h": "$<low:.0> - $<high:.0>  (typ +-$<typical> . <Slightly Up|Neutral|Slightly Down>)". Rows missing if estimate None (<20 candles).
3. "UPCOMING ECONOMIC NEWS": first 12 of `upcoming`: dot (violet = high impact, gold = medium), "<name> (<CCY>)", "<Day HH:MM tz> . in <duration> . typ ~$N/1h" (median |1h move| over past occurrences if >=2 samples). Empty: "No upcoming USD/high-impact news loaded yet." Forecast / previous / actual / beat-miss stats are not shown. List contains only events from now-15 min; a just-released event disappears when `actual` is filled.
4. "LATEST GOLD HEADLINES": up to 18 titles, each with a 3 px colored dot by `tone` (> +0.05 green, < -0.05 red, else muted). No timestamp, no source label, not clickable (url unused), no tone number, no filter.
Refresh: calendar/RSS/FXSSI/outlooks every 3 min (flow every 10 s).

### A4.5 Setup tab (render_settings_tab, cockpit.rs:1328)
- "TERMINAL & GENERAL": text "Gold symbol:" (default XAUUSD247; auto-overwritten when bridge resolves another broker symbol), DragValue "Timezone offset (min, 420 = UTC+7)" (-720..840; affects chart time labels, history times, VWAP/day reset, Today boundary only for new guard days), checkboxes "Enable native Windows audio chimes", "Close MetaTrader 5 when clicking 'Done For Today'"; buttons "Save Settings", "Test Win Chime", "Test Alarm". Changing the symbol triggers candle resync.
- "MT5 SERVICES (1ms Ticks + Calendar)": shows `service_status` string (e.g. installed / needs MT5 restart / not found) and button "Install / Verify MT5 Services" (copies AurumCalendar.mq5 + AurumTickPush.mq5 into MT5 Services, compiles, registers).
- "BUILT-IN MCP SERVER": description + "Copy MCP JSON Config" (copies `{"mcpServers":{"aurum":{"command":"<exe>","args":["--mcp"]}}}` to clipboard + notice).
- "KEYBOARD SHORTCUTS" static text.
- No display of: account login/server/currency, algo-trading-allowed state, bridge/python health, DB size, version/about, data-folder path, log viewer.

### A4.6 Layout changes that depend on data (summary)
- Topbar price area: tick -> price+spread; no tick & bootstrapping -> setup pill; else Offline + Open MT5.
- Topbar account HUD and Guard pill appear only after the first desk/guard payload; session pill only when radar exists.
- Trade tab: lock/cooldown panel REPLACES the order ticket (can_trade false); soft guard warnings inserted ABOVE ticket when trading allowed; override collapsing vs "already overridden" text; ticket widgets disabled unless ARMED.
- Open positions: batch-close row only with positions; "Move SL->BE" only when P/L > 1.5; "+SL" only when SL missing; border/label OVERHELD only when held >= threshold and losing; tab label gets "(N)".
- Guard tab: red banner only when locked/cooldown; progress bars/frozen-rules text/pending-edit warning only when guard Some; curve placeholder when no trades.
- History: stats cards only after first successful history fetch; trades list placeholder when empty.
- News tab: each block hides its lines when its data is None; flow/sentiment placeholder only when both missing.
- Chart: overlays gated by TF (Sess+VWAP <= H1, 15m EMA only M1/M5, news markers/key levels any TF but only if inside y-range), combined-BE line only for >=2 same-side positions, news banner only within 30 min, preview lines only when ticket ARMED, whole chart replaced by an empty-state message when no candles.
- Cockpit width 360..540 px only; the app has no responsive mode below 1100x680.

---------------------------------------------------------------
# PART B - DATA AVAILABLE TO THE UI
---------------------------------------------------------------

## B1. LiveSnapshot (src/engine.rs:33-55). One `Arc<RwLock<LiveSnapshot>>`; UI gets a full clone per frame.
| Field | Type / meaning | Producer / refresh | Used by UI |
|---|---|---|---|
| config | AppConfig {symbol, sound_enabled, close_mt5_on_done, timezone_offset_mins, discipline: DisciplineConfig} (config.rs) | load at start; on save_new_config; symbol auto-update | yes |
| tick | Option<Tick{symbol,time_utc,time_msc_utc,bid,ask}> | loop 3: every ~80 ms + call time. Source: TCP push listener on 127.0.0.1:47331 from MT5 service `AurumTickPush.mq5` if a push arrived < 1.5 s ago, else bridge `tick` IPC. Set to None on poll failure or desk failure | bid, ask; time unused |
| tick_live | bool, true when poll_tick returned a tick | same | dot colour |
| desk | Option<DeskPayload{connected,symbol,server_offset,positions,orders,account,spec}> | every 4th loop iteration (~320 ms + latency) via bridge `desk` | positions, account, spec.volume_step/value_per_lot, symbol; `orders`, `connected`, `server_offset` unused (orders never shown) |
| guard | Option<GuardSnapshot> | recomputed on each desk step (needs account) and on lock/override/save | yes |
| radar | Option<SetupRadar> | recomputed each desk step (~320 ms) from cached candles + live bid; seeded from DB at start | yes (partially) |
| flow | Option<TickFlow> | every 10 s via bridge `tick_flow` (5 min window, 1 h baseline); stays at last value if a fetch fails | buy_pct, activity, moved only |
| retail | Option<RetailSentiment> | every 3 min, FXSSI HTTP; kept if fetch fails | long/short/source only |
| candles | HashMap<TF,Vec<Candle>> for M1 M5 M15 M30 H1 H4 D1, <=1500 each, newest last | DB seed at start; sync every 15 s: initial full backfill (M1 1500, M5 1000, M15 800, M30 500, H1 600, H4 400, D1 300) then tail fetch from last-3 bars (200 rows) and upsert into SQLite | yes |
| upcoming | Vec<UpcomingItem> | at start (72 h), then every 3 min (96 h) | yes (12 shown) |
| headlines | Vec<Headline> | start (120), every 3 min (150) | 18 titles |
| outlook_1h/4h/12h | Option<SwingEstimate> | start and every 3 min | yes (partial) |
| history_days | i64 (1/7/30) | UI | yes |
| history_trades | Vec<ClosedTrade> | every 10 s + after closes + on range change | first 60 rows |
| history_stats | Option<HistoryAnalytics> | with history_trades | yes |
| service_status | String | install check at start/manual | yes |
| bootstrap_status | Option<String> (python/MetaTrader5 runtime install progress); desk/tick loops are skipped while Some | startup | yes (topbar pill) |
| notice | Option<Notice{text,is_error,at_utc}> | actions | yes |
| busy_trade | bool, true while an order/close bridge call is in flight | actions | disables buttons |

Not in the snapshot at all: DB handle (engine.db is reachable but the UI never queries it), pending `orders` actions, margin warnings, connection errors text (bridge errors on desk fetch are swallowed -> just tick None), bridge/python health.

## B2. Nested structs
### Tick (mt5.rs:62) - symbol, time_utc, time_msc_utc, bid, ask. Rebased to UTC using detected server offset (bridge `_detect_offset`, refreshed hourly).
### AccountTrade (mt5.rs:71) - used for BOTH positions and pending orders (`kind` = "position"|"order")
ticket, symbol, side ("buy","sell","buy limit","sell limit","buy stop","sell stop","order"), kind, volume, price (entry / pending price), sl, tp (0 = none), profit (Option; positions only; bridge value, includes nothing but price P/L), potential (P/L at TP via order_calc_profit, cached), risk (P/L at SL, signed), swap, time_utc (open or setup time), comment, magic, source ("aurum"|"app"|"phone"|"web"|"ea"|"manual"), source_name.
- NOT shown: ticket, potential, risk, comment, magic, source/source_name, swap separately (it's merged into P/L), pending orders entirely.
- NOT available: per-position commission (bridge does not read `commission` for open positions; only history deals), current market price per position, margin per position, MAE/MFE.
### IntradayPoint - time_utc, cum_pnl, trade_pnl (one per CLOSED trade today; used by Guard-tab curve with x by index, time not displayed; trade_pnl unused).
### AccountInfo (mt5.rs:99) - connected, login, server, currency, trade_allowed (terminal AND account), balance, equity, floating (acct.profit), margin_free, margin_used, margin_level (Option, %), margin_call (SO call level), stop_out, realized_today (closed deals since guard day start, incl. commission/swap/fee), moved_cash_today (deposits/withdrawals/credits in window), start_balance (balance - realized - moved cash), today_pct (% of start balance), closed_count_today, wins_today, losses_today, last_loss_utc, consecutive_losses, intraday_curve.
- Shown: balance, equity, realized_today (topbar), intraday_curve (Guard), last_loss/consecutive_losses (feed Guard cooldown).
- NOT shown: login, server, currency symbol (UI hardcodes "$"), trade_allowed (Algo-trading off only appears as an order error text), floating (UI recomputes its own), margin_free/used/level/call/stop_out (NO margin display or warning anywhere), moved_cash_today, start_balance, today_pct (day % return), closed/wins/losses count today.
### SymbolSpec (mt5.rs:126) - contract, digits, point, tick_size, volume_step, volume_min, volume_max, stops_level_usd, value_per_lot ($ per 1.0 lot per $1 move, 30 s cache). Used: volume_step, value_per_lot. Unused: digits (UI hardcodes .2/.3), point, tick_size, volume_min/max, stops_level_usd (min SL/TP distance - not surfaced), contract.
### TickFlow (mt5.rs:151) - window_s, ticks, up, down, buy_pct (share of upticks among up+down ticks of bid over last 5 min - a bid-tick proxy, NOT real order flow/volume), per_min, typical_per_min (1 h baseline), activity (ratio), moved (bid change over window). Shown: buy_pct, activity, moved.
### ClosedTrade (mt5.rs:164) - position, symbol, side, volume, open_price, close_price, open_utc, close_utc, net (profit+commission+swap+fee), costs (commission+swap+fee), reason (target|stop|stop out|closed|closed here), closes (number of closing deals), source, source_name. Shown in list: side, volume, close_utc, duration (close-open), reason, net. NOT shown: open_price, close_price, open_utc as time, costs, symbol, position id, closes, source. Also feeds HistoryAnalytics.
### Fill/close result structs - FilledOrder{ticket,side,volume,price,tp,sl,profit,loss,warning}; PlaceOrdersResult{filled,error}; ClosedOrderResult{ticket,kind,price,volume,partial,warning}; CloseTradesResult{closed,error}. Only fill count/last price/volume and error text reach the UI (as notice text).
### GuardSnapshot (discipline.rs:18) - day_key, state (Open|TargetReached|Cooldown|Locked), can_trade (Open or TargetReached), realized_today, peak_pnl, giveback_from_peak, peak_lock_armed, peak_lock_floor, target_progress_pct, ceiling_progress_pct, loss_progress_pct (all 0..100), lock_reason, locked_at_utc, cooldown_remaining_secs, cooldown_reason, override_count, allow_override, warnings (Vec<String>), effective_rules (frozen DisciplineConfig for today), has_pending_rule_changes. Unused by UI: day_key, giveback_from_peak (numeric), peak_lock_armed, locked_at_utc, realized_today (only in TARGET HIT pill).
  - Rules (DisciplineConfig, config.rs:7): daily_profit_target 150, daily_profit_ceiling 400, peak_lock_arm_at 100, peak_giveback_limit 60, daily_loss_limit 100, loss_cooldown_secs 600, max_open_positions 3, max_total_lots 0.20, max_order_lots 2.0, max_batch_lots 5.0, scalp_time_warn_secs 180, require_stop_loss false, default_emergency_sl 35, warn_counter_trend true, news_block_mins 0, max_spread_warn 0.45, allow_override false.
  - Auto-lock triggers (discipline.rs:205-237): profit ceiling; peak give-back; daily loss limit. Cooldown after a newly seen losing trade. Target hit = soft warning only. Warnings also at 45% cushion to the floor and 60% of loss limit used. Day window is saved per day (day_start_utc/day_end_utc) so timezone edits cannot re-open a locked day. One override per day, phrase "I ACCEPT THE RISK".
### SetupRadar / TfRead / SessionInfo (indicators.rs:5-70)
TfRead {tf, dir Up|Down|Flat, ema20, ema50, rsi14, atr14, slope_5}; SessionInfo {local_hour, label, active_markets, quality Prime|Normal|Caution|Danger, note}; SetupRadar {verdict (BuyDip|SellBounce|AlignedUp|AlignedDown|Chasing|Chop|DangerSession), headline, favored_side, quality_score 0..100, mtf (M1,M5,M15,H1,H4 each only if >= 20 candles), vwap (M1 session VWAP since guard day start), stretch_atr, session, suggested_lot, cautions, yesterday_high/low, today_high/low}.
- Shown: verdict colour, headline, score, mtf dir pills, M1 RSI, stretch, cautions, session.label+quality, suggested_lot, favored_side (counter-trend warning), YH/YL/TH/TL.
- NOT shown: any EMA/ATR/slope numbers per TF (only direction), RSI/ATR of other TFs, radar.vwap (chart draws its own), session.note / active_markets / local_hour, M30/D1 trend.
- Day boundaries use the guard-local midnight (configurable offset), so "yesterday" = previous 24 h block of H1 bars, not the broker's daily bar or a session; Sat/Sun produce weird levels.
### UpcomingItem / CalendarEvent (analytics.rs:9, db.rs:18)
CalendarEvent: value_id, event_id, time_utc, country, currency, name, importance (1 low, 2 med, 3 high), unit, multiplier, actual, forecast, previous. UpcomingItem adds typical_1h_move (median |gold move| 1 h after past releases of same event_id, from M5 closes), samples, beat_pct_up, miss_pct_up (share of past releases where gold rose after actual>forecast / <forecast; needs >= 3 samples).
- Filter (analytics.rs:76-82): time in [now-900 s, now+hours], importance >= 2, `actual IS NULL`, and (currency == USD OR importance >= 3). So EUR/GBP/JPY/CNY medium events are dropped; ALL past events are dropped.
- Shown: name, currency, time, countdown, typical_1h_move, importance colour, chart markers/banner. NOT shown: forecast, previous, actual, unit/multiplier, country, samples, beat/miss stats, event_id.
### SwingEstimate (analytics.rs:18) - horizon_hours, price, likely_low/high (10th/90th pct of historical N-bar changes x event scale), typical_swing (median range), big_swing (80th pct range), bias_label (H1 EMA20 vs EMA50 gap > +-2), events_in_window. Computed from last 60 days of M5 (horizons <= 6 h) or H1; scaled up to 1.45x when upcoming events inside window; weekday/weekend-matched. Unused: price, big_swing, events_in_window.
### HistoryAnalytics / BucketStats (analytics.rs:30-50) - total, best, worst, by_hold (3 buckets), with_m15, counter_m15; BucketStats {label,count,wins,losses,net,win_rate (wins/decided),profit_factor (99.99 cap),avg_win,avg_loss}. All displayed except wins/losses counts of buckets and avg_* for non-total buckets. Not computed: expectancy, max drawdown, per-hour/day-of-week/session breakdown, per-side (buy vs sell) split, streaks, R-multiples, MAE/MFE, equity curve, daily P&L list.
### Headline (db.rs:34) - url, time_utc, source (feed name), title, domain, tone (-1..+1 keyword heuristic `gold_tone`, news.rs:95, NOT a real sentiment model). Shown: title + tone dot only.
### RetailSentiment (news.rs:21) - long_pct, short_pct, brokers Vec<(name,long%)>, formed_utc, source "FXSSI". Shown: long/short/source.
### Notice {text,is_error,at_utc}. ### Candle {time, open, high, low, close, tick_volume, spread(points)} - spread per bar unused (volume bars only).

## B3. Refresh rates (engine.rs spawn_loops)
| Data | Rate |
|---|---|
| UI repaint | 50 ms (>= 20 Hz) |
| tick | loop sleeps 80 ms between iterations; push socket delivers per tick when AurumTickPush service installed, else bridge IPC poll per iteration |
| desk (positions, orders, account, spec, guard, radar) | every 4th iteration (~320-400 ms) |
| candles (all 7 TFs) | every 15 s (tail refresh); the forming bar is live-patched by UI from tick bid, so OHLC of the last bar between syncs may drift from broker (high/low of intra-15s ticks are only reflected via bid at render time) |
| tick flow + history | every 10 s (code comment says 8 s) |
| calendar file ingest + RSS (4 feeds) + FXSSI + outlooks + upcoming + headlines | every 180 s |
| FXSSI / RSS fetches | blocking sequential inside that 3-min loop (up to 18 s per feed timeout) |
| calendar source | MT5 service `AurumCalendar.mq5` exports every 300 s to Common\Files\aurum_calendar.json (currencies USD,EUR,CNY,GBP,JPY; importance >= 1; history 730 days; ahead 14 days); ingested only when file mtime changes |

## B4. Bridge commands (assets/mt5_bridge.py; NDJSON over stdin/stdout, one persistent hidden Python process, one request at a time under a mutex; main() at line 947)
Auth: `place_orders`, `modify_sltp`, `close_trades` require a per-session random token (check_auth). Bridge also has own hard lot caps (env AURUM_MAX_ORDER_LOTS/BATCH_LOTS, default 2.0/5.0; per-call can only tighten). Every command accepts `symbol` (host injects the configured symbol) and auto-detects broker Gold symbol if the preferred one cannot be selected (`pick_gold_symbol`). All timestamps rebased to UTC using detected server offset.
1. `tick` {symbol} -> {connected, server_offset, tick{symbol,time_utc,time_msc_utc,bid,ask}} or {connected:false} / {connected:true, tick:null}.
2. `desk` {day_start_utc, symbol} -> {connected, symbol, server_offset, positions[], orders[] (pending orders from mt5.orders_get), account{...see B2}, spec{...}}. Computes realized_today etc. from history_deals_get for the 7 days before day_start through now+120 s (grouped by position_id; a position counts on its LAST closing deal's time). Returns {connected:false,...} if terminal not running.
3. `rates` {tf M1..D1, count<=10000 (default 500) | start_utc[,end_utc]} -> rows [time,o,h,l,c,tick_volume,spread]. Rust only ever asks 200-1500 bars; DB keeps whatever was fetched.
4. `tick_flow` {window_s 300, baseline_s 3600} -> flow{window_s,ticks,up,down,buy_pct,per_min,typical_per_min,activity,moved} or null.
5. `history` {from_utc (default now-30d)} -> trades[] (ClosedTrade; closed positions only, entries in/out grouped by position id; excludes still-open positions; sorted newest first, max 1500). Looks 14 days before from_utc to catch opening deals.
6. `place_orders` {side, volume, profit $, loss $, count 1..20, max_order_lots, max_batch_lots} -> {filled[],error}. Market (DEAL) orders only, ask/bid price, deviation $0.25, magic 261208, comment "aurum", auto filling mode; TP/SL specified in DOLLARS PER ORDER and converted to price levels via order_calc_profit (`_level_from`), fit to tick size, checked vs broker stops level; requote retry once; on INVALID_STOPS sends bare then applies SL/TP; if a requested stop cannot be set the fill is closed immediately (`_close_unprotected`); recomputes levels after slippage/partial fill. Supports sequential batch; stops batch on first warning/error.
7. `modify_sltp` {ticket, sl, tp} -> {ticket, sl, tp}; position-level only (TRADE_ACTION_SLTP); None keeps existing. Used by Move-to-BE and +SL.
8. `close_trades` {tickets[]} -> {closed[],error}; market close of each position at current bid/ask (comment "aurum close"); if ticket is a pending order it is cancelled (TRADE_ACTION_REMOVE). Full volume only (the helper `_close_one(ticket, volume)` supports partial but no command exposes it).
9. `shutdown` (host only).
NOT in the bridge at all: pending order placement (limit/stop), pending order modify, partial close, close-by/hedge, reverse, trailing stop, account margin check before order, symbol list/search, market depth/DOM, real traded-volume/order-flow, D1 "open" of day/week (only via rates), quotes for other symbols (DXY, US10Y, silver...), tick history to the UI, terminal news, deal-by-deal history (only per-position aggregates), balance operations list, order history (cancelled/expired pendings), calendar (done by MQL5 service + file instead).

## B5. Host-side MT5 helpers (src/mt5.rs)
`Mt5Bridge::call`, fetch_desk (line 638), poll_tick (648), fetch_rates (667), fetch_tick_flow (703), fetch_history (714), place_orders (723), modify_sltp (748), close_trades (755), take_push_line/handle_push_client/run_tick_push_listener (hardened TCP listener on 127.0.0.1:47331, 64 KB buffer, 10 s first-line / 300 s idle timeouts, max 4 clients), ensure_python_runtime (line 356; auto-creates private venv / portable Python and pip-installs MetaTrader5 - progress goes to `bootstrap_status`), is_mt5_running (tasklist), launch_mt5_terminal (searches origin.txt and Program Files), close_mt5_terminal, install_mt5_services (copies/compiles/registers the two MQL5 services).

## B6. Engine actions available to the UI (engine.rs)
place_orders (guard pre-check then bridge), close_tickets, move_to_breakeven, set_position_sltp, lock_for_today, try_override_lock, done_for_today, set_history_days, save_new_config, trigger_install_services, set_notice/clear_notice. Only one trade command in flight (`busy_trade`); close_tickets silently returns if busy; move_to_breakeven/set_position_sltp are not blocked by busy.

## B7. SQLite DB (src/db.rs; file %LOCALAPPDATA%\Aurum\aurum.db, WAL; config at same folder config.json). Schema:
- `candles(tf, time_utc, o,h,l,c, tick_volume, spread)` PK (tf,time_utc). Functions: upsert_candles, get_candles(tf, from?, to?, limit<=15000), last_candle_time. Current local DB (checked read-only): M1 ~5.8k bars (since 2026-12-05), M5 5.2k, M15 5.1k, M30 5.0k, H1 5.0k, H4 2.2k (back to 2025-12-11), D1 364. Legacy repo data/gold.db has much more (M1 178k, M5 104k, M15 35k, H1 8.7k, H4 2.2k, D1 363) and is only used as a one-time seed (<= 5000 rows per TF) if the Aurum DB is empty. The chart can show at most 1500 bars per TF because the snapshot loads `limit 1500` and there is no lazy history load on pan.
- `calendar_events(value_id PK, event_id, time_utc, country, currency, name, importance, unit, multiplier, actual, forecast, previous)` idx on time and (event_id,time). Functions: upsert_calendar, get_calendar_events(from,to,min_importance), get_events_by_event_id. Local DB holds ~20.3k rows, 17.9k with `actual` (730 days history incl. past releases with actual/forecast/previous) up to 2 weeks ahead, currencies USD/EUR/CNY/GBP/JPY, importance >= 1. This is the data source for past-event chart markers and "actual vs forecast" - NOT currently exposed.
- `headlines(url PK, time_utc, source, title, domain, tone)` idx time. Functions: insert_headlines (INSERT OR IGNORE), get_headlines(limit). ~374 rows locally.
- `discipline_days(day_key PK, peak_pnl, locked, lock_reason, locked_at_utc, override_count, cooldown_until_utc, cooldown_reason, last_seen_loss_utc, effective_rules_json, day_start_utc, day_end_utc)`. Functions: load_discipline_day, latest_discipline_day, save_discipline_day. Gives history of guard days (locked? peak? reason? rules) - never shown for past days.
- `meta(key, value)` (calendar file mtimes). get_meta/set_meta.
- NOT in Aurum DB: closed trades / deals (history is re-queried from MT5 every 10 s; no local persistence, no records of which Aurum setups/verdict existed at entry), account equity/balance snapshots over time, tick data, order/audit log (overrides are only a counter), news reactions table (legacy gold.db has `event_reactions` 9.2k rows written by the separate `gold-mcp` Python collector; Aurum itself ignores it and recomputes reactions from M5 candles).

## B8. Computation modules
- indicators.rs: ema_series (seeded with first value), rsi_last (Wilder 14), atr_last (Wilder 14), compute_vwap (typical price x tick_volume since day start), analyze_tf (needs >= 20 bars; trend = EMA20 vs EMA50 with flat band 0.08 x ATR14), classify_session (UTC-hour based: Rollover 22-24, London-NY overlap 12-16, London 6-12, Late NY 15-22 [overlap rule hits first], Asia otherwise; weekends -> "Weekend CFD"; labels do not follow the user's timezone), suggested_lot_for_equity (equity/4000 clamp 0.01..0.10), build_setup_radar (verdict table: 15m dir x 1m dir; score 92/84 A+, 66 aligned, 38 chasing, 25 chop, 10 danger, -15 Caution session, -20 wide spread), yesterday/today H/L.
- analytics.rs: upcoming_with_reactions, estimate_swing, analyze_history (see B2).
- discipline.rs: day windows, guard state machine, check_order_allowed, snap_volume_half_up.
- news.rs: RSS (FXStreet News, FXStreet Analysis, Investing Metals, Mining.com Gold; keyword filter gold|fed|cpi|nfp|iran...), `gold_tone` regex scoring, `fetch_fxssi_sentiment` (https://c.fxssi.com/api/current-ratios -> XAUUSD average long %; per-broker values kept), `ingest_mt5_calendar`.
- sound.rs, config.rs (see A1, B2). mcp.rs: `Aurum.exe --mcp` stdio JSON-RPC server with 4 tools: get_setup_radar (from DB candles, no live tick), get_iron_guard_status, get_upcoming_news(hours_ahead), get_swing_outlook(horizon_hours). No UI relation except the "Copy MCP JSON Config" button.

## B9. Data that EXISTS but is NOT shown in the UI
- Pending orders (`desk.orders`) - fetched every desk step, never drawn or listed; no UI to place/cancel them (close_trades can cancel by ticket but no UI path).
- Account margin block (margin_free/used/level/call/stop_out), floating, currency, login, server, trade_allowed, start_balance, today_pct, wins/losses/closed counts today, moved_cash_today.
- Per-position: ticket, swap as separate number, potential ($ at TP), risk ($ at SL), source/source_name/comment/magic.
- Closed trades: open_price, close_price, open time, costs (commission+swap+fee), symbol, source, closes; there is no chart markers for them.
- Symbol spec: digits, tick_size, volume_min/max, stops_level_usd (minimum stop distance).
- Candle `spread` column; Candle history deeper than 1500 bars in SQLite (M1 up to ~5.8k, H1 5k, D1 364) and in legacy gold.db.
- Radar: per-TF EMA20/EMA50/ATR/RSI/slope, VWAP number, session note and active markets.
- Past calendar events with actual/forecast/previous/unit for USD/EUR/GBP/JPY/CNY (730 days in DB); forecast/previous for upcoming events; EUR/GBP/JPY/CNY medium-impact events (dropped by filter); beat_pct_up/miss_pct_up/samples.
- Headlines: time_utc, source, domain, url, numeric tone.
- FXSSI per-broker long % list and `formed_utc`.
- Swing outlook: big_swing (80th pct range), events_in_window, reference price.
- Tick flow: raw tick counts, up/down counts, per-min rates.
- Guard: day_key, giveback_from_peak, locked_at_utc, override_count (except text), `discipline_days` history of previous days.
- Tick timestamps (latency/stale indicator) and `desk.connected`/`server_offset`.
- Config fields without UI: default_emergency_sl, news_block_mins, max_spread_warn.

## B10. Data NOT available at all (would need new bridge commands / sources)
- 24h change / % change: not computed anywhere. Derivable from D1 candle (snap.candles["D1"], last 300 bars; open of today's D1 bar is broker-server-time day, not the guard-local day) or H1 bars, but there is no field.
- Day open / week open / month open: not computed (the D1 candle open = broker day open; week open must be derived from D1 with broker-week rules). Currently only yesterday/today high-low from H1 (guard-local day).
- Previous day close, pivots, ATR% of day, daily range so far: not computed (could derive from D1/H1).
- Past calendar events on the chart: chart markers use `snap.upcoming` (future only, `actual IS NULL`); the DB has the past rows but `get_calendar_events` is not called for the window behind the visible bars, and there is no reaction-per-event data on the chart.
- Per-position commission and open-position cumulative swap breakdown (swap value is available; commission not read from MT5 for open positions).
- Closed-trade markers/history with entry/exit prices on chart: ClosedTrade has open/close prices and times, but nothing feeds the chart and trades are only kept for the selected 1/7/30-day window (and only the latest 60 shown).
- Headlines with real sentiment / relevance / impact: only a naive keyword tone score; no summaries, timestamps in UI, or links.
- Real market flow / crowd positioning: "5m Tick Pressure" is up-tick vs down-tick count of BID changes (a proxy, no volume, no aggressor side); "Retail Sentiment" is FXSSI long/short % only (no COT, no ETF flows, no order book, no big-player positioning).
- Correlated markets (DXY, US10Y yields, silver, equities, VIX), real-time spread history, swap rates/rollover schedule, broker trading hours/next market close, margin required for a prospective order (order_calc_margin is not called), maximum affordable lots.
- Account history (balance/equity curve over time, deposits list, daily P&L calendar) beyond today's intraday curve.
- Bid/ask history, tick-by-tick data for the UI, Level-2.
- Pre-trade risk preview in $ based on current spec (UI computes spread cost and $/ $1 move only; no "risk at SL in % of equity").
- Indicators beyond EMA20/50, VWAP, RSI14 (M1 text only), ATR14 (stretch only): no Bollinger, MACD, Fibonacci, volume profile, session high/low (Asia/London ranges), round-number levels.

## B11. Notable quirks / risks worth knowing before a rebuild
1. Chart preview TP/SL units mismatch (A3 item 10).
2. Guard-tab and Setup-tab share a stale `draft_config` (cockpit.rs:986-988, 1334-1336) - saving from either overwrites symbol/timezone/sound with draft values (and the draft never re-syncs after auto symbol detection or external config change).
3. Per-position P/L in the list is recomputed from the live tick (+swap) while the chart badge uses the bridge's cached `profit` (no swap) -> numbers can differ.
4. The win/loss chime sums last cached P/L of vanished tickets (not realized deal result) and triggers for closes made elsewhere.
5. Time axis, history times, VWAP reset, "Today" all use `timezone_offset_mins` (default +07:00); session shading and session labels use UTC hours - they are not tied to the user's timezone.
6. The snapshot clone each frame includes ~10k candles + headlines; the chart clones the bar Vec and recomputes EMAs/VWAP/M15 EMAs every frame (fine at 20 Hz, but relevant if the rebuild adds panes/indicators).
7. Weekend: radar session = "Weekend CFD" (Caution), shading skips Sat/Sun; broker symbol is a 24/7 CFD (XAUUSD247) so candles exist on weekends.
8. Trade ticket batch count UI max 5 though backend supports 20; Iron Guard defaults max 3 open positions / 0.20 total lots can block orders silently except for the notice banner (red, 8 s).
9. UI strings use "x"/"->" ASCII instead of unicode arrows; some places use "." where a separator dot was intended in this document (the source uses a middle dot).
10. Existing tests: src tests in analytics.rs, indicators.rs, discipline.rs, news.rs; tests/test_mt5_bridge.py (fake MetaTrader5 module). No UI tests.
