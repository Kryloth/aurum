# Chart sessions and overlays

**What it is:** the trading sessions, news markers and labels drawn over the chart.

**What Mulla decided (Phases 3-4):**
- Sessions show on every timeframe, 4h and 1D included, with their real city hours (DST aware),
  a 12% fill, two-colour stripes where sessions overlap, caption rows, and a "Now" chip; they run
  on into the future slots.
- News: dots per release column, names, dotted stems (2 px dots, 2 px apart), a one-hour arrow
  that agrees with the release desk's "Gold +$x", and a 15-minute big-news banner. The banner and
  the spike note stay visible with News off; the toggle hides dots, names and stems only.
- Fixed layout: nothing on the chart moves or resizes when the data changes.

**How it works:** `src/sessions.rs` gives bands and overlap segments; `src/ui/chart/overlays/`
draws them. Every label takes its place from one label board (`src/ui/chart/labels.rs`): a label
with no free place is left out rather than drawn on top of another. Every dashed line goes
through `overlays::draw::dashes`, which never draws a dash shorter than 2 px.

**What to expect:** no label overlaps another; a crowded view may leave a news name out.

**Guarded by:** `a_day_splits_into_single_and_overlap_segments` (sessions.rs),
`no_session_caption_rule_runs_through_a_dot` (overlays/news.rs),
`the_banner_never_covers_an_order_tag` and `hiding_news_keeps_the_banner_and_the_spike_note`
(chart/mod.rs), `every_dash_reaches_the_screen_wherever_it_starts` (overlays/draw.rs),
`no_slot_moves_or_resizes_when_the_data_changes` (ui/shell.rs).
