<p align="center">
  <img src="icons/128x128.png" width="96" alt="Aurum">
</p>

<h1 align="center">Aurum</h1>

<p align="center">
  A native Windows trading desk for gold (XAUUSD) on MetaTrader 5, with a discipline lock that stops you before your worst day does.
</p>

<p align="center">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2021-b7410e?logo=rust&logoColor=white">
  <img alt="egui" src="https://img.shields.io/badge/UI-egui%200.31-4a5568">
  <img alt="Platform" src="https://img.shields.io/badge/platform-Windows-0078d6?logo=windows&logoColor=white">
  <img alt="MetaTrader 5" src="https://img.shields.io/badge/broker-MetaTrader%205-2c6fb7">
  <a href="LICENSE"><img alt="License: MITNC-1.0" src="https://img.shields.io/badge/License-MITNC--1.0-red.svg"></a>
</p>

![Aurum: chart, order ticket, account and open orders](docs/screenshots/hero.png)

Aurum is one standalone `Aurum.exe`, written in Rust: no browser, no Electron, no console
window. It draws a TradingView-style chart, places and manages orders through your MetaTrader 5
terminal, and puts an **Iron Guard** between you and the order button. The guard holds daily
loss and profit limits, a peak give-back lock and a cooldown after a loss, and they freeze for
the day, so you cannot loosen them in the heat of the moment.

## Contents

- [Features](#features)
- [Screenshots](#screenshots)
- [Getting started](#getting-started)
- [The Iron Guard](#the-iron-guard)
- [MCP server for AI clients](#mcp-server-for-ai-clients)
- [Keyboard and mouse](#keyboard-and-mouse)
- [Building and testing](#building-and-testing)
- [Project layout](#project-layout)
- [Safety](#safety)
- [License](#license)

## Features

**Chart**
- Candles from 1 minute to 1 day, live from every tick, with pan, zoom and a price scale you can
  drag, like TradingView's.
- EMA 20 and 50 with the 15-minute trend overlaid on short timeframes, session VWAP, yesterday's
  and today's highs and lows, and the Sydney, Tokyo, London and New York sessions.
- Economic releases on the chart. Click a marked candle to open them in the Release desk: what
  came out against the forecast on a small gauge, what that has usually meant for gold, and how
  gold moved this time.
- Your positions and pending orders as lines. Drag a target or stop line to move it on the
  broker.

**Trading**
- A compact order ticket: buy or sell, lots, take profit and stop loss in dollars, with each
  level's price and what it makes if hit, worked out from your broker's own contract values.
- Batches of 1 to 20 orders, a safe lot size from your equity, and a switch that keeps the ticket
  locked until you arm it.
- An Orders dock with every position and pending order as a card: live P/L, a track from stop to
  target with the entry and the current price on it, **Breakeven** (stop to entry), **Add Stop**
  for a position without one, and two-click closing behind its own lock.

**Market**
- A setup radar that reads the trend on five timeframes, RSI, ATR and the session, and spells
  out the conditions and cautions (news just out, a stretched move, a squeeze) in plain words. It
  does not pick a side for you.
- An Outlook for the next hour, 4 hours or 12 hours: the range gold most likely stays in, drawn
  as a ladder, how far it swings, and a dial for which way it leans, from 60 days of its own
  history, widened for scheduled news.
- Buying and selling pressure and the crowd's positioning as split bars, and a daily summary of
  the last seven days that folds by day.
- News on a timeline by day: what is coming up, led by a countdown to the next big release, and
  everything already out, with gold headlines from RSS.

**Account and history**
- Balance, equity, free margin, today's P/L and open P/L, live from your terminal.
- Closed trades grouped by day, each day folding open or shut, with a P/L curve, win rate,
  profit factor and a "leak" scorecard by hold time and by trading with or against the
  15-minute trend.

## Screenshots

| Orders dock | Iron Guard lock |
| :-: | :-: |
| ![Orders dock with positions and pending orders](docs/screenshots/dock.png) | ![The order ticket under the Iron Guard's lock](docs/screenshots/locked.png) |

The Release desk, with three reports that came out together:

![Release desk with three reports and the first one open](docs/screenshots/desk.png)

The History, Market, News and Guard tabs:

![History, Market, News and Guard tabs](docs/screenshots/panels.png)

All screenshots come from Aurum's built-in demo (`Aurum.exe --demo`), so every figure in them is
sample data.

## Getting started

You need Windows 10 or 11 and a MetaTrader 5 terminal logged in to your broker.

1. Build `Aurum.exe` (see [Building and testing](#building-and-testing)) and run it.
2. On first launch Aurum sets itself up: it prepares a private Python runtime for its
   MetaTrader 5 bridge (it uses your Python, or fetches the official portable Python 3.12), finds
   your terminal's data folder, installs two small MetaTrader 5 services (`AurumTickPush` for live
   ticks and `AurumCalendar` for the economic calendar) and detects your broker's gold symbol
   (`XAUUSD`, `XAUUSDm`, `XAUUSD247`, `GOLD` and the like).
3. If MetaTrader 5 was open during setup, close it once and press **Install or verify the MT5
   services** in Settings.

Settings, rules and history are kept in `%LOCALAPPDATA%\Aurum` (`config.json`, `aurum.db`).
Closing Aurum also ends its hidden bridge process.

To look around without a broker, start it in demo mode. Nothing is sent anywhere, and every
order action is refused.

```powershell
.\Aurum.exe --demo
.\Aurum.exe --demo --demo-state locked --tab guard
```

## The Iron Guard

The guard is a soft daily check that reads your closed trades only. It adds up today's closed
deals exactly as MetaTrader 5 reports them, and never looks at floating P/L.

- **Daily loss limit:** trading locks for the day once today's closed result reaches it.
- **Daily target and hard ceiling:** a warning at the target, a lock at the ceiling.
- **Peak give-back lock:** once today's profit passes an arming level, giving back more than
  your buffer from the day's peak locks trading.
- **Cooldown:** a pause after a losing trade, against revenge trading.
- **Lot caps:** per order, per batch and in total, checked before anything reaches the broker.
- **Optional news block:** no new orders around big US releases.
- **Lock trading for today:** one button that locks the rest of the day by hand.

The Guard tab shows today's result against these limits as a curve with gauges, the cooldown's
time left, and every rule in force today as a tile.

The day's limits are frozen when the day starts. Changes you save apply from the next trading
day, so a limit cannot be loosened mid-session. A lock never hides closing positions or moving
stops.

## MCP server for AI clients

`Aurum.exe --mcp` runs a Model Context Protocol server over stdio that reads Aurum's own
database. Settings has a button that copies the client configuration. Its tools:

| Tool | Returns |
| --- | --- |
| `get_setup_radar` | The setup radar's verdict and its readings |
| `get_iron_guard_status` | Today's rules and where the guard stands |
| `get_upcoming_news` | Scheduled releases with gold's typical reaction to each |
| `get_swing_outlook` | The Outlook for a horizon: range, swing, lean and the releases to watch |

## Keyboard and mouse

| Key or click | Does |
| --- | --- |
| `1` to `7` | Candle size: 1m, 5m, 15m, 30m, 1h, 4h, 1D |
| `R` | Reset the chart view |
| `A` | Price scale back to auto |
| Double-click the chart | Go to the latest bar, keeping the zoom |
| Double-click the price axis | Price scale back to auto |
| `Esc` | Close a pop-over or menu; otherwise lock the ticket and closing |

## Building and testing

You need the stable Rust toolchain for Windows (MSVC).

```powershell
cargo build --release
cargo test
```

The executable is written to `target\release\Aurum.exe`.

`tools\verify-aurum.ps1` is the full check. It builds, runs the Rust and bridge tests, proves at
compile time that prices, dollars and lots cannot be mixed up, and takes demo screenshots on a
hidden desktop. It prints PASS or FAIL.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools\verify-aurum.ps1
```

The Outlook, the daily summary and the news explanations are checked against fixtures made from
the original Python code (`tests/fixtures`; each generator says what it runs as it was).

## Project layout

| Path | What is there |
| --- | --- |
| `src/ui/` | The window: chart, order ticket, Orders dock, Release desk and every tab |
| `src/engine.rs` | Background work: market data, orders, history, news |
| `src/discipline.rs` | The Iron Guard |
| `src/mt5.rs`, `assets/mt5_bridge.py` | The MetaTrader 5 bridge |
| `src/outlook.rs`, `src/digest.rs` | The Outlook and the daily summary |
| `src/mcp.rs` | The MCP server |
| `assets/*.mq5` | The two MetaTrader 5 services |
| `docs/` | Design notes and feature notes |

## Safety

Aurum places, changes and closes **real orders with real money** through your MetaTrader 5
terminal. Try it on a demo account first.

- Orders go out only from an armed ticket, and closing sits behind its own lock and a
  two-click confirm.
- An order the broker refuses is never resent automatically.
- The bridge only takes order commands that carry a secret token created for each session.

The software is provided as is, with no warranty (see the license).

## License

[MIT + NO CLAUDE License (MITNC-1.0)](LICENSE)
