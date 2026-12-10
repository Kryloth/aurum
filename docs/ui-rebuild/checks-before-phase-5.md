# Checks before Phase 5: money types, boundaries, render checks, one verify command

**Status:** approved by Mulla on 2026-12-10. Three corrections made while building (task 3's
screenshot check by eye, task 5's tag check limited to tags that fit, three unused money
operations left out) were approved by Mulla the same day: "Yes, approve all".
**Branch:** `ui-rebuild` at `b230749` (Phases 1-4 complete and reviewed, 209 Rust tests pass).
**Read with:** `plan.md` (its global constraints apply to every task here), `notes.md`, `design.md`.

## Why

Every review in Phases 1-4 found real faults after the builder's tests had passed. Each fault
was something a cheaper, automatic check could have caught:

| Fault a review caught | What stops it from now on |
|---|---|
| The ticket preview drew a dollar amount as a price distance (Mulla found it in use) | Money types: mixing dollars and prices no longer compiles (tasks 2-3) |
| News stems drawn as 1 px dashes that egui rounds away | A dash check (task 5) |
| Order tags piling up on the price axis | An axis-tag overlap check (task 5) |
| UI files import storage and bridge types directly | A boundary test (task 4) |
| A plain click on a stop tag sent a real modify | Already tested (Phase 3 fix pass); kept |
| A mistyped demo flag started the live app off-screen | Already tested (exit 2 on unknown flags); kept |

Then one command, `tools/verify-aurum.ps1`, runs all of it plus an off-screen screenshot pass
and says PASS or FAIL (task 6). Phase 5 resumes only after it passes.

## Goals

1. Four feature notes record what Mulla decided in Phases 1-4, so no later phase undoes it.
2. The shared data types live in a neutral module the UI may import; the UI never imports
   storage (`crate::db`) or the bridge (`crate::mt5`), and never writes engine state directly.
3. `Price`, `Dollars` and `Lots` label every value that decides or sends an order.
4. Axis tags never overlap, and no dash is too short to reach the screen, enforced by tests.
5. `tools/verify-aurum.ps1` exits 0 with PASS on this branch, and nothing appears on Mulla's screen.

## Non-goals

- No change to what the app shows or does. Every task here is a refactor or a new check; the
  demo screenshots before and after task 3 must look the same.
- No change to the Iron Guard's rules or behaviour (`src/discipline.rs`): its types change, its
  decisions do not. Every existing guard test passes unchanged except for wrapping values.
- No change to anything on disk or on the wire: the config JSON, the database and the bridge
  messages are written exactly as today's code writes them (task 2's fixture proves it).
- Statistics and display figures stay plain `f64` (Mulla, 2026-12-10, "the middle way").
- No clippy lint gate (my call: there is no clean clippy baseline today; adding one is its own job).
- Phase 5 itself is not designed here: it runs from `plan.md`'s Phase 5 once these checks pass.

## Constraints (in addition to plan.md's global constraints)

- Real money: never run the app without `--demo`; never call the bridge's `place_orders`,
  `close_trades` or `modify_sltp` outside unit tests with the fake MetaTrader5 module. Never touch
  `C:/Users/Kryloth/Documents/gold-mcp`, any `Aurum.exe` outside `target/`, or the running Aurum
  and its `mt5_bridge.py` processes.
- Every app run goes through `tools/hidden-shot.ps1`. Never launch `Aurum.exe` directly.
- No new crates in Aurum's own `Cargo.toml`. The compile-fail probe (task 6) is a separate tiny
  crate under `tests/` that uses only `serde`, already in the local cargo cache.
- `src/model/money.rs` and `src/order_math.rs` depend on nothing but `std` and `serde`, so the
  compile-fail probe can include them as they are.

## The decision Mulla made: the middle way

Typed (`Price`, `Dollars`, `Lots`):
- `src/order_math.rs`: every public function.
- The draggable order lines (`src/ui/chart/overlays/order_lines.rs`): `OrderPreview`,
  `OrderLine.price`, `preview_level`, `preview_amount`, `move_profit`, `level_price`.
- The order ticket and its steppers in `src/ui/cockpit.rs` (lots, target and stop amounts).
- The engine's order calls in `src/engine.rs`: `place_orders(side, volume: Lots, profit:
  Option<Dollars>, loss: Option<Dollars>, count)`, `set_positions_sltp(tickets, sl: Option<Price>,
  tp: Option<Price>)`, `move_to_breakeven(ticket, entry: Price, side)`. The engine unwraps to
  `f64` only where it calls the bridge.
- The config limits in `DisciplineConfig` (`src/config.rs`): `daily_profit_target`,
  `daily_profit_ceiling`, `peak_lock_arm_at`, `peak_giveback_limit`, `daily_loss_limit`,
  `default_emergency_sl` become `Dollars`; `max_total_lots`, `max_order_lots`, `max_batch_lots`
  become `Lots`. `max_spread_warn` stays `f64` (a display warning).
- The guard's checks in `src/discipline.rs`: `check_order_allowed(.., open_lots: Lots,
  order_volume: Lots, .., volume_step: Lots)`, `realized_today: Dollars` wherever a lock is decided,
  and `GuardSnapshot`'s `realized_today`, `peak_pnl`, `giveback_from_peak`, `peak_lock_floor`.
  The `*_pct` fields stay `f64`.
- In the shared position type (`AccountTrade`): `volume: Lots`, `price`, `sl`, `tp: Price`. In
  `ClosedTrade` (it feeds the closed-trade order lines): `volume: Lots`, `open_price`,
  `close_price: Price`.
- Every other public function or field in the typed files that takes or returns a price, a
  dollar amount or lots is typed too: `check_stop_distance`'s `price`, `bid`, `ask`;
  `potential_prices`, `live_profit`, `preview_entry`, `apply_drag`'s `at`, `Book.quote:
  Option<(Price, Price)>`, and the returns of `move_profit`, `preview_amount`, `preview_level`.
  Price distances stay `f64` (`stops_level`, `tick_size`, `value_per_lot`).
- Not typed, unwrapped and rewrapped at the seam: `DisciplineDayRow.peak_pnl` (a database row),
  `config::positive_finite` (also used by the bridge), and `SymbolSpec`.

Plain `f64` (my call, inside "display stays plain"): `AccountTrade.profit`, `potential`, `risk`,
`swap`; everything in `AccountInfo`; candles; analytics, reactions, indicators, history stats.

## The money types (`src/model/money.rs`)

```rust
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Price(f64);   // same shape for Dollars and Lots
```

- The field is private. In: `Price::new(f64)`. Out: `.get() -> f64`. Every crossing is a visible,
  greppable call.
- `Price` has no arithmetic. A dollar amount becomes a price in exactly one place,
  `order_math::level_for_amount(buy, lots: Lots, entry: Price, amount: Dollars, level,
  value_per_lot: f64, tick: f64) -> Price`, and a price becomes dollars only in
  `order_math::amount_at(buy, lots: Lots, entry: Price, at: Price, value_per_lot: f64) -> Dollars`.
  `snap_to_tick(price: Price, tick: f64) -> Price`.
- All three: comparisons with their own type, `ZERO`, and `Display` that forwards to `f64`'s, so
  `{:.2}` keeps working. (Built: `is_finite()` on `Lots` only, the one type the guard checks.)
- `Dollars`: `+`, `-`, unary `-`, `Sum`, `max`, `scale(f64) -> Dollars` (the
  guard's `* 0.45`), `round_cents()` (the `* 100.0).round() / 100.0` pattern), `ratio(Dollars) -> f64`.
- `Lots`: `+`, `-`, `Sum`, `times(count: usize) -> Lots` (a batch), `exceeds(cap: Lots, eps: f64)
  -> bool` (keeps each compare's own tolerance: `1e-9` for the per-order and batch caps, `1e-6`
  for the total), `snap_half_up(step: Lots) -> Lots` (moves `discipline::snap_volume_half_up`
  here, same maths). The ticket's own snap (`cockpit.rs` `order_lots`) stays as it is: unifying
  the two would change rounding, which is out of scope.
- Any other arithmetic uses `.get()` in the line that needs it (for example
  `daily_limits_differ`, and `move_to_breakeven`, which unwraps `entry` at the top of its
  closure, since its `+ 0.05` is a price distance). A `Price::new(..)` built from a `Dollars` or
  `Lots` value's `.get()` is a review finding.
- The guard's hard-coded volume step (`engine.rs:818`, `0.01`) becomes `Lots::new(0.01)`; reading
  the broker's step instead would change the guard, which is out of scope.
- `#[serde(transparent)]` keeps every JSON field a bare number, so the config file, the bridge
  messages and the MCP output are byte-identical.

## Tasks

Each task: test first, `cargo test` and the Python suite green, one or more small commits
(plan.md's commit rules), notes written to `notes.md` under a heading "Checks before Phase 5".

### Task 1: feature notes
Create `docs/features/` with four notes, 15-25 lines each: what the feature is, what Mulla
decided, how it works, what to expect, the test that guards it.
- `chart-sessions-and-overlays.md`: sessions on every timeframe including 4h and 1D, the news
  banner, stems and arrows, the fixed-slot layout.
- `draggable-order-lines.md`: TP/SL grips; a click without a drag sends nothing to the broker; the
  preview equals the real target; merged TP lines show ×N and move all.
- `order-ticket-and-steppers.md`: lot steppers +0.01/+0.05 (one broker volume step), dollar
  steppers, two-step arming, demo mode refuses every engine action.
- `offscreen-demo-screenshots.md`: `--demo`, `--dump-frame`, `tools/hidden-shot.ps1`, unknown
  flags exit 2.
Sources: `notes.md`, `design.md`, `plan.md`, and the Phase reviews in `notes.md`.
**Done:** four files exist, each 15-25 lines, each names at least one existing test by its function name.

### Task 2: the neutral model module (no type changes yet)
- Create `src/model/mod.rs` (declared in `main.rs`). Move, unchanged: from `src/db.rs` `Candle`,
  `CalendarEvent`, `Headline`; from `src/mt5.rs` `Tick`, `AccountTrade`, `IntradayPoint`,
  `AccountInfo`, `SymbolSpec`, `DeskPayload`, `TickFlow`, `ClosedTrade`. Leave
  `pub use crate::model::{..};` in `db.rs` and `mt5.rs` for the names non-UI code still uses
  through them, and no others, so no unused-import warning appears (drop `Utc` from
  `cockpit.rs` too if the notice change leaves it unused).
- The config fixture, made now with today's types so task 3 is held to it: in `config.rs`'s
  test module (the load and save functions are private), a test loads each input under
  `tests/fixtures/config/` (`default.json`, `every-limit-set.json`, and `integer-limits.json` with
  `"daily_loss_limit": 100`), saves it, and compares with the checked-in `*.expected.json` written
  by today's code (so `100` comes back as `100.0`, as it does today).
- Point every `src/ui/**` use of these types at `crate::model` (today 15 uses in 13 files, all
  printed by `grep -rn "crate::db\|crate::mt5" src/ui`).
- Replace the direct state write at `src/ui/cockpit.rs:1368` with
  `engine.set_notice("Copied Aurum MCP JSON config to clipboard.", false)` (the method exists).
**Done:** `cargo test` passes, no test removed, the new config fixture test among them; no new
warnings in `cargo build --release`;
`grep -rn "crate::db\|crate::mt5\|state.write()" src/ui` prints nothing.

### Task 3: the money types (needs task 2)
- Create `src/model/money.rs` with `Price`, `Dollars`, `Lots` as above, and unit tests for every
  operation. The serde tests (a `Price` serializes to `3773.6`, not `{..}`) go in
  `src/model/mod.rs`'s test module, because they need `serde_json`, which the probe lacks.
- Change the typed scope listed under "the middle way", starting from `order_math.rs` and working
  outwards until it compiles.
**Done:** `cargo test` green; task 2's config fixture test passes unchanged; the existing guard tests pass
with only value wrapping changed; the demo screenshots of `trade`, `trade` with `--demo-open ticket`, and `--demo-state locked`
show the same orders, levels, amounts and guard text as the same shots taken before the change.
(Corrected while building: the demo follows the wall clock, so two runs of one shot are never
pixel-identical; the shots are compared by eye, the clock and time axis set aside.)

### Task 4: the boundary test (needs task 2)
Create `tests/architecture_boundaries.rs` (an integration test; it reads files, it does not link
the binary):
- Walk every `src/ui/**/*.rs`, strip `//` comments, collapse whitespace around `::`, and fail
  listing `file:line` for any of: `crate::db`, `crate::mt5`, `use crate::{` groups naming `db` or
  `mt5`, `rusqlite`, `reqwest`, `.state.write()`.
- Walk `src/model/money.rs` and `src/order_math.rs` and fail on any `use` other than `std::`,
  `serde::`, `crate::model::money` and `super::` (the test modules' `use super::*;`), which keeps
  the compile-fail probe working; fail too if either file is missing, since the probe includes
  them by path.
- Unit tests of the scanner itself on in-memory strings: it catches `use crate::db;`,
  `crate :: mt5::Tick`, `use crate::{config, db};` and `engine.state.write().x = y`; it ignores the
  same text inside a `//` comment.
My call: a deny list, not the guide's allow list. The UI legitimately uses `crate::sessions`,
`crate::order_math`, `crate::explain` and others; an allow list would fail on day one.
**Done:** the test passes; adding `use crate::db;` to any `src/ui` file makes it fail naming that
file and line (try once, then revert).

### Task 5: render checks
- Axis tags (`src/ui/chart/labels.rs`, test module): for 1,000 seeded sets (a small LCG in the
  test, no crate) of 1-12 `AxisTag`s with random `y` in an axis 200-900 px tall, weights drawn from
  `WEIGHT_TAG`, `WEIGHT_PRICE`, `WEIGHT_HELD`, `WEIGHT_POINTER`, and some two-line tags:
  when the tags' heights plus a 1 px gap between each pair fit the axis, `resolve_axis` returns
  rects at least 0.999 px apart vertically (`stack` merges blocks with a `1e-3` slack), every one
  inside the axis. (Corrected while building: tags that do not fit are clamped onto the axis by
  `tag_rect` and must overlap, so that case is left out; at least 800 of the 1,000 cases fit.)
- Dashes (`src/ui/chart/overlays/draw.rs`, test module): for 1,000 seeded `(from, to, dash, gap)`
  including `dash` below 1, `dashes` returns no segment shorter than `MIN_DASH_PX` (2.0) and none
  outside `from..to`.
- The one bypass: `src/ui/chart/overlays/series.rs:58` draws with `Shape::dashed_line`. Add
  `draw::dashed_polyline(painter, pts, dash, gap, stroke)` built on `dashes` along the path's
  length, and use it there.
- Add to `tests/architecture_boundaries.rs`: no `dashed_line` (any variant) in `src/ui/**`
  outside `overlays/draw.rs`.
- The existing click-without-drag, exit-2, `SlotRegistry` and disconnected-`FakeBroker` tests stay.
**Done:** the new tests pass; the dash test fails if `MIN_DASH_PX` is set to 0.5, and the tag test
fails if the literal gap in `resolve_axis` (`labels.rs:180`) is set to -2 (each tried once by hand,
then reverted).

### Task 6: `tools/verify-aurum.ps1` and the compile-fail probe (needs tasks 3-5)
The compile-fail probe, `tests/compile_fail/` (its own `Cargo.toml`, `[workspace]` empty so it
stands alone, dependency `serde` with `derive` at the version in Aurum's `Cargo.lock`, its own
`Cargo.lock` committed, always run with `--offline`):
- `src/lib.rs` includes the real files by path:
  `mod model { #[path = "../../../../src/model/money.rs"] pub mod money; }` and
  `#[path = "../../../src/order_math.rs"] pub mod order_math;`
- A good call, always compiled: `level_for_amount(true, lots, entry, amount, ..)` with the right
  types.
- Behind `--features bad`: the original bug, amount and entry swapped. Expected: error E0308.
The script, run as `powershell -NoProfile -ExecutionPolicy Bypass -File tools/verify-aurum.ps1`:
1. Doctor: `cargo` and `python` are found; prints the branch, the head and any uncommitted
   files (it does not refuse them, because a builder runs it mid-work).
2. `cargo build --release`; FAIL on error; prints the warning count.
3. `cargo test`; FAIL on any failure.
4. `python -I -m unittest discover -s tests`; FAIL on any failure.
5. The probe: `cargo check --offline` in `tests/compile_fail` must pass, and
   `cargo check --offline --features bad` must fail with `E0308`. Anything else is FAIL.
6. Screenshots, each through `tools/hidden-shot.ps1`, into
   `target/verify/<yyyyMMdd-HHmmss>/`: `trade`, `trade` with `--demo-open ticket`,
   `--demo-state locked`, `--demo-open desk`, and `history`. `verify-aurum.ps1` itself refuses to
   start any shot whose arguments lack `--demo`. A shot that times out (exit 124) is FAIL.
7. Each PPM: header `P6`, all five the same size and at least the app's minimum window, and not
   blank (at least 50 distinct colours); then converted to PNG with `System.Drawing` next to it.
   (The exact size depends on the display scale, so it is not fixed.)
8. A table of steps with PASS/FAIL and time; exit 0 only if every step passed.
It never starts `Aurum.exe` except through `hidden-shot.ps1`, never without `--demo`, and never
stops or touches another process.
**Done:** on a clean `ui-rebuild` head the script prints PASS and exits 0, five PNGs exist and
look right when opened, nothing appeared on screen; breaking any one step (one failing test, the
probe's bad call compiling, a blank frame) turns it into FAIL with exit 1.

### Then: Phase 5
Phase 5 runs from `plan.md` (top strip and account strip, with the Phase 1 pop-over child-area fix
from `notes.md:122` folded in), under the trust system: its done predicate first, a builder,
`tools/verify-aurum.ps1` at L3 and L4, a fresh reviewer, and one scoreboard entry counting what the
checks caught against what only the review caught.

## Cases the design implies and no task tests yet (my list, most likely first)

1. A config saved by the live app with a limit as an integer (`"daily_loss_limit": 100`) must
   still load: task 2's `integer-limits.json` fixture.
2. `Lots` sums of many 0.01 positions drift (`0.1 + 0.2`); each cap compare keeps its own
   tolerance through `Lots::exceeds` (`1e-9` per order and batch, `1e-6` total). Task 3 adds a test
   at each cap with a sum of 0.01s that lands exactly on it.
3. A `NaN` limit is still sanitized to its default (`positive_finite`), now through the typed
   field. Task 3 keeps `check_order_allowed`'s NaN test.
4. The probe's relative `#[path]`s break if a file moves: task 4's scanner fails if either is missing.
5. `hidden-shot.ps1` times out (exit 124): task 6 reports FAIL for that shot, not a hang.

## How it is built

Mulla's decision (2026-12-10): Eurielle builds every task in this checkout, and a fresh reviewer
reads each task's change, from its start commit to its last, before the next task begins.
