# Off-screen demo screenshots

**What it is:** running Aurum to look at the UI with no live MetaTrader 5 and nothing on screen.

**What Mulla decided (2026-12-09):**
- Never run the app against a live MetaTrader 5 while building: every run uses `--demo`, a
  generated, deterministic sample with no bridge and no engine threads.
- Nothing may flash on the screen in use. Off-screen windows were still distracting, so every
  screenshot run goes through `tools/hidden-shot.ps1`, which starts the app on a separate hidden
  Windows desktop. Never launch `Aurum.exe` directly.
- A mistyped flag must never start the live app: unknown or malformed flags exit with code 2.

**How it works:** `--dump-frame <file.ppm>` writes the 12th frame and exits; the window opens at
(-20000, -20000) and keeps its eframe state in `%TEMP%/aurum-screenshot-state.ron`. Other flags:
`--demo-state normal|cooldown|locked`, `--demo-open <popover>|desk|ticket`, `--tab <tab>`,
`--tf <timeframe>`, `--demo-chart key=value,...`, `--demo-window WxH`. Any `--demo-*` flag
implies `--demo`.

**What to expect:** `powershell -NoProfile -ExecutionPolicy Bypass -File tools/hidden-shot.ps1
target/release/Aurum.exe --demo --tab trade --dump-frame shot.ppm` returns the app's exit code,
or 124 after its timeout.

**Guarded by:** `unknown_or_malformed_flags_are_refused`,
`demo_flags_parse_and_any_demo_flag_means_demo` (main.rs),
`demo_engine_refuses_every_action_and_never_reaches_the_bridge` (demo.rs).
