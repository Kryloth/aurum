"""Aurum hidden MT5 JSON-RPC bridge. Speaks NDJSON over stdin/stdout with the Rust host."""
import hmac
import json
import math
import os
import sys
import time
from datetime import datetime, timezone
from decimal import Decimal, ROUND_HALF_UP

import MetaTrader5 as mt5

APP_MAGIC = 261208
DEVIATION_USD = 0.25
DEFAULT_MAX_ORDER_LOTS = 2.0
DEFAULT_MAX_BATCH_LOTS = 5.0


def positive_lots(raw, default: float) -> float:
    """A lot cap from env/config: a positive finite number, else the default (never 'no cap')."""
    try:
        value = float(raw) if raw not in (None, "") else default
    except (TypeError, ValueError):
        return default
    return value if math.isfinite(value) and value > 0 else default


MAX_ORDER_LOTS = positive_lots(os.environ.get("AURUM_MAX_ORDER_LOTS"), DEFAULT_MAX_ORDER_LOTS)
MAX_BATCH_LOTS = positive_lots(os.environ.get("AURUM_MAX_BATCH_LOTS"), DEFAULT_MAX_BATCH_LOTS)
SESSION_TOKEN = os.environ.get("AURUM_SESSION_TOKEN", "")
_AUTH_CMDS = {"place_orders", "modify_sltp", "close_trades"}


def over_cap(
    snapped: float,
    count: int,
    max_order: float = MAX_ORDER_LOTS,
    max_batch: float = MAX_BATCH_LOTS,
) -> bool:
    """True when count x snapped lots (after broker-step rounding) exceeds caps or is NaN/<=0."""
    if not (isinstance(snapped, (int, float)) and math.isfinite(snapped)):
        return True
    if not (0 < snapped <= max_order + 1e-9):
        return True
    return snapped * count > max_batch + 1e-9


def check_auth(cmd: str, token: str | None, expected: str = SESSION_TOKEN) -> None:
    if cmd not in _AUTH_CMDS:
        return
    if not expected:
        return
    if not isinstance(token, str) or not hmac.compare_digest(token, expected):
        raise RuntimeError("Unauthorized: missing or invalid session token.")

MT5_TF = {
    "M1": mt5.TIMEFRAME_M1,
    "M5": mt5.TIMEFRAME_M5,
    "M15": mt5.TIMEFRAME_M15,
    "M30": mt5.TIMEFRAME_M30,
    "H1": mt5.TIMEFRAME_H1,
    "H4": mt5.TIMEFRAME_H4,
    "D1": mt5.TIMEFRAME_D1,
}

TF_SECS = {"M1": 60, "M5": 300, "M15": 900, "M30": 1800, "H1": 3600, "H4": 14400, "D1": 86400}
# Most bars one `rates` call may span. Aurum asks for 2,000 at a time (`CHUNK_BARS` in
# src/candles.rs); this is the bridge's own ceiling, not a target.
MAX_RATES_BARS = 5000

_FILLED = {mt5.TRADE_RETCODE_DONE, mt5.TRADE_RETCODE_PLACED}
_PARTIAL = getattr(mt5, "TRADE_RETCODE_DONE_PARTIAL", None)
if _PARTIAL is not None:
    _FILLED.add(_PARTIAL)

_REQUOTE = {
    code for name in ("TRADE_RETCODE_REQUOTE", "TRADE_RETCODE_PRICE_CHANGED", "TRADE_RETCODE_PRICE_OFF")
    if (code := getattr(mt5, name, None)) is not None
}
_INVALID_STOPS = getattr(mt5, "TRADE_RETCODE_INVALID_STOPS", 10016)
# A stop/target request for levels the position already has: nothing to do, so not a failure.
_NO_CHANGES = getattr(mt5, "TRADE_RETCODE_NO_CHANGES", 10025)
_TIMEOUT_CODES = {
    code for name in ("TRADE_RETCODE_TIMEOUT", "TRADE_RETCODE_CONNECTION")
    if (code := getattr(mt5, name, None)) is not None
}


def snap_volume(volume: float, step: float) -> float:
    if step <= 0:
        return round(float(volume), 8)
    d_vol = Decimal(str(volume))
    d_step = Decimal(str(step))
    snapped = (d_vol / d_step).quantize(Decimal("1"), rounding=ROUND_HALF_UP) * d_step
    return float(round(snapped, 8))


def srv_dt(srv_ts: int) -> datetime:
    return datetime.fromtimestamp(srv_ts, tz=timezone.utc)


def deviation_points(info) -> int:
    point = float(getattr(info, "point", 0) or 0.001)
    return max(1, round(DEVIATION_USD / point))


def placed_by(reason, magic, comment) -> tuple[str, str]:
    magic_n = int(magic or 0)
    text = (comment or "").strip()
    low = text.lower()
    if magic_n == APP_MAGIC or low in {"aurum", "aurum close"}:
        return "aurum", "Aurum"
    if magic_n == 251016 or low in {"gold app", "gold app close"}:
        return "app", "Gold app"
    kind = int(reason) if reason is not None else -1
    if kind == 1:
        return "phone", "Phone"
    if kind == 2:
        return "web", "Web"
    if kind == 3 or magic_n != 0:
        if not text or low in {"sl", "tp", "so"} or text.startswith("["):
            return "ea", f"EA {magic_n}" if magic_n else "EA"
        return "ea", text
    return "manual", "Manual"


def _mt5_terminal_running() -> bool:
    """Fast 0.01ms Win32 check so mt5.initialize() never silently spawns a hidden terminal64.exe."""
    if sys.platform != "win32":
        return True
    try:
        import ctypes
        # MetaTrader 5 main window class is "MetaQuotes::MetaTrader::5.00"
        hwnd = ctypes.windll.user32.FindWindowW("MetaQuotes::MetaTrader::5.00", None)
        return bool(hwnd)
    except Exception:
        return True


_GOLD_PREFERRED = (
    "XAUUSD",
    "XAUUSDm",
    "XAUUSD247",
    "XAUUSDc",
    "XAUUSD.raw",
    "XAUUSD.pro",
    "XAUUSD.a",
    "XAUUSD+",
    "GOLD",
    "GOLDm",
)


def pick_gold_symbol(symbols, preferred: str = "") -> str | None:
    """Pick the best tradeable Gold symbol from an MT5 symbols list for any broker."""
    if not symbols:
        return None
    tradeable = []
    for s in symbols:
        name = getattr(s, "name", None) if not isinstance(s, str) else s
        if not name:
            continue
        mode = getattr(s, "trade_mode", 4) if not isinstance(s, str) else 4
        if mode == 0:  # SYMBOL_TRADE_MODE_DISABLED
            continue
        tradeable.append(str(name))
    if not tradeable:
        return None
    by_lower = {n.lower(): n for n in tradeable}
    if preferred and preferred.lower() in by_lower:
        return by_lower[preferred.lower()]
    for cand in _GOLD_PREFERRED:
        if cand.lower() in by_lower:
            return by_lower[cand.lower()]
    # Any symbol starting with XAUUSD (prefer shortest, e.g. XAUUSD_i over XAUUSD_micro_test)
    starts_xauusd = sorted((n for n in tradeable if n.upper().startswith("XAUUSD")), key=len)
    if starts_xauusd:
        return starts_xauusd[0]
    has_xau_usd = sorted((n for n in tradeable if "XAU" in n.upper() and "USD" in n.upper()), key=len)
    if has_xau_usd:
        return has_xau_usd[0]
    starts_gold = sorted((n for n in tradeable if n.upper().startswith("GOLD")), key=len)
    if starts_gold:
        return starts_gold[0]
    return None


class Bridge:
    def __init__(self, symbol: str):
        self.symbol = symbol
        self.connected = False
        self.server_offset = 0
        self._offset_at = 0.0
        self._offset_tick_time = 0
        self._profit_cache: dict[tuple, float] = {}
        self._values: dict[str, tuple[float, float]] = {}
        self._midnight: dict[tuple[str, int], float] = {}

    def ensure_connected(self, symbol: str | None = None) -> bool:
        symbol_changed = bool(symbol and symbol != self.symbol)
        if symbol_changed:
            self.symbol = symbol
            self._values.clear()
        if not _mt5_terminal_running():
            if self.connected:
                try:
                    mt5.shutdown()
                except Exception:
                    pass
            self.connected = False
            return False
        if self.connected and mt5.terminal_info() is not None:
            if symbol_changed and not mt5.symbol_select(self.symbol, True):
                detected = pick_gold_symbol(mt5.symbols_get() or (), self.symbol)
                if not detected or not mt5.symbol_select(detected, True):
                    return False
                self.symbol = detected
                self._values.clear()
            if time.time() - self._offset_at > 3600:
                self._detect_offset()
            return True
        if not mt5.initialize():
            self.connected = False
            return False
        if not mt5.symbol_select(self.symbol, True):
            # Auto-detect broker's Gold symbol (XAUUSD, XAUUSDm, GOLD, etc.) for zero-config setup
            detected = pick_gold_symbol(mt5.symbols_get() or (), self.symbol)
            if not detected or not mt5.symbol_select(detected, True):
                self.connected = False
                return False
            self.symbol = detected
            self._values.clear()
        self.connected = True
        self._detect_offset()
        return True

    def _detect_offset(self) -> None:
        tick = mt5.symbol_info_tick(self.symbol)
        if tick is None:
            return
        now = time.time()
        # Only recompute offset when a fresh tick arrives (advancing tick.time) so a frozen
        # market during daily rollover or weekend never corrupts a verified server_offset.
        if self._offset_at > 0 and tick.time == self._offset_tick_time:
            self._offset_at = now
            return
        if abs(tick.time - now) < 15 * 3600:
            raw = tick.time - now
            snapped = int(round(raw / 900.0) * 900)
            if self._offset_at == 0 or abs(raw - snapped) < 120:
                self.server_offset = snapped
                self._offset_tick_time = tick.time
                self._offset_at = now

    def _value_per_lot(self, symbol: str) -> float | None:
        now = time.time()
        hit = self._values.get(symbol)
        if hit and now - hit[1] < 30 and hit[0] > 0:
            return hit[0]
        tick = mt5.symbol_info_tick(symbol)
        entry = float(tick.bid) if tick is not None and tick.bid else 0.0
        if entry <= 0:
            return hit[0] if hit else None
        per = mt5.order_calc_profit(mt5.ORDER_TYPE_BUY, symbol, 1.0, entry, entry + 1.0)
        if per is None or per <= 0:
            return hit[0] if hit else None
        val = float(per)
        self._values[symbol] = (val, now)
        return val

    def _cached_profit(self, action: int, symbol: str, volume: float, entry: float, level: float) -> float | None:
        if level <= 0 or volume <= 0:
            return None
        key = (int(action), symbol, round(volume, 4), round(entry, 5), round(level, 5))
        hit = self._profit_cache.get(key)
        if hit is not None:
            return hit
        val = mt5.order_calc_profit(action, symbol, volume, entry, level)
        if val is None:
            return None
        got = round(float(val), 2)
        if len(self._profit_cache) > 2000:
            self._profit_cache.clear()
        self._profit_cache[key] = got
        return got

    def _price_at_midnight(self, symbol: str, day_start_utc: int) -> float | None:
        """`symbol`'s last M1 close before `day_start_utc` (cached per symbol and day): what carried
        positions are marked to for the account's value at midnight. A read, never an order."""
        key = (symbol, day_start_utc)
        if key in self._midnight:
            return self._midnight[key]
        bars = mt5.copy_rates_from(symbol, mt5.TIMEFRAME_M1, srv_dt(day_start_utc + self.server_offset - 1), 1)
        if bars is None or not len(bars):
            return None
        price = float(bars[-1]["close"])
        if len(self._midnight) > 30:
            self._midnight.clear()
        self._midnight[key] = price
        return price

    def _floating_at_start(self, day_start: int, off: int, carried: list, carried_known: bool, positions_raw) -> float | None:
        """What the positions held at midnight were worth then: `carried` (closed today) plus the
        open positions opened before midnight, each marked to its own symbol's close before
        midnight. `None` when one cannot be read or priced. Reads only."""
        if day_start <= 0 or not carried_known:
            return None
        held = carried + [(str(p.symbol), int(p.type), float(p.volume), float(p.price_open)) for p in positions_raw
                          if int(p.time) - off < day_start]
        total = 0.0
        for symbol, kind, volume, opened_at in held:
            action = mt5.ORDER_TYPE_SELL if kind == 1 else mt5.ORDER_TYPE_BUY
            mark = self._price_at_midnight(symbol, day_start)
            value = mt5.order_calc_profit(action, symbol, volume, opened_at, mark) if mark is not None else None
            if value is None:
                return None
            total += float(value)
        return total

    def _filling_mode(self, info) -> int:
        filling = int(info.filling_mode or 0)
        if filling & 1:
            return mt5.ORDER_FILLING_FOK
        if filling & 2:
            return mt5.ORDER_FILLING_IOC
        return mt5.ORDER_FILLING_RETURN

    def _spec(self) -> dict:
        info = mt5.symbol_info(self.symbol)
        if info is None:
            return {}
        point = float(info.point or 0.001)
        return {
            "contract": float(info.trade_contract_size or 100.0),
            "digits": int(info.digits or 2),
            "point": point,
            "tick_size": float(info.trade_tick_size or point or 0.01),
            "volume_step": float(info.volume_step or 0.01),
            "volume_min": float(info.volume_min or 0.01),
            "volume_max": float(info.volume_max or 100.0),
            "stops_level_usd": round(float(info.trade_stops_level or 0) * point, 5),
            "value_per_lot": self._value_per_lot(self.symbol) or float(info.trade_contract_size or 100.0),
        }

    def cmd_tick(self, args: dict) -> dict:
        if not self.ensure_connected(args.get("symbol")):
            return {"connected": False}
        t = mt5.symbol_info_tick(self.symbol)
        if t is None or t.bid <= 0 or t.ask <= 0:
            return {"connected": True, "tick": None}
        return {
            "connected": True,
            "server_offset": self.server_offset,
            "tick": {
                "symbol": self.symbol,
                "time_utc": int(t.time) - self.server_offset,
                "time_msc_utc": int(t.time_msc) - self.server_offset * 1000,
                "bid": float(t.bid),
                "ask": float(t.ask),
            },
        }

    def cmd_desk(self, args: dict) -> dict:
        day_start = int(args.get("day_start_utc") or 0)
        if not self.ensure_connected(args.get("symbol")):
            return {"connected": False, "symbol": self.symbol, "positions": [], "orders": [], "account": None, "spec": None}
        term = mt5.terminal_info()
        acct = mt5.account_info()
        if term is None or acct is None:
            self.connected = False
            return {"connected": False, "symbol": self.symbol, "positions": [], "orders": [], "account": None, "spec": None}

        positions_raw = mt5.positions_get()
        orders_raw = mt5.orders_get()
        if positions_raw is None or orders_raw is None:
            err = mt5.last_error()
            if not err or err[0] != 1:
                self.connected = False
                return {"connected": False, "symbol": self.symbol, "positions": [], "orders": [], "account": None, "spec": None}
            positions_raw = positions_raw or ()
            orders_raw = orders_raw or ()

        off = self.server_offset

        def side_name(code: int) -> str:
            return {
                mt5.ORDER_TYPE_BUY: "buy",
                mt5.ORDER_TYPE_SELL: "sell",
                mt5.ORDER_TYPE_BUY_LIMIT: "buy limit",
                mt5.ORDER_TYPE_SELL_LIMIT: "sell limit",
                mt5.ORDER_TYPE_BUY_STOP: "buy stop",
                mt5.ORDER_TYPE_SELL_STOP: "sell stop",
            }.get(int(code), "order")

        def map_row(raw, kind: str) -> dict:
            d = raw._asdict()
            opened = int(d.get("time") or d.get("time_setup") or 0)
            src, src_name = placed_by(d.get("reason"), d.get("magic"), d.get("comment"))
            vol = float(d.get("volume") if kind == "position" else d.get("volume_current") or 0)
            entry = float(d["price_open"])
            sl = float(d["sl"] or 0)
            tp = float(d["tp"] or 0)
            action = mt5.ORDER_TYPE_SELL if int(d["type"]) % 2 else mt5.ORDER_TYPE_BUY
            return {
                "ticket": int(d["ticket"]),
                "symbol": d["symbol"],
                "side": side_name(d["type"]),
                "kind": kind,
                "volume": round(vol, 4),
                "price": entry,
                "sl": sl,
                "tp": tp,
                "profit": round(float(d["profit"]), 2) if kind == "position" else None,
                "potential": self._cached_profit(action, d["symbol"], vol, entry, tp),
                "risk": self._cached_profit(action, d["symbol"], vol, entry, sl),
                "swap": round(float(d.get("swap") or 0), 2),
                "time_utc": opened - off if opened else 0,
                "comment": d.get("comment") or "",
                "magic": int(d.get("magic") or 0),
                "source": src,
                "source_name": src_name,
            }

        realized_today = 0.0
        # False when MT5's history call fails: no day result then, and the Iron Guard must not
        # read the 0.0 above as one (it locked twice on a false $0.00).
        realized_known = True
        moved_cash_today = 0.0
        closed_count_today = 0
        wins_today = 0
        losses_today = 0
        intraday_points = []
        last_loss_utc = 0
        consecutive_losses = 0
        # Positions that were open at midnight, as (symbol, deal or position type, volume, entry
        # price): what the account held then, marked to each symbol's close before midnight below
        # (B1.8d). `carried_known` turns false when a position's entry cannot be read.
        carried = []
        carried_known = True

        if day_start > 0:
            now = int(time.time())
            raw_deals = mt5.history_deals_get(srv_dt(day_start + off - 7 * 86400), srv_dt(now + off + 120))
            realized_known = raw_deals is not None
            deals = raw_deals or ()
            tt = (mt5.DEAL_TYPE_BUY, mt5.DEAL_TYPE_SELL)
            pos_groups: dict[int, list] = {}
            for dl in deals:
                dl_utc = int(dl.time) - off
                if dl.type not in tt:
                    if day_start <= dl_utc <= now + 120:
                        moved_cash_today += float(dl.profit) + float(dl.commission) + float(dl.swap) + float(getattr(dl, "fee", 0.0) or 0.0)
                    continue
                if dl.position_id:
                    pos_groups.setdefault(int(dl.position_id), []).append(dl)

            def cost(d) -> float:
                return float(d.profit) + float(d.commission) + float(d.swap) + float(getattr(d, "fee", 0.0) or 0.0)

            # Today's result, which the Iron Guard reads, is MT5's own: every trade deal made today
            # (opens, closes, close-bys, reversals) summed as MT5 records it, the same total as its
            # History for today and the balance's move (Mulla, 2026-12-10: "pull the history from
            # MT5 ... and just sum it all up"). Nothing is computed or shared out here.
            todays = sorted((d for d in deals if d.type in tt and day_start <= int(d.time) - off <= now + 120),
                            key=lambda d: int(d.time))
            closing = (mt5.DEAL_ENTRY_OUT, mt5.DEAL_ENTRY_OUT_BY, mt5.DEAL_ENTRY_INOUT)
            running = 0.0
            for d in todays:
                value = round(cost(d), 2)
                running = round(running + value, 2)
                at = int(d.time) - off
                # Each closing deal is one result in MT5's History: wins, losses and the streak.
                if int(d.entry) in closing:
                    closed_count_today += 1
                    if value > 0.005:
                        wins_today += 1
                        consecutive_losses = 0
                    elif value < -0.005:
                        losses_today += 1
                        last_loss_utc = at
                        consecutive_losses += 1
                intraday_points.append({"time_utc": at, "cum_pnl": running, "trade_pnl": value})
            realized_today = running

            # Positions held over midnight, for the account's value at midnight (display only).
            for pid, grp in pos_groups.items():
                outs = [d for d in grp if int(d.entry) in (mt5.DEAL_ENTRY_OUT, mt5.DEAL_ENTRY_OUT_BY) and float(d.volume) > 0]
                today_outs = [d for d in outs if day_start <= int(d.time) - off <= now + 120]
                if not today_outs:
                    continue
                ins = [d for d in grp if int(d.entry) == mt5.DEAL_ENTRY_IN]
                if not ins:  # opened before the week the desk reads
                    try:
                        ins = [d for d in (mt5.history_deals_get(position=pid) or ()) if int(d.entry) == mt5.DEAL_ENTRY_IN]
                    except Exception:
                        ins = []
                entry = min(ins, key=lambda d: int(d.time), default=None)
                if entry is None:
                    carried_known = False
                elif int(entry.time) - off < day_start:
                    # Only what was still open at midnight: closes from midnight on.
                    carried.extend((str(entry.symbol), int(entry.type), float(d.volume), float(entry.price)) for d in today_outs)

        start_balance = round(float(acct.balance) - realized_today - moved_cash_today, 2)
        floating_at_start = None
        try:
            floating_at_start = self._floating_at_start(day_start, off, carried, carried_known, positions_raw)
        except Exception:
            # The midnight figure is for display; whatever fails in it leaves it unknown and never
            # the desk call, whose day result the Iron Guard reads.
            floating_at_start = None
        start_equity = None
        if floating_at_start is not None:
            floating_at_start = round(floating_at_start, 2)
            start_equity = round(float(acct.balance) - realized_today - moved_cash_today + floating_at_start, 2)
        # Today against the account's value at midnight; without it, against the balance then.
        base = start_equity if start_equity is not None else start_balance
        today_pct = round(100.0 * realized_today / base, 2) if base > 0 else None

        account = {
            "connected": True,
            "login": int(acct.login),
            "server": str(acct.server),
            "currency": str(acct.currency),
            "trade_allowed": bool(term.trade_allowed and acct.trade_allowed),
            "balance": round(float(acct.balance), 2),
            "equity": round(float(acct.equity), 2),
            "floating": round(float(acct.profit), 2),
            "margin_free": round(float(acct.margin_free), 2),
            "margin_used": round(float(acct.margin), 2),
            "margin_level": round(float(acct.margin_level), 1) if acct.margin_level else None,
            "margin_call": float(acct.margin_so_call),
            # ACCOUNT_STOPOUT_MODE_PERCENT is 0: the call and stop-out levels are percents.
            "stop_mode_pct": (int(acct.margin_so_mode) == 0) if getattr(acct, "margin_so_mode", None) is not None else None,
            "stop_out": float(acct.margin_so_so),
            "realized_today": round(realized_today, 2),
            "realized_known": realized_known,
            "moved_cash_today": round(moved_cash_today, 2),
            "start_balance": start_balance,
            "floating_at_start": floating_at_start,
            "start_equity": start_equity,
            "today_pct": today_pct,
            "closed_count_today": closed_count_today,
            "wins_today": wins_today,
            "losses_today": losses_today,
            "last_loss_utc": last_loss_utc,
            "consecutive_losses": consecutive_losses,
            "intraday_curve": intraday_points,
        }
        return {
            "connected": True,
            "symbol": self.symbol,
            "server_offset": self.server_offset,
            "positions": [map_row(p, "position") for p in positions_raw],
            "orders": [map_row(o, "order") for o in orders_raw],
            "account": account,
            "spec": self._spec(),
        }

    def cmd_rates(self, args: dict) -> dict:
        """Bars of `tf` opening in `start_utc..=end_utc` (UTC seconds), oldest first, with the
        symbol they belong to. An empty `rows` means the connected terminal has no bars there;
        a terminal that is not connected, or a copy that fails, is an error, never an empty
        answer. A window wider than MAX_RATES_BARS bars is refused, so one call cannot hold
        the bridge for long."""
        tf = str(args.get("tf") or "M1").upper()
        if tf not in MT5_TF:
            raise RuntimeError(f"Unknown timeframe {tf}")
        if args.get("start_utc") is None or args.get("end_utc") is None:
            raise RuntimeError("rates needs start_utc and end_utc")
        start, end = int(args["start_utc"]), int(args["end_utc"])
        if (end - start) // TF_SECS[tf] + 1 > MAX_RATES_BARS:
            raise RuntimeError(f"rates window too wide: more than {MAX_RATES_BARS} {tf} bars")
        if not self.ensure_connected(args.get("symbol")):
            raise RuntimeError("MetaTrader 5 is not connected")
        off = self.server_offset
        rates = mt5.copy_rates_range(self.symbol, MT5_TF[tf], srv_dt(start + off), srv_dt(end + off))
        if rates is None:
            raise RuntimeError(f"copy_rates_range failed: {mt5.last_error()}")
        rows = [
            [
                int(r["time"]) - off,
                float(r["open"]),
                float(r["high"]),
                float(r["low"]),
                float(r["close"]),
                int(r["tick_volume"]),
                int(r["spread"]),
            ]
            for r in rates
        ]
        return {"connected": True, "symbol": self.symbol, "rows": rows}

    def cmd_tick_flow(self, args: dict) -> dict:
        window_s = int(args.get("window_s") or 300)
        baseline_s = int(args.get("baseline_s") or 3600)
        if not self.ensure_connected(args.get("symbol")):
            return {"flow": None}
        end = int(time.time()) + self.server_offset + 5
        ticks = mt5.copy_ticks_range(self.symbol, srv_dt(end - baseline_s - 5), srv_dt(end), mt5.COPY_TICKS_ALL)
        if ticks is None or len(ticks) < 2:
            return {"flow": None}
        cut = (end - 5 - window_s) * 1000
        times = ticks["time_msc"]
        bids = ticks["bid"]
        recent = times >= cut
        moves = bids[1:] - bids[:-1]
        recent_moves = moves[recent[1:]]
        up = int((recent_moves > 0).sum())
        down = int((recent_moves < 0).sum())
        count = int(recent.sum())
        span_min = max(1.0, (int(times[-1]) - int(times[0])) / 60000.0)
        typical = len(ticks) / span_min
        per_min = count / (window_s / 60.0)
        recent_bids = bids[recent]
        moved = float(recent_bids[-1] - recent_bids[0]) if len(recent_bids) else 0.0
        return {
            "flow": {
                "window_s": window_s,
                "ticks": count,
                "up": up,
                "down": down,
                "buy_pct": round(100.0 * up / (up + down), 1) if (up + down) else 50.0,
                "per_min": round(per_min, 1),
                "typical_per_min": round(typical, 1),
                "activity": round(per_min / typical, 2) if typical else None,
                "moved": round(moved, 3),
            }
        }

    def cmd_history(self, args: dict) -> dict:
        from_utc = int(args.get("from_utc") or (int(time.time()) - 30 * 86400))
        if not self.ensure_connected(args.get("symbol")):
            return {"connected": False, "trades": []}
        off = self.server_offset
        now = int(time.time())
        deals = mt5.history_deals_get(srv_dt(from_utc + off - 14 * 86400), srv_dt(now + off + 120))
        if deals is None:
            return {"connected": False, "trades": []}
        open_ids = {int(p.ticket) for p in (mt5.positions_get() or ())}
        tt = (mt5.DEAL_TYPE_BUY, mt5.DEAL_TYPE_SELL)
        grouped: dict[int, list] = {}
        for d in deals:
            if int(d.type) in tt and int(d.position_id):
                grouped.setdefault(int(d.position_id), []).append(d)

        rows = []
        for pid, grp in grouped.items():
            if pid in open_ids:
                continue
            ins = [d for d in grp if int(d.entry) == mt5.DEAL_ENTRY_IN and float(d.volume) > 0]
            outs = [d for d in grp if int(d.entry) in (mt5.DEAL_ENTRY_OUT, mt5.DEAL_ENTRY_OUT_BY) and float(d.volume) > 0]
            if not ins:
                extra = mt5.history_deals_get(position=pid) or ()
                ins = [d for d in extra if int(d.entry) == mt5.DEAL_ENTRY_IN and float(d.volume) > 0]
            if not ins or not outs:
                continue
            close_utc = max(int(d.time) for d in outs) - off
            if close_utc < from_utc:
                continue
            in_vol = sum(float(d.volume) for d in ins)
            out_vol = sum(float(d.volume) for d in outs)
            if in_vol <= 0 or out_vol <= 0:
                continue
            costs = sum(float(d.commission) + float(d.swap) + float(getattr(d, "fee", 0.0) or 0.0) for d in ins + outs)
            net = sum(float(d.profit) for d in ins + outs) + costs
            last = max(outs, key=lambda d: (int(d.time), int(d.ticket)))
            reason = {
                mt5.DEAL_REASON_TP: "target",
                mt5.DEAL_REASON_SL: "stop",
                mt5.DEAL_REASON_SO: "stop out",
            }.get(int(last.reason), "closed")
            if reason == "closed" and "aurum" in (last.comment or "").lower():
                reason = "closed here"
            elif reason == "closed" and "gold app" in (last.comment or "").lower():
                reason = "closed here"
            opened = min(ins, key=lambda d: int(d.time))
            src, src_name = placed_by(getattr(opened, "reason", None), getattr(opened, "magic", None), opened.comment)
            rows.append({
                "position": pid,
                "symbol": opened.symbol,
                "side": "sell" if int(opened.type) == mt5.DEAL_TYPE_SELL else "buy",
                "volume": round(out_vol, 4),
                "open_price": round(sum(float(d.price) * float(d.volume) for d in ins) / in_vol, 5),
                "close_price": round(sum(float(d.price) * float(d.volume) for d in outs) / out_vol, 5),
                "open_utc": int(opened.time) - off,
                "close_utc": close_utc,
                "net": round(net, 2),
                "costs": round(costs, 2),
                "reason": reason,
                "closes": len(outs),
                "source": src,
                "source_name": src_name,
            })
        rows.sort(key=lambda r: r["close_utc"], reverse=True)
        return {"connected": True, "trades": rows[:1500]}

    def _level_from(self, side: str, volume: float, entry: float, dollars: float, toward: str, info) -> tuple[float, float]:
        action = mt5.ORDER_TYPE_BUY if side == "buy" else mt5.ORDER_TYPE_SELL
        win = 1 if side == "buy" else -1
        sign = win if toward == "profit" else -win
        per = mt5.order_calc_profit(action, self.symbol, volume, entry, entry + win)
        if per is None or per <= 0:
            raise RuntimeError("MetaTrader 5 could not price that order.")
        tick_size = float(info.trade_tick_size or info.point or 0.01)
        digits = int(info.digits)

        def fit(raw: float) -> float:
            if tick_size > 0:
                raw = round(raw / tick_size) * tick_size
            return round(raw, digits)

        want = dollars if toward == "profit" else -dollars
        level = fit(entry + sign * (dollars / per))
        got = None
        for _ in range(6):
            got = mt5.order_calc_profit(action, self.symbol, volume, entry, level)
            if got is None or got == 0 or abs(got - want) < 0.01:
                break
            level = fit(entry + (level - entry) * (want / got))
        winning_side = (side == "buy" and level > entry) or (side == "sell" and level < entry)
        if toward == "profit" and not winning_side:
            raise RuntimeError("Target sits on the losing side of the fill price.")
        if toward == "loss" and winning_side:
            raise RuntimeError("Stop sits on the winning side of the fill price.")
        stops = float(info.trade_stops_level or 0) * float(info.point or 0)
        if stops > 0 and abs(level - entry) < stops:
            raise RuntimeError(f"That {toward} level is closer than the broker allows.")
        return level, round(float(got), 2) if got is not None else round(want, 2)

    def _position_of(self, result) -> int:
        pid = int(getattr(result, "position", 0) or 0)
        if pid:
            return pid
        deal = int(getattr(result, "deal", 0) or 0)
        if deal:
            deals = mt5.history_deals_get(ticket=deal)
            if deals:
                pid = int(deals[0].position_id or 0)
                if pid:
                    return pid
        order = int(getattr(result, "order", 0) or 0)
        if order:
            held = mt5.positions_get(ticket=order)
            if held:
                return int(held[0].ticket)
        return order

    def _apply_levels(self, position_id: int, symbol: str, sl: float, tp: float, unchanged_ok: bool = False) -> None:
        moved = mt5.order_send({
            "action": mt5.TRADE_ACTION_SLTP,
            "symbol": symbol,
            "position": position_id,
            "sl": sl,
            "tp": tp,
        })
        if moved is not None and unchanged_ok and moved.retcode == _NO_CHANGES:
            return
        if moved is None or moved.retcode not in _FILLED:
            msg = getattr(moved, "comment", None) if moved is not None else None
            raise RuntimeError(msg or "Could not apply stop/target.")

    def _place_one(
        self,
        side: str,
        volume: float,
        profit: float | None,
        loss: float | None,
        batch_count: int = 1,
        max_order: float = MAX_ORDER_LOTS,
        max_batch: float = MAX_BATCH_LOTS,
    ) -> dict:
        term = mt5.terminal_info()
        if term is None:
            self.connected = False
            raise RuntimeError("MetaTrader 5 is not connected.")
        if not term.trade_allowed:
            raise RuntimeError("Algo Trading is off in MetaTrader 5.")
        info = mt5.symbol_info(self.symbol)
        if info is None:
            raise RuntimeError(f"Symbol {self.symbol} unavailable.")
        step = float(info.volume_step or 0.01)
        snapped = snap_volume(volume, step)
        if snapped < float(info.volume_min) or snapped > float(info.volume_max):
            raise RuntimeError(f"Lots must be between {info.volume_min:g} and {info.volume_max:g}.")
        # Re-check caps AFTER rounding to broker step: ROUND_HALF_UP can push volume over the cap.
        if over_cap(snapped, batch_count, max_order, max_batch):
            raise RuntimeError(
                f"{snapped:g} lots (x{batch_count}) exceeds Aurum's lot cap after broker-step rounding "
                f"(max {max_order:g}/order, {max_batch:g}/batch)."
            )

        last_err = "MetaTrader 5 rejected the order."
        for attempt in range(2):
            tick = mt5.symbol_info_tick(self.symbol)
            if tick is None:
                raise RuntimeError("Live gold quote unavailable.")
            price = float(tick.ask if side == "buy" else tick.bid)
            tp, realized = (0.0, 0.0) if profit is None else self._level_from(side, snapped, price, profit, "profit", info)
            sl, at_stop = (0.0, 0.0) if loss is None else self._level_from(side, snapped, price, loss, "loss", info)
            req = {
                "action": mt5.TRADE_ACTION_DEAL,
                "symbol": self.symbol,
                "volume": snapped,
                "type": mt5.ORDER_TYPE_BUY if side == "buy" else mt5.ORDER_TYPE_SELL,
                "price": price,
                "sl": sl,
                "tp": tp,
                "deviation": deviation_points(info),
                "magic": APP_MAGIC,
                "comment": "aurum",
                "type_time": mt5.ORDER_TIME_GTC,
                "type_filling": self._filling_mode(info),
            }
            res = mt5.order_send(req)
            if res is None:
                raise RuntimeError("MetaTrader 5 did not confirm the order — check open positions before retrying.")
            force_levels = False
            if res.retcode == _INVALID_STOPS and (sl or tp):
                bare = dict(req)
                bare["sl"] = 0.0
                bare["tp"] = 0.0
                res = mt5.order_send(bare)
                if res is None:
                    raise RuntimeError("MetaTrader 5 did not confirm the order — check open positions before retrying.")
                force_levels = True
            if res.retcode in _TIMEOUT_CODES:
                raise RuntimeError("Order timed out — it may have filled. Check MetaTrader 5 before retrying.")
            if res.retcode in _FILLED:
                fill = float(res.price or 0)
                if fill <= 0 and getattr(res, "deal", 0):
                    dls = mt5.history_deals_get(ticket=int(res.deal))
                    if dls:
                        fill = float(dls[0].price or 0)
                if fill <= 0:
                    fill = price
                got_vol = float(getattr(res, "volume", 0) or 0) or snapped
                tick_size = float(info.trade_tick_size or info.point or 0.01)
                slipped = abs(fill - price) >= max(tick_size * 0.5, 1e-9)
                partial = abs(got_vol - snapped) > 1e-8
                warning = None
                if (profit is not None or loss is not None) and (force_levels or slipped or partial):
                    # What the position holds right now: the levels that went out with the order,
                    # or none when the broker refused them and the order went out bare.
                    held = (0.0, 0.0, 0.0, 0.0) if force_levels else (tp, realized, sl, at_stop)
                    new_tp, new_realized, new_sl, new_at_stop = held
                    problems = []
                    # Target and stop are priced apart, so a bad target never costs the stop.
                    if profit is not None:
                        try:
                            new_tp, new_realized = self._level_from(side, got_vol, fill, profit, "profit", info)
                        except RuntimeError as exc:
                            problems.append(f"target: {exc}")
                    if loss is not None:
                        try:
                            new_sl, new_at_stop = self._level_from(side, got_vol, fill, loss, "loss", info)
                        except RuntimeError as exc:
                            problems.append(f"stop: {exc}")
                    pid = self._position_of(res)
                    try:
                        if (new_tp, new_sl) != (held[0], held[2]):
                            self._apply_levels(pid, self.symbol, new_sl, new_tp, unchanged_ok=True)
                        tp, realized, sl, at_stop = new_tp, new_realized, new_sl, new_at_stop
                    except RuntimeError as exc:
                        problems.append(str(exc))
                        if new_sl and new_tp and new_sl != held[2]:
                            try:
                                self._apply_levels(pid, self.symbol, new_sl, held[0], unchanged_ok=True)
                                tp, realized, sl, at_stop = held[0], held[1], new_sl, new_at_stop
                            except RuntimeError:
                                tp, realized, sl, at_stop = held
                        else:
                            tp, realized, sl, at_stop = held
                    if loss is not None and not sl:
                        # A stop was asked for and the position has none: never leave it open.
                        self._close_unprotected(res, side, got_vol, fill, "; ".join(problems) or "stop refused")
                    if problems:
                        warning = (
                            f"Filled at {fill:.3f}, but not every level could be set ({'; '.join(problems)}). "
                            f"Stop: {f'{sl:.3f}' if sl else 'none'}, target: {f'{tp:.3f}' if tp else 'none'}. Check MT5."
                        )
                if partial:
                    pmsg = f"Partial fill: {got_vol:g} of {snapped:g} lots."
                    warning = f"{pmsg} {warning}" if warning else pmsg
                ticket = self._position_of(res)
                return {
                    "ticket": ticket,
                    "side": side,
                    "volume": got_vol,
                    "price": fill,
                    "tp": tp,
                    "sl": sl,
                    "profit": realized,
                    "loss": at_stop,
                    "warning": warning,
                }
            last_err = getattr(res, "comment", None) or last_err
            if res.retcode not in _REQUOTE or attempt == 1:
                raise RuntimeError(last_err)
        raise RuntimeError(last_err)

    def cmd_place_orders(self, args: dict) -> dict:
        side = str(args["side"])
        if side not in ("buy", "sell"):
            raise RuntimeError("Side must be buy or sell.")
        try:
            volume = float(args["volume"])
        except (TypeError, ValueError):
            raise RuntimeError("Invalid volume.")
        try:
            count = int(args.get("count") if args.get("count") is not None else 1)
        except (TypeError, ValueError):
            raise RuntimeError("Invalid order count.")
        if count < 1 or count > 20:
            raise RuntimeError("Choose 1 to 20 orders.")
        # Per-call cap can only tighten below process env ceiling, never loosen past it.
        req_max_order = positive_lots(args.get("max_order_lots"), MAX_ORDER_LOTS)
        req_max_batch = positive_lots(args.get("max_batch_lots"), MAX_BATCH_LOTS)
        eff_max_order = min(MAX_ORDER_LOTS, req_max_order)
        eff_max_batch = min(MAX_BATCH_LOTS, req_max_batch)
        if not (math.isfinite(volume) and 0 < volume <= eff_max_order + 1e-9):
            raise RuntimeError(f"Volume must be > 0 and at most {eff_max_order:g} lots per order.")
        if volume * count > eff_max_batch + 1e-9:
            raise RuntimeError(f"Batch volume ({volume * count:g} lots) exceeds {eff_max_batch:g} lots per batch.")
        if not self.ensure_connected(args.get("symbol")):
            raise RuntimeError("MetaTrader 5 is not connected.")
        profit = float(args["profit"]) if args.get("profit") is not None else None
        loss = float(args["loss"]) if args.get("loss") is not None else None
        filled = []
        error = None
        for _ in range(count):
            try:
                done = self._place_one(side, volume, profit, loss, count, eff_max_order, eff_max_batch)
                filled.append(done)
                if done.get("warning"):
                    error = done["warning"]
                    break
            except RuntimeError as exc:
                error = str(exc)
                break
        if not filled and error:
            raise RuntimeError(error)
        return {"filled": filled, "error": error}

    def cmd_modify_sltp(self, args: dict) -> dict:
        if not self.ensure_connected(args.get("symbol")):
            raise RuntimeError("MetaTrader 5 is not connected.")
        ticket = int(args["ticket"])
        held = mt5.positions_get(ticket=ticket)
        if held is None:
            raise RuntimeError("Could not reach MetaTrader 5 to inspect that position.")
        if not held:
            raise RuntimeError("Position is no longer open.")
        pos = held[0]
        sl = float(args["sl"]) if args.get("sl") is not None else float(pos.sl or 0.0)
        tp = float(args["tp"]) if args.get("tp") is not None else float(pos.tp or 0.0)
        self._apply_levels(int(pos.ticket), pos.symbol, sl, tp, unchanged_ok=True)
        return {"ticket": int(pos.ticket), "sl": sl, "tp": tp}

    def _close_unprotected(self, res, side: str, volume: float, fill: float, why: str) -> None:
        """Close a fill whose requested stop could not be set. Always raises, so the batch stops."""
        pid = self._position_of(res)
        try:
            done = self._close_one(pid, volume)
        except RuntimeError as exc:
            raise RuntimeError(
                f"{side.upper()} {volume:g} lots filled at {fill:.3f} with NO stop ({why}), "
                f"and closing it failed ({exc}). Close #{pid} in MetaTrader 5 now!"
            ) from exc
        note = f" {done['warning']}" if done.get("warning") else ""
        raise RuntimeError(
            f"The broker refused the stop ({why}), so the {side} {volume:g} lots that filled at {fill:.3f} "
            f"were closed at once at {done['price']:.3f}.{note}"
        )

    def _close_one(self, ticket: int, volume: float | None = None) -> dict:
        held = mt5.positions_get(ticket=ticket)
        if held is None:
            err = mt5.last_error()
            if not err or err[0] != 1:
                if mt5.terminal_info() is None:
                    self.connected = False
                raise RuntimeError("MetaTrader 5 did not answer while checking that position.")
            held = ()
        if held:
            pos = held[0]
            info = mt5.symbol_info(pos.symbol)
            if info is None:
                raise RuntimeError("Symbol info unavailable.")
            selling = pos.type == mt5.POSITION_TYPE_BUY
            # Only this much: on a netting account one position can hold earlier trades too.
            want = float(pos.volume) if volume is None else min(float(volume), float(pos.volume))
            last_err = "MetaTrader 5 did not close the position."
            for attempt in range(2):
                tick = mt5.symbol_info_tick(pos.symbol)
                if tick is None:
                    raise RuntimeError("Live quote unavailable.")
                res = mt5.order_send({
                    "action": mt5.TRADE_ACTION_DEAL,
                    "symbol": pos.symbol,
                    "position": int(pos.ticket),
                    "volume": want,
                    "type": mt5.ORDER_TYPE_SELL if selling else mt5.ORDER_TYPE_BUY,
                    "price": float(tick.bid if selling else tick.ask),
                    "deviation": deviation_points(info),
                    "magic": APP_MAGIC,
                    "comment": "aurum close",
                    "type_time": mt5.ORDER_TIME_GTC,
                    "type_filling": self._filling_mode(info),
                })
                if res is None:
                    raise RuntimeError("MetaTrader 5 did not confirm the close — check MT5.")
                if res.retcode in _TIMEOUT_CODES:
                    raise RuntimeError("Close timed out — verify position in MT5.")
                if res.retcode in _FILLED:
                    cvol = float(getattr(res, "volume", 0) or 0) or want
                    partial = (_PARTIAL is not None and res.retcode == _PARTIAL) or (cvol < want - 1e-8)
                    warning = f"Position #{int(pos.ticket)} only partially closed ({cvol:g} of {want:g} lots)." if partial else None
                    return {"ticket": int(pos.ticket), "kind": "position", "price": float(res.price or 0), "volume": cvol, "partial": partial, "warning": warning}
                last_err = getattr(res, "comment", None) or last_err
                if res.retcode not in _REQUOTE or attempt == 1:
                    raise RuntimeError(last_err)
            raise RuntimeError(last_err)

        pending = mt5.orders_get(ticket=ticket)
        if pending is None:
            err = mt5.last_error()
            if not err or err[0] != 1:
                if mt5.terminal_info() is None:
                    self.connected = False
                raise RuntimeError("MetaTrader 5 did not answer while checking that order.")
            pending = ()
        if pending:
            res = mt5.order_send({"action": mt5.TRADE_ACTION_REMOVE, "order": int(ticket)})
            if res is None:
                raise RuntimeError("MetaTrader 5 did not confirm cancelling the order.")
            if res.retcode not in _FILLED:
                raise RuntimeError(getattr(res, "comment", None) or "Could not cancel order.")
            return {"ticket": int(ticket), "kind": "order", "price": 0.0, "volume": 0.0, "partial": False, "warning": None}
        raise RuntimeError("That order is already closed.")

    def cmd_close_trades(self, args: dict) -> dict:
        tickets = [int(t) for t in args.get("tickets") or []]
        if not tickets:
            raise RuntimeError("Nothing to close.")
        if not self.ensure_connected(args.get("symbol")):
            raise RuntimeError("MetaTrader 5 is not connected.")
        term = mt5.terminal_info()
        if term is None:
            self.connected = False
            raise RuntimeError("MetaTrader 5 is not connected.")
        if not term.trade_allowed:
            raise RuntimeError("Algo Trading is off in MetaTrader 5.")
        closed = []
        error = None
        for ticket in tickets:
            try:
                done = self._close_one(ticket)
                closed.append(done)
                if done.get("warning") and error is None:
                    error = done["warning"]
            except RuntimeError as exc:
                if error is None:
                    error = str(exc)
        if not closed and error:
            raise RuntimeError(error)
        return {"closed": closed, "error": error}


def main() -> None:
    symbol = sys.argv[1] if len(sys.argv) > 1 else "XAUUSD247"
    bridge = Bridge(symbol)
    handlers = {
        "tick": bridge.cmd_tick,
        "desk": bridge.cmd_desk,
        "rates": bridge.cmd_rates,
        "tick_flow": bridge.cmd_tick_flow,
        "history": bridge.cmd_history,
        "place_orders": bridge.cmd_place_orders,
        "modify_sltp": bridge.cmd_modify_sltp,
        "close_trades": bridge.cmd_close_trades,
    }
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        req_id = None
        try:
            msg = json.loads(line)
            req_id = msg.get("id")
            cmd = msg.get("cmd")
            if cmd == "shutdown":
                break
            fn = handlers.get(cmd)
            if fn is None:
                raise RuntimeError(f"Unknown command: {cmd}")
            check_auth(str(cmd), msg.get("token"))
            data = fn(msg.get("args") or {})
            out = {"id": req_id, "ok": True, "data": data}
        except Exception as exc:
            out = {"id": req_id, "ok": False, "error": str(exc)}
        sys.stdout.write(json.dumps(out, separators=(",", ":")) + "\n")
        sys.stdout.flush()
    mt5.shutdown()


if __name__ == "__main__":
    main()
