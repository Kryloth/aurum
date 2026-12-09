# Build notes

Interfaces, names and deviations each phase leaves for the next.

## Phase 1

### Screenshots (every phase)

- `--dump-frame` opens its window at (-20000, -20000), out of the taskbar and without focus, and
  does not read or write the saved window position, so a screenshot run never flashes a window at
  whoever is using the PC (Mulla, 2026-12-09). Keep it that way; do not add visible test windows.
- Batch screenshots into one script run rather than many separate launches. Always pass
  `--demo` (any `--demo-*` flag implies it).
