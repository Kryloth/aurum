# Order ticket and steppers

**What it is:** the ticket that sends new orders, with its lot and dollar steppers and its
two-step send button.

**What Mulla decided:**
- Lot steppers move in the broker's volume step, never whole lots: +1 is +0.01 lots and +5 is
  +0.05 lots on this broker, clamped to the minimum volume and the Iron Guard's per-order cap.
- Target and stop steppers move in whole dollars, at least $1.
- Sending is two-step: the first click arms the button for 3 s (`CONFIRM_WINDOW_S`); a second
  click sends only if it comes 0.4-3 s later (`DOUBLE_CLICK_GUARD_S`), so a double-click cannot.
- The preview on the chart uses the same lots the order would send (`CockpitState::order_lots`,
  the one half-up snap), so preview and order agree.
- In demo mode every engine action is refused and never reaches the bridge.

**How it works:** `src/ui/widgets.rs` (`stepper`, `two_step_click`, `two_step_button`),
`src/ui/cockpit.rs` (ticket state), `src/order_math.rs` (where a dollar amount puts a level).
The Iron Guard checks every order in the engine before MetaTrader 5 is touched.

**What to expect:** the full ticket is rebuilt in Phase 6; these rules carry over.

**Guarded by:** `lots_step_in_broker_volume_steps_never_whole_lots`,
`stepper_buttons_change_the_value`, `two_step_needs_a_second_click_inside_the_window`
(ui/widgets.rs), `the_preview_uses_the_lots_the_order_would_send` (ui/shell.rs),
`demo_engine_refuses_every_action_and_never_reaches_the_bridge` (demo.rs).
