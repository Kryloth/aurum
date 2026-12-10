# Phase 6 build plan: Trade tab and Orders dock

Argues from `plan.md` (Phase 6) and `design.md` ("Right panel tabs" Trade and Order ticket,
"Layout and the fixed-slot rule", "Settled after a builder's read"), with parity items D3.1-D3.23
in `parity-old-app.md` and Aurum's own features in `aurum-before.md` (radar, armed switch, Safe
lot, counter-trend warning, Move SL to BE, +SL, overhold alert). Where they disagree, the design
wins. Started 2026-12-10 on Mulla's "Just finish aurum first until everything is done". Built by
Eurielle, a fresh review after each part.

Standing rules for this phase: every live order path stays behind the armed switch and the
two-step buttons, and in demo mode every engine action is refused; the Iron Guard's rules do not
change; figures come from MT5's data (Mulla, 2026-12-10), so the ticket's levels and amounts come
from `order_math` on the broker's value per lot and tick size, and P/L from the tick as the
chart shows it.

**Phase done check:** `tools/verify-aurum.ps1` exits 0 on the final head; off-screen shots of the
Trade tab (normal, cooldown, locked, ticket armed with 1 and 3 orders) and of the Orders dock
(positions and pending orders, closing locked and unlocked) show every item of D3.1-D3.23 with its
texts; the slot test passes with 0 and 8 positions; no change to `discipline.rs`, the engine's
order calls or the bridge's order commands.

## Part A: the order ticket (D3.1-D3.9, design "Order ticket")

- One compact ticket: Sell | Buy as one 36 px segmented row with live prices; Lots, Take profit
  and Stop loss rows with `−5 −1 [value] +1 +5` steppers (the stepper contract in plan.md: lots
  move in the broker's volume step, clamped to the minimum volume and the guard's per-order cap;
  TP/SL in whole dollars, at least $1; pressing a TP or SL button turns that band on); each band
  shows its price, its distance and "if hit" (or "if all N hit") on a second line, or "Off"; the
  basis line (entry now, spread cost, value per $1); Orders 1-5 + Any (1-20); Safe lot; the armed
  switch (starts locked); the counter-trend warning; the Go button text (D3.8) and the note line
  (D3.9), keeping the last result.
- The plan is one pure function, `ticket_plan(...) -> TicketPlan`, built on
  `order_math::level_for_amount`, the half-up lots snap and the spec; the Go button sends only
  when the plan is valid and the ticket armed.
- Locked and Cooldown cover the ticket with `widgets::overlay` holding today's override controls
  and strings; the overlay lets wheel scrolling through (Phase 1 review note).
- **Done:** unit tests for `ticket_plan` (Mulla's case 0.05 lots, $25 target, buy at 3,773.60 ->
  3,778.600; a sell; 3 orders; invalid lots; a band off), the stepper contract (0.05 + (+5) =
  0.10; 0.01 + (−5) = 0.01; $25 + (+1) = $26; a TP button turns the band on), the Go label and
  the note texts, and a Harness test that the Go button sends nothing while locked; shots of the
  ticket locked, armed with 1 and 3 orders, and under the Locked and Cooldown overlays.

## Part B: the rest of the Trade tab

- Radar card 112 px with room for 3 caution lines; the guard status line (one line, soft
  warnings rotate in it); book tiles (D3.15-D3.16, same-symbol positions only); the Today card
  with the target, ceiling and loss-limit bars. All fixed slots.
- **Done:** unit tests for the book tiles' figures (net lots, per $1 move, spread total, all
  targets hit, all stops hit with "N with no stop"); the slot test with 0 and 8 positions; shots
  in the three guard states.

## Part C: the Orders dock (D3.11-D3.23)

- Header: "N open · M waiting", the floating total with % of equity, the closing lock switch
  (locked by default), bulk Close losers / winners / all (two-step, counts, tooltips, results).
- Rows of one fixed height for positions then pending orders: side badge, lots, kind pill for
  pending, P/L with % of equity (the same figure as the chart); the path strip (entry -> target,
  if stopped, if hit), the progress bar, the facts line (closes at, to target, to stop, per $1,
  spread cost), the foot (source badge and tooltip, open time and age, stop, swap), Stop to entry
  and +SL (disabled when they do not apply, never hidden), Close / Cancel (two-step). OVERHELD in
  place. Row click toggles the chart focus.
- +SL is rebuilt on `order_math::level_for_amount` (tick-snapped), replacing the hand formula
  (notes.md, Phase 5 "Things to know").
- **Done:** unit tests for the row figures (if stopped / if hit signs and the locks-profit case,
  progress clamped 0-100, to target / to stop "reached", the bulk counts and their tooltips), +SL
  at `level_for_amount`'s level, a Harness test that Close sends nothing while closing is locked;
  the slot test; shots with positions and pending orders, closing locked and unlocked.

## Each part

Test first; `tools/verify-aurum.ps1` PASS before its review; a fresh reviewer from the part's start
commit; one scoreboard line per review; notes in `notes.md` under "Phase 6".
