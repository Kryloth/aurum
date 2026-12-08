# Aurum — Native Gold (`XAUUSD`) Trading Desk & Iron Guard

**Aurum** is a 100% pure-Rust, GPU-accelerated native Windows desktop trading application built from first principles for Gold (`XAUUSD`) scalping on MetaTrader 5. Zero browser tabs, zero Electron/WebView, zero visible terminal windows — just a single standalone `Aurum.exe`.

## Why Aurum Exists

1. **Zero-Setup Single `.exe` Distribution & Clean Exit:**
   - Send `Aurum.exe` to any Windows PC with MetaTrader 5 installed — on first launch it automatically sets up its private `MetaTrader5` bridge runtime (using system Python or downloading official portable Python 3.12 if Python isn't installed), discovers broker-branded MT5 folders via `origin.txt`, compiles & registers `AurumTickPush.ex5` + `AurumCalendar.ex5`, and auto-detects the broker's Gold symbol (`XAUUSD`, `XAUUSDm`, `XAUUSD247`, `GOLD`, etc.).
   - Compiled as a native Windows GUI binary (`windows_subsystem = "windows"`). Closing Aurum automatically terminates its hidden MT5 bridge process via a Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`).
2. **Iron Guard Discipline Engine (Persisted & Frozen Per Day in SQLite):**
   - **No Mid-Session Loosening:** At the start of each trading day, your active Iron Guard limits (`daily_loss_limit`, `peak_giveback_limit`, `peak_lock_arm_at`, `daily_profit_ceiling`, lot caps, `allow_override`) are frozen into SQLite (`discipline_days.effective_rules_json`). Any changes saved during the session are queued and only take effect on the **next trading day**.
   - **Daily Profit Target Warning** & **Hard Daily Profit Ceiling Auto-Lock**
   - **Peak Give-Back Lock** — once realized profit crosses the arm threshold, giving back more than your configured buffer from intraday peak automatically locks order entry for the rest of the day
   - **Daily Loss Limit Auto-Lock** & **Post-Loss Cooldown Timer** (blocks revenge flipping)
   - **Defense-in-Depth Security & Lot Caps** (ported from `harden/order-auth` `9cb4668` + `e07a675`):
     - **Per-session 256-bit OS CSPRNG token** (`AURUM_SESSION_TOKEN`) required on all mutating bridge RPCs (`place_orders`, `modify_sltp`, `close_trades`) via constant-time `hmac.compare_digest`
     - **Hard per-order & per-batch lot caps** (defaults `2.0` / `5.0` lots; zero/negative/`NaN` always fall back to safe defaults) checked **before and after** broker-step half-up rounding in both Rust and `mt5_bridge.py`
     - **Hardened TCP tick push listener (`127.0.0.1:47331`)**: 64 KB line buffer ceiling, 10s first-line / 300s idle timeouts reset **only** by valid accepted tick lines (bare newlines/junk cannot hold the socket), max 4 concurrent clients
   - **3-Minute Scalp Hold Alarm** — native Windows audio chime when a losing scalp crosses the hold-time warning threshold
   - **"Done For Today"** — locks trading for the day, optionally closes MetaTrader 5, and exits cleanly
3. **Decision-First Market Intelligence:**
   - **60fps GPU Candlestick Chart** with pan/zoom, live tick bar updates, **EMA 20/50** (solid), **15m EMA 20/50 overlay** (dashed on 1m/5m), **Intraday Session VWAP**, **Yesterday/Today H/L levels**, **Asia/London/Overlap/NY session shading**, **on-chart news markers**, **open-position Entry/TP/SL + Combined Breakeven lines**, and **armed order TP/SL preview lines**
   - **Setup Radar** — multi-timeframe trend matrix (`1m / 5m / 15m / 1h / 4h`), RSI(14), ATR stretch, WIB session quality badge, equity-scaled safe lot suggestion, and live setup verdict (`A+ Buy Dip`, `A+ Sell Bounce`, `Extended — Don't Chase`, `Chop`, `Danger Session`)
   - **Fast Scalper Execution** — 1-click **Move SL → Breakeven**, 1-click **+SL Emergency Stop** on unprotected positions, 400ms anti-double-click guard on Close / Batch Close, half-up `Decimal` lot snapping, and automatic 1× requote retry on open & close
   - **History & Leak Scorecard** — breaks down P&L by hold time (`0–10s`, `11s–3m`, `3m+`) and **With vs Counter 15m Trend**
   - **News & Empirical Swing Outlooks** — MT5 economic calendar with forecast-only historical reactions, RSS gold headlines (word-boundary sentiment scoring), FXSSI retail positioning, and 1h/4h/12h empirical swing ranges
   - **Built-in MCP Server (`Aurum.exe --mcp`)** — query Setup Radar, Iron Guard status, upcoming news, and swing outlooks from AI coding/chat clients over stdio JSON-RPC

## Keyboard Shortcuts

- `1` – `7`: Switch timeframe (`1m`, `5m`, `15m`, `30m`, `1h`, `4h`, `1D`)
- `R` or double-click chart: Reset chart zoom & snap to live
- `Esc`: Disarm order ticket and re-lock quick-close controls

## Data & Config Locations

- Config: `%LOCALAPPDATA%\Aurum\config.json`
- SQLite DB: `%LOCALAPPDATA%\Aurum\aurum.db`
- MT5 Services (auto-installed into MT5 data folder): `AurumTickPush.mq5` (1ms tick push on `127.0.0.1:47331`) & `AurumCalendar.mq5` (`aurum_calendar.json`)

## Building From Source

```powershell
cargo test
cargo build --release
```

The standalone executable is written to `target\release\Aurum.exe`.
