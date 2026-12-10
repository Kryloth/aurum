# Draggable order lines

**What it is:** the take-profit and stop-loss lines of open positions on the chart, which can be
dragged to move the real order's TP or SL.

**What Mulla decided (Phase 3 and its review):**
- A plain click on a tag sends nothing to the broker. A drag starts only after the pointer moves
  4 px (`DRAG_START_PX`); a drop asks only for positions whose level actually changes.
- Lines at the same level merge ("TP ×2 +$46.00"); dragging a merged line moves every position on
  it. A selected order leaves the merge and gets its own lines, which move only it.
- The ticket's preview lines sit exactly where the order's target and stop will be, and dragging
  a preview line sets the ticket amount in whole dollars.
- Esc cancels a drag and nothing moves. Moving stops is allowed while the guard is locked.

**How it works:** `src/ui/chart/overlays/order_lines.rs` decides the lines (pure functions);
`orders.rs` paints them and their grips. A drop is checked with `order_math::check_stop_distance`
against the live bid and ask; a refusal snaps back with a notice. The shell then calls
`engine.set_positions_sltp`, one request per position, one notice for all.

**What to expect:** a dragged tag reads "TP 3,778.000 · if hit +$74.00"; pending-only lines have no grip.

**Guarded by:** `a_click_on_a_target_tag_asks_the_broker_for_nothing`,
`dragging_a_target_tag_moves_every_position_on_the_line`, `esc_cancels_a_drag_and_nothing_moves`
(chart/mod.rs), `entries_targets_and_stops_merge_by_level_with_counts_and_sums`
(overlays/order_lines.rs), `the_preview_sits_where_the_order_target_will_be` (order_math.rs).
