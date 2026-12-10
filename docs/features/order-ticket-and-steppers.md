# Order ticket and steppers

**What it is:** the ticket that sends new orders, and the stepper and two-step widgets built for it.

**Today (Phases 1-4):** the ticket starts LOCKED; its ARMED/LOCKED switch must be clicked before any
field or the send button works, and sending is then one click. Lots, target and stop are text
fields with quick buttons. The lots are snapped half-up to the broker's volume step by
`CockpitState::order_lots`, the one snap the chart's preview uses too, so preview and order agree.
Closing positions is two-step: the first click arms the button for 3 s (`CONFIRM_WINDOW_S`), and a
second click closes only 0.4-3 s later (`DOUBLE_CLICK_GUARD_S`), so a double-click cannot.
In demo mode every engine action is refused and never reaches the bridge.

**Decided for Phase 6 (plan.md, stepper contract):** the `stepper` widget exists and is tested but
is not yet wired into the ticket. Lot steppers move in broker volume steps, never whole lots: +1 is
+0.01 lots and +5 is +0.05 lots on this broker, clamped to the minimum volume and the Iron Guard's
per-order cap. Target and stop steppers move in whole dollars, at least $1.

**How it works:** `src/ui/cockpit.rs` (ticket and close buttons), `src/ui/widgets.rs` (`stepper`,
`two_step_click`, `two_step_button`), `src/order_math.rs` (where a dollar amount puts a level). The
Iron Guard checks every order in the engine before MetaTrader 5 is touched.

**Guarded by:** `lots_step_in_broker_volume_steps_never_whole_lots`,
`dollars_step_by_one_with_a_one_dollar_floor`, `two_step_needs_a_second_click_inside_the_window`
(ui/widgets.rs), `the_preview_uses_the_lots_the_order_would_send` (ui/shell.rs),
`demo_engine_refuses_every_action_and_never_reaches_the_bridge` (demo.rs).
