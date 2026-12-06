import logging
import socket
import threading
import time
from contextlib import contextmanager
from datetime import datetime, timezone
from decimal import Decimal, ROUND_HALF_UP

import MetaTrader5 as mt5

from . import db
from .config import LOOKBACK_DAYS, SYMBOL, TF_SECONDS, TIMEFRAMES

# The GoldTickPush service in MetaTrader connects here and sends each new tick.
TICK_PUSH_PORT = 47321

log = logging.getLogger(__name__)

MT5_TF = {
    "M1": mt5.TIMEFRAME_M1,
    "M5": mt5.TIMEFRAME_M5,
    "M15": mt5.TIMEFRAME_M15,
    "M30": mt5.TIMEFRAME_M30,
    "H1": mt5.TIMEFRAME_H1,
    "H4": mt5.TIMEFRAME_H4,
    "D1": mt5.TIMEFRAME_D1,
}

# Window size per request during backfill, sized to stay well under typical "Max bars" limits.
BACKFILL_WINDOW_DAYS = {"M1": 7, "M5": 30, "M15": 60, "M30": 120, "H1": 240, "H4": 730, "D1": 3650}
# Magic stamped on orders this app sends, so they can be told apart from other Expert Advisors.
APP_MAGIC = 251016
# How far the price may move, in dollars, before the broker requotes an instant-execution order.
DEVIATION_USD = 0.25


def _deviation_points(info) -> int:
    """DEVIATION_USD in the symbol's points, which is the unit MetaTrader expects."""
    point = float(getattr(info, "point", 0) or 0.001)
    return max(1, round(DEVIATION_USD / point))


# A market order is done when the broker reports one of these. Partial still opened a position.
_FILLED = {mt5.TRADE_RETCODE_DONE, mt5.TRADE_RETCODE_PLACED}
if hasattr(mt5, "TRADE_RETCODE_DONE_PARTIAL"):
    _FILLED.add(mt5.TRADE_RETCODE_DONE_PARTIAL)
# Rejected before a fill, so one fresh price is safe to send again.
_REQUOTE = {
    code for name in ("TRADE_RETCODE_REQUOTE", "TRADE_RETCODE_PRICE_CHANGED", "TRADE_RETCODE_PRICE_OFF")
    if (code := getattr(mt5, name, None)) is not None
}
_INVALID_STOPS = getattr(mt5, "TRADE_RETCODE_INVALID_STOPS", 10016)
_PARTIAL = getattr(mt5, "TRADE_RETCODE_DONE_PARTIAL", None)
_TIMEOUT_CODES = {
    code for name in ("TRADE_RETCODE_TIMEOUT", "TRADE_RETCODE_CONNECTION")
    if (code := getattr(mt5, name, None)) is not None
}


def _snap_volume(volume: float, step: float) -> float:
    """Snap volume to broker step using half-up rounding to match the frontend ticket."""
    if step <= 0:
        return round(float(volume), 8)
    d_vol = Decimal(str(volume))
    d_step = Decimal(str(step))
    snapped = (d_vol / d_step).quantize(Decimal("1"), rounding=ROUND_HALF_UP) * d_step
    return float(round(snapped, 8))


def placed_by(reason: int | None, magic: int | None, comment: str | None) -> tuple[str, str]:
    """Who sent the order. MetaTrader keeps a reason and a magic number, not the EA file name."""
    magic_n = int(magic or 0)
    text = (comment or "").strip()
    low = text.lower()
    if magic_n == APP_MAGIC or low in {"gold app", "gold app close"}:
        return "app", "Gold app"
    kind = int(reason) if reason is not None else -1
    if kind == 1:
        return "phone", "Phone"
    if kind == 2:
        return "web", "Web"
    if kind == 3 or magic_n not in (0,):
        return "ea", _ea_name(text, magic_n)
    return "manual", "Manual"


def _ea_name(comment: str, magic: int) -> str:
    low = comment.lower()
    if not comment or low in {"sl", "tp", "so"} or comment.startswith("["):
        return f"EA {magic}" if magic else "EA"
    return comment


def _srv_dt(srv_ts: int) -> datetime:
    # MT5 bar times are raw trade-server seconds; it expects request datetimes in the same frame.
    return datetime.fromtimestamp(srv_ts, tz=timezone.utc)


def _deals_by_position(deals) -> dict[int, list]:
    grouped: dict[int, list] = {}
    trade = (mt5.DEAL_TYPE_BUY, mt5.DEAL_TYPE_SELL)
    for deal in deals:
        if int(deal.type) not in trade or not int(deal.position_id):
            continue
        grouped.setdefault(int(deal.position_id), []).append(deal)
    return grouped


def _entries(group: list):
    return [d for d in group if int(d.entry) == mt5.DEAL_ENTRY_IN and float(d.volume) > 0]


def _exits(group: list):
    out = (mt5.DEAL_ENTRY_OUT, mt5.DEAL_ENTRY_OUT_BY)
    return [d for d in group if int(d.entry) in out and float(d.volume) > 0]


class MT5Feed:
    def __init__(self, symbol: str = SYMBOL):
        self.symbol = symbol
        self.lock = threading.RLock()
        self.connected = False
        self.server_offset = 0
        self._tick_cond = threading.Condition()
        self._tick_seq = 0
        self._pushed: dict | None = None
        self._pushed_at = 0.0
        # Positions that closed, newest last, numbered so each WebSocket sends every one once.
        self._closed: list[dict] = []
        self._closed_n = 0
        self._tick_stop = threading.Event()
        # Set while an order is waiting for the terminal, so price and account reads step aside.
        self._trade_waiting = threading.Event()
        self._cache_lock = threading.Lock()
        self._day_lock = threading.Lock()
        self._book: dict | None = None
        self._live: dict | None = None
        self._parts: dict | None = None
        self._parts_key: int | None = None
        self._day_key: int | None = None
        self._day_at = 0.0
        self._day_due = False
        self._fast_at = 0.0
        self._connect_try = 0.0
        self._offset_ready = False
        self._offset_at = 0.0
        self._offset_lock = threading.Lock()
        self._values: dict[str, tuple[float, float]] = {}
        self._profit_cache: dict[tuple, float] = {}
        self._midnight: dict[tuple[str, int], float] = {}
        self._flow: dict | None = None
        self._flow_at = 0.0
        self._tick_thread = threading.Thread(target=self._serve_ticks, name="tick-push", daemon=True)
        self._pace_thread = threading.Thread(target=self._pace, name="mt5-pace", daemon=True)
        self._tick_thread.start()
        self._pace_thread.start()

    def _yield_to_trades(self) -> None:
        deadline = time.monotonic() + 8
        while self._trade_waiting.is_set() and time.monotonic() < deadline:
            time.sleep(0.002)

    @contextmanager
    def _for_read(self):
        self._yield_to_trades()
        with self.lock:
            yield

    @contextmanager
    def _trading(self):
        self._trade_waiting.set()
        try:
            with self.lock:
                yield
        finally:
            self._trade_waiting.clear()

    def _empty_book(self) -> dict:
        return {"connected": False, "symbol": self.symbol, "positions": [], "orders": []}

    def _store_fast(self, book: dict, live: dict) -> None:
        with self._cache_lock:
            before = self._book
            self._book = book
            self._live = live
            self._fast_at = time.time()
        self._note_closed(before, book)

    def _note_closed(self, before: dict | None, after: dict) -> None:
        """Record positions that left the book. Two connected readings only, so a dropped connection is not a close."""
        if not before or not before.get("connected") or not after.get("connected"):
            return
        still = {p["ticket"] for p in after["positions"]}
        gone = [p for p in before["positions"] if p["ticket"] not in still]
        if not gone:
            return
        net = round(sum((p.get("profit") or 0.0) + (p.get("swap") or 0.0) for p in gone), 2)
        with self._tick_cond:
            self._closed_n += 1
            self._closed.append({"kind": "closed", "n": self._closed_n, "count": len(gone), "net": net})
            del self._closed[:-50]
            self._tick_cond.notify_all()

    def closed_since(self, n: int | None) -> tuple[int, list[dict]]:
        """Closes numbered after `n`. With n None, none: a new page starts from now."""
        with self._tick_cond:
            if n is None:
                return self._closed_n, []
            return self._closed_n, [e for e in self._closed if e["n"] > n]

    def _mark_day_due(self) -> None:
        with self._cache_lock:
            self._day_due = True

    def _note_day(self, day_start: int) -> None:
        with self._cache_lock:
            if self._day_key != day_start:
                self._day_key = day_start
                self._day_due = True

    def _cached_desk(self, day_start: int) -> tuple[dict | None, dict | None, dict | None]:
        with self._cache_lock:
            parts = self._parts if self._parts_key == day_start else None
            return self._book, self._live, parts

    def connect(self) -> bool:
        with self.lock:
            if self.connected and mt5.terminal_info() is not None:
                ready = self._offset_ready
            else:
                ready = False
                if not mt5.initialize():
                    log.warning("MT5 initialize failed: %s", mt5.last_error())
                    self.connected = False
                    return False
                if not mt5.symbol_select(self.symbol, True):
                    log.error("Symbol %s not available: %s", self.symbol, mt5.last_error())
                    mt5.shutdown()
                    self.connected = False
                    return False
                self.connected = True
        if ready:
            return True
        # A second caller waits here instead of reading prices with the clock still unknown.
        with self._offset_lock:
            if not self._offset_ready:
                self._detect_offset()
        return True

    def shutdown(self) -> None:
        self._tick_stop.set()
        with self._tick_cond:
            self._tick_cond.notify_all()
        self._pace_thread.join(timeout=2)
        with self.lock:
            mt5.shutdown()
            self.connected = False

    def _detect_offset(self) -> None:
        # Sleep outside the terminal lock so a price read is not stuck behind this.
        for _ in range(10):
            with self.lock:
                tick = mt5.symbol_info_tick(self.symbol)
                found = tick is not None and abs(tick.time - time.time()) < 15 * 3600
                if found:
                    raw = tick.time - time.time()
                    # Server offsets are whole quarter-hours; rounding absorbs tick staleness.
                    self.server_offset = int(round(raw / 900.0) * 900)
            if found:
                break
            time.sleep(0.5)
        with db.session() as conn:
            db.set_meta(conn, "server_offset", str(self.server_offset))
        self._offset_ready = True
        self._offset_at = time.time()
        log.info("Server time offset: %+d s", self.server_offset)

    def _refresh_offset(self) -> None:
        """Re-check broker server offset (handles broker DST clock changes without a restart)."""
        with self._for_read():
            if not self.connected:
                return
            tick = mt5.symbol_info_tick(self.symbol)
            if tick is None or abs(tick.time - time.time()) >= 15 * 3600:
                return
            raw = tick.time - time.time()
            new_off = int(round(raw / 900.0) * 900)
        self._offset_at = time.time()
        if new_off != self.server_offset:
            log.info("Server time offset changed: %+d s -> %+d s", self.server_offset, new_off)
            self.server_offset = new_off
            with db.session() as conn:
                db.set_meta(conn, "server_offset", str(self.server_offset))

    def _rows(self, rates) -> list[tuple]:
        off = self.server_offset
        return [
            (int(r["time"]) - off, float(r["open"]), float(r["high"]), float(r["low"]), float(r["close"]),
             int(r["tick_volume"]), int(r["spread"]))
            for r in rates
        ]

    def _fetch_range(self, tf: str, start_srv: int, end_srv: int):
        with self._for_read():
            rates = mt5.copy_rates_range(self.symbol, MT5_TF[tf], _srv_dt(start_srv), _srv_dt(end_srv))
        if rates is None:
            log.debug("copy_rates_range %s returned None: %s", tf, mt5.last_error())
            return []
        return rates

    def _last_time(self, conn, tf: str) -> int | None:
        row = conn.execute("SELECT MAX(time_utc) AS t FROM candles WHERE tf=?", (tf,)).fetchone()
        return row["t"]

    def backfill(self, tf: str) -> int:
        now_srv = int(time.time()) + self.server_offset
        with db.session() as conn:
            if db.get_meta(conn, f"backfilled_{tf}") == "1":
                return 0
            first = conn.execute("SELECT MIN(time_utc) AS t FROM candles WHERE tf=?", (tf,)).fetchone()["t"]
        start_srv = now_srv - LOOKBACK_DAYS * 86400
        end_target = (first + self.server_offset) if first else now_srv
        window = BACKFILL_WINDOW_DAYS[tf] * 86400
        total = 0
        cursor = start_srv
        while cursor < end_target:
            stop = min(cursor + window, end_target + TF_SECONDS[tf])
            rates = self._fetch_range(tf, cursor, stop)
            if len(rates):
                with db.session() as conn:
                    total += db.upsert_candles(conn, tf, self._rows(rates))
            cursor = stop
        with db.session() as conn:
            db.set_meta(conn, f"backfilled_{tf}", "1")
        log.info("Backfilled %s: %d bars", tf, total)
        return total

    def sync(self, tf: str) -> int:
        with db.session() as conn:
            last = self._last_time(conn, tf)
        now_srv = int(time.time()) + self.server_offset
        if last is None:
            start_srv = now_srv - BACKFILL_WINDOW_DAYS[tf] * 86400
        else:
            # Re-fetch the last two bars so the still-forming bar gets updated.
            start_srv = last + self.server_offset - TF_SECONDS[tf]
        rates = self._fetch_range(tf, start_srv, now_srv + 86400)
        if not len(rates):
            return 0
        with db.session() as conn:
            n = db.upsert_candles(conn, tf, self._rows(rates))
            db.set_meta(conn, f"synced_{tf}", str(int(time.time())))
        return n

    def sync_all(self, backfill: bool = True) -> dict[str, int]:
        if not self.connect():
            return {}
        result = {}
        for tf in TIMEFRAMES:
            self._yield_to_trades()
            try:
                if backfill:
                    self.backfill(tf)
                result[tf] = self.sync(tf)
            except Exception:
                log.exception("Sync failed for %s", tf)
        return result

    def account_trades(self) -> dict:
        """Open positions and pending orders. Served from the pace-thread cache."""
        book, _, _ = self._cached_desk(self._day_key or 0)
        if book is None:
            self._refresh_fast()
            book, _, _ = self._cached_desk(self._day_key or 0)
        return book or self._empty_book()

    def _cached_profit(self, action: int, symbol: str, volume: float, entry: float, level: float) -> float | None:
        """Dollar result of a level. Same inputs always match, so a repeat read does not call the terminal."""
        if level <= 0 or volume <= 0:
            return None
        key = (int(action), symbol, round(volume, 4), round(entry, 5), round(level, 5))
        hit = self._profit_cache.get(key)
        if hit is not None:
            return hit
        value = mt5.order_calc_profit(action, symbol, volume, entry, level)
        if value is None:
            return None
        got = round(float(value), 2)
        if len(self._profit_cache) > 2000:
            self._profit_cache.clear()
        self._profit_cache[key] = got
        return got

    def _value_per_lot(self, symbol: str) -> float | None:
        """Account currency earned by a buy for a 1.0 price rise on 1 lot. Gold is linear, so one sample is enough."""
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
        value = float(per)
        self._values[symbol] = (value, now)
        return value

    def _book_body(self) -> dict:
        """Caller holds the terminal lock and the connection is up."""
        positions = mt5.positions_get()
        orders = mt5.orders_get()
        if positions is None or orders is None:
            err = mt5.last_error()
            if not err or err[0] != 1:
                log.warning("MT5 trades read failed: %s", err)
                if mt5.terminal_info() is None:
                    self.connected = False
                return self._empty_book()
            positions = positions or ()
            orders = orders or ()
        off = self.server_offset

        def side(code: int) -> str:
            return {
                mt5.ORDER_TYPE_BUY: "buy",
                mt5.ORDER_TYPE_SELL: "sell",
                mt5.ORDER_TYPE_BUY_LIMIT: "buy limit",
                mt5.ORDER_TYPE_SELL_LIMIT: "sell limit",
                mt5.ORDER_TYPE_BUY_STOP: "buy stop",
                mt5.ORDER_TYPE_SELL_STOP: "sell stop",
                mt5.ORDER_TYPE_BUY_STOP_LIMIT: "buy stop limit",
                mt5.ORDER_TYPE_SELL_STOP_LIMIT: "sell stop limit",
            }.get(int(code), "order")

        def row(raw, kind: str) -> dict:
            d = raw._asdict()
            opened = int(d.get("time") or d.get("time_setup") or 0)
            source, source_name = placed_by(d.get("reason"), d.get("magic"), d.get("comment"))
            volume = float(d.get("volume") if kind == "position" else d.get("volume_current") or 0)
            entry = float(d["price_open"])
            action = mt5.ORDER_TYPE_SELL if int(d["type"]) % 2 else mt5.ORDER_TYPE_BUY
            return {
                "ticket": int(d["ticket"]),
                "symbol": d["symbol"],
                "side": side(d["type"]),
                "kind": kind,
                "volume": volume,
                "price": entry,
                "sl": float(d["sl"] or 0),
                "tp": float(d["tp"] or 0),
                "profit": float(d["profit"]) if kind == "position" else None,
                "potential": self._cached_profit(action, d["symbol"], volume, entry, float(d["tp"] or 0)),
                "risk": self._cached_profit(action, d["symbol"], volume, entry, float(d["sl"] or 0)),
                "swap": float(d.get("swap") or 0),
                "time_utc": opened - off if opened else 0,
                "comment": d.get("comment") or "",
                "magic": int(d.get("magic") or 0),
                "source": source,
                "source_name": source_name,
            }

        info = mt5.symbol_info(self.symbol)
        spec: dict = {}
        if info is not None:
            spec = {
                "contract": float(info.trade_contract_size or 0),
                "digits": int(info.digits or 2),
                "tick_size": float(info.trade_tick_size or info.point or 0.01),
                "volume_step": float(info.volume_step or 0.01),
                "volume_min": float(info.volume_min or 0.01),
                "volume_max": float(info.volume_max or 100),
                "value_per_lot": self._value_per_lot(self.symbol),
            }
        return {
            "connected": True,
            "symbol": self.symbol,
            "positions": [row(p, "position") for p in positions],
            "orders": [row(o, "order") for o in orders],
            **spec,
        }

    def _live_body(self) -> dict:
        """Balance and margin. Caller holds the terminal lock."""
        info = mt5.account_info()
        if info is None:
            if mt5.terminal_info() is None:
                self.connected = False
            return {"connected": False}
        return {
            "connected": True,
            "currency": info.currency,
            "balance": round(float(info.balance), 2),
            "equity": round(float(info.equity), 2),
            "floating": round(float(info.profit), 2),
            "margin_free": round(float(info.margin_free), 2),
            "margin_level": round(float(info.margin_level), 1) if info.margin_level else None,
            "margin_used": round(float(info.margin), 2),
            "margin_call": float(info.margin_so_call),
            "stop_out": float(info.margin_so_so),
            "stop_mode_pct": int(info.margin_so_mode) == mt5.ACCOUNT_STOPOUT_MODE_PERCENT,
        }

    def _level_from(self, side: str, volume: float, entry: float, dollars: float, toward: str, info) -> tuple[float, float]:
        """Price for a profit target or a loss stop. `dollars` is a positive amount."""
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
            if got is None or got == 0:
                break
            if abs(got - want) < 0.01:
                break
            level = fit(entry + (level - entry) * (want / got))
        winning_side = (side == "buy" and level > entry) or (side == "sell" and level < entry)
        if toward == "profit" and not winning_side:
            raise RuntimeError("The target would sit on the losing side of the filled price, so it was not set.")
        if toward == "loss" and winning_side:
            raise RuntimeError("The stop would sit on the winning side of the filled price, so it was not set.")
        stops = float(info.trade_stops_level or 0) * float(info.point or 0)
        if stops > 0 and abs(level - entry) < stops:
            word = "profit" if toward == "profit" else "loss"
            raise RuntimeError(f"That {word} puts the price closer than the broker allows.")
        realized = round(float(got), 2) if got is not None else round(want, 2)
        return level, realized

    def _market_request(self, side: str, volume: float, profit: float | None, loss: float | None) -> dict:
        """Build a market order. Target and stop go out with the fill so the broker does it in one trip. Caller holds the lock."""
        if side not in ("buy", "sell"):
            raise RuntimeError("Choose buy or sell.")
        if profit is not None and profit <= 0:
            raise RuntimeError("Enter a profit greater than zero.")
        if loss is not None and loss <= 0:
            raise RuntimeError("Enter a loss greater than zero.")
        if not self.connected:
            raise RuntimeError("MetaTrader 5 is not connected.")
        term = mt5.terminal_info()
        if term is not None and not term.trade_allowed:
            raise RuntimeError("Algo Trading is off in MetaTrader 5. Turn it on, then try again.")
        info = mt5.symbol_info(self.symbol)
        tick = mt5.symbol_info_tick(self.symbol)
        if info is None or tick is None:
            raise RuntimeError("Gold price is not available from MetaTrader 5.")
        if not info.visible and not mt5.symbol_select(self.symbol, True):
            raise RuntimeError("MetaTrader 5 could not select the gold symbol.")
        step = float(info.volume_step or 0.01)
        snapped = _snap_volume(volume, step)
        if snapped < float(info.volume_min) or snapped > float(info.volume_max):
            raise RuntimeError(f"Lots must be between {info.volume_min:g} and {info.volume_max:g}.")
        price = float(tick.ask if side == "buy" else tick.bid)
        tp, realized = (0.0, 0.0) if profit is None else self._level_from(side, snapped, price, profit, "profit", info)
        sl, at_stop = (0.0, 0.0) if loss is None else self._level_from(side, snapped, price, loss, "loss", info)
        filling = int(info.filling_mode or 0)
        if filling & 1:
            type_filling = mt5.ORDER_FILLING_FOK
        elif filling & 2:
            type_filling = mt5.ORDER_FILLING_IOC
        else:
            type_filling = mt5.ORDER_FILLING_RETURN
        request = {
            "action": mt5.TRADE_ACTION_DEAL,
            "symbol": self.symbol,
            "volume": snapped,
            "type": mt5.ORDER_TYPE_BUY if side == "buy" else mt5.ORDER_TYPE_SELL,
            "price": price,
            "sl": sl,
            "tp": tp,
            "deviation": _deviation_points(info),
            "magic": APP_MAGIC,
            "comment": "gold app",
            "type_time": mt5.ORDER_TIME_GTC,
            "type_filling": type_filling,
        }
        return {
            "request": request,
            "info": info,
            "profit": profit,
            "loss": loss,
            "plan": {
                "side": side,
                "volume": snapped,
                "profit": realized,
                "loss": at_stop,
                "price": price,
                "tp": tp,
                "sl": sl,
            },
        }

    def plan_market(self, side: str, volume: float, profit: float | None, loss: float | None) -> dict:
        """Price a market order, its target, and its stop. Nothing is sent."""
        if not self.connected and not self.connect():
            raise RuntimeError("MetaTrader 5 is not connected.")
        with self._for_read():
            return self._market_request(side, volume, profit, loss)["plan"]

    def _reject(self, result, fallback: str) -> str:
        comment = getattr(result, "comment", None) if result is not None else None
        return comment or fallback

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

    def _apply_levels(self, position_id: int, sl: float, tp: float) -> None:
        moved = mt5.order_send({
            "action": mt5.TRADE_ACTION_SLTP,
            "symbol": self.symbol,
            "position": position_id,
            "sl": sl,
            "tp": tp,
        })
        if moved is None or moved.retcode not in _FILLED:
            raise RuntimeError(self._reject(moved, "The order filled, but the target or stop could not be set."))

    def _finish_fill(self, built: dict, request: dict, result, force_levels: bool) -> dict:
        """Use the stops that went out with the order. Reprice them only when the fill moved."""
        fill = float(result.price or 0)
        if fill <= 0 and getattr(result, "deal", 0):
            deals = mt5.history_deals_get(ticket=int(result.deal))
            if deals:
                fill = float(deals[0].price or 0)
        if fill <= 0:
            fill = float(request["price"])
        info = built["info"]
        tick_size = float(info.trade_tick_size or info.point or 0.01)
        side = built["plan"]["side"]
        volume = float(getattr(result, "volume", 0) or 0) or float(request["volume"])
        tp, realized = built["plan"]["tp"], built["plan"]["profit"]
        sl, at_stop = built["plan"]["sl"], built["plan"]["loss"]
        slipped = abs(fill - float(request["price"])) >= max(tick_size * 0.5, 1e-9)
        partial = abs(volume - float(request["volume"])) > 1e-8
        warning: str | None = None
        if (built["profit"] is not None or built["loss"] is not None) and (force_levels or slipped or partial):
            tp, realized = (0.0, 0.0)
            sl, at_stop = (0.0, 0.0)
            try:
                if built["profit"] is not None:
                    tp, realized = self._level_from(side, volume, fill, built["profit"], "profit", info)
                if built["loss"] is not None:
                    sl, at_stop = self._level_from(side, volume, fill, built["loss"], "loss", info)
                if tp or sl:
                    self._apply_levels(self._position_of(result), sl, tp)
            except RuntimeError as exc:
                tp, realized, sl, at_stop = 0.0, 0.0, 0.0, 0.0
                warning = f"Order FILLED at {fill:.3f} with NO target/stop set ({exc}). Check MetaTrader 5."
                log.warning("Filled order without stops: %s", warning)
        if partial:
            part_note = f"Partial fill: {volume:g} of {float(request['volume']):g} lots."
            warning = f"{part_note} {warning}" if warning else part_note
        ticket = int(getattr(result, "position", 0) or 0) or int(getattr(result, "order", 0) or 0)
        return {
            "side": side,
            "volume": volume,
            "profit": realized,
            "loss": at_stop,
            "price": fill,
            "tp": tp,
            "sl": sl,
            "ticket": ticket,
            **({"warning": warning} if warning else {}),
        }

    def _place_one(self, side: str, volume: float, profit: float | None, loss: float | None) -> dict:
        """Caller holds the terminal lock. One broker trip unless the fill slips or the stops are refused."""
        started = time.perf_counter()
        last = "MetaTrader 5 did not accept the order."
        for attempt in range(2):
            built = self._market_request(side, volume, profit, loss)
            request = built["request"]
            result = mt5.order_send(request)
            if result is None:
                raise RuntimeError("MetaTrader 5 did not confirm the order — check your open positions before retrying.")
            if result.retcode in _FILLED:
                done = self._finish_fill(built, request, result, force_levels=False)
                log.info("Market %s %.2f filled at %.3f in %d ms", done["side"], done["volume"], done["price"],
                         int((time.perf_counter() - started) * 1000))
                return done
            if result.retcode in _TIMEOUT_CODES:
                raise RuntimeError("The order timed out — it may have filled. Check your open positions before retrying.")
            if result.retcode == _INVALID_STOPS and (request["sl"] or request["tp"]):
                bare = dict(request)
                bare["sl"] = 0.0
                bare["tp"] = 0.0
                result = mt5.order_send(bare)
                if result is None:
                    raise RuntimeError("MetaTrader 5 did not confirm the order — check your open positions before retrying.")
                if result.retcode in _FILLED:
                    done = self._finish_fill(built, bare, result, force_levels=True)
                    log.info("Market %s %.2f filled at %.3f in %d ms", done["side"], done["volume"], done["price"],
                             int((time.perf_counter() - started) * 1000))
                    return done
                if result.retcode in _TIMEOUT_CODES:
                    raise RuntimeError("The order timed out — it may have filled. Check your open positions before retrying.")
            last = self._reject(result, last)
            code = getattr(result, "retcode", None)
            if code not in _REQUOTE or attempt == 1:
                raise RuntimeError(last)
        raise RuntimeError(last)

    def _refresh_after_trade(self) -> None:
        if not self.connected:
            return
        try:
            self._store_fast(self._book_body(), self._live_body())
        except Exception:
            log.exception("refresh after trade failed")

    def place_markets(self, side: str, volume: float, profit: float | None, loss: float | None, count: int = 1) -> dict:
        """Send `count` market orders back to back, ahead of price and account reads."""
        count = int(count)
        if count < 1 or count > 20:
            raise RuntimeError("Choose 1 to 20 orders.")
        if not self.connected and not self.connect():
            raise RuntimeError("MetaTrader 5 is not connected.")
        filled: list[dict] = []
        error: str | None = None
        with self._trading():
            for _ in range(count):
                try:
                    done = self._place_one(side, volume, profit, loss)
                    filled.append(done)
                    if done.get("warning"):
                        error = done["warning"]
                        break
                except RuntimeError as exc:
                    error = str(exc)
                    break
            self._refresh_after_trade()
        self._mark_day_due()
        if not filled and error:
            raise RuntimeError(error)
        return {"filled": filled, "error": error}

    def place_market(self, side: str, volume: float, profit: float | None, loss: float | None) -> dict:
        """Send one market order. The target and stop travel with it."""
        return self.place_markets(side, volume, profit, loss, 1)["filled"][0]

    def _close_one(self, ticket: int) -> dict:
        held = mt5.positions_get(ticket=ticket)
        if held is None:
            err = mt5.last_error()
            if not err or err[0] != 1:
                if mt5.terminal_info() is None:
                    self.connected = False
                raise RuntimeError("MetaTrader 5 did not answer while checking that position. Check the terminal.")
            held = ()
        if held:
            pos = held[0]
            info = mt5.symbol_info(pos.symbol)
            if info is None:
                raise RuntimeError("The symbol info for that position is not available.")
            selling = pos.type == mt5.POSITION_TYPE_BUY
            filling = int(info.filling_mode or 0)
            if filling & 1:
                type_filling = mt5.ORDER_FILLING_FOK
            elif filling & 2:
                type_filling = mt5.ORDER_FILLING_IOC
            else:
                type_filling = mt5.ORDER_FILLING_RETURN
            last = "MetaTrader 5 did not close the position."
            for attempt in range(2):
                tick = mt5.symbol_info_tick(pos.symbol)
                if tick is None:
                    raise RuntimeError("The price for that position is not available.")
                result = mt5.order_send({
                    "action": mt5.TRADE_ACTION_DEAL,
                    "symbol": pos.symbol,
                    "position": int(pos.ticket),
                    "volume": float(pos.volume),
                    "type": mt5.ORDER_TYPE_SELL if selling else mt5.ORDER_TYPE_BUY,
                    "price": float(tick.bid if selling else tick.ask),
                    "deviation": _deviation_points(info),
                    "magic": APP_MAGIC,
                    "comment": "gold app close",
                    "type_time": mt5.ORDER_TIME_GTC,
                    "type_filling": type_filling,
                })
                if result is None:
                    raise RuntimeError("MetaTrader 5 did not confirm the close — check your open positions.")
                if result.retcode in _FILLED:
                    closed_vol = float(getattr(result, "volume", 0) or 0) or float(pos.volume)
                    partial = (_PARTIAL is not None and result.retcode == _PARTIAL) or (closed_vol < float(pos.volume) - 1e-8)
                    warning = (f"Position #{int(pos.ticket)} only partially closed ({closed_vol:g} of {float(pos.volume):g} lots). Check MT5."
                               if partial else None)
                    return {
                        "ticket": int(pos.ticket),
                        "kind": "position",
                        "price": float(result.price or 0),
                        "volume": closed_vol,
                        **({"partial": True, "warning": warning} if warning else {}),
                    }
                if result.retcode in _TIMEOUT_CODES:
                    raise RuntimeError("Closing timed out — the position may still be open. Check MetaTrader 5.")
                last = self._reject(result, last)
                if result.retcode not in _REQUOTE or attempt == 1:
                    raise RuntimeError(last)
            raise RuntimeError(last)
        pending = mt5.orders_get(ticket=ticket)
        if pending is None:
            err = mt5.last_error()
            if not err or err[0] != 1:
                if mt5.terminal_info() is None:
                    self.connected = False
                raise RuntimeError("MetaTrader 5 did not answer while checking that order. Check the terminal.")
            pending = ()
        if pending:
            result = mt5.order_send({"action": mt5.TRADE_ACTION_REMOVE, "order": int(ticket)})
            if result is None:
                raise RuntimeError("MetaTrader 5 did not confirm cancelling the order — check the terminal.")
            if result.retcode in _TIMEOUT_CODES:
                raise RuntimeError("Cancelling timed out — check pending orders in MetaTrader 5.")
            if result.retcode not in _FILLED:
                raise RuntimeError(self._reject(result, "MetaTrader 5 did not cancel the order."))
            return {"ticket": int(ticket), "kind": "order", "price": 0.0}
        raise RuntimeError("That order is already closed.")

    def close_trades(self, tickets: list[int]) -> dict:
        """Close or cancel each ticket without a round trip between them."""
        if not tickets:
            raise RuntimeError("Nothing to close.")
        if not self.connected and not self.connect():
            raise RuntimeError("MetaTrader 5 is not connected.")
        closed: list[dict] = []
        error: str | None = None
        with self._trading():
            term = mt5.terminal_info()
            if term is None:
                self.connected = False
                raise RuntimeError("MetaTrader 5 is not connected.")
            if not term.trade_allowed:
                raise RuntimeError("Algo Trading is off in MetaTrader 5. Turn it on, then try again.")
            for ticket in tickets:
                try:
                    done = self._close_one(int(ticket))
                    closed.append(done)
                    if done.get("warning") and error is None:
                        error = done["warning"]
                except RuntimeError as exc:
                    if error is None:
                        error = str(exc)
            self._refresh_after_trade()
        self._mark_day_due()
        if not closed and error:
            raise RuntimeError(error)
        return {"closed": closed, "error": error}

    def close_trade(self, ticket: int) -> dict:
        """Close an open position at the market, or cancel a waiting order."""
        return self.close_trades([int(ticket)])["closed"][0]

    def _price_at_midnight(self, symbol: str, day_start_utc: int) -> float | None:
        key = (symbol, day_start_utc)
        if key in self._midnight:
            return self._midnight[key]
        bars = mt5.copy_rates_from(symbol, mt5.TIMEFRAME_M1, _srv_dt(day_start_utc + self.server_offset - 1), 1)
        if bars is None or not len(bars):
            return None
        price = float(bars[-1]["close"])
        if len(self._midnight) > 30:
            self._midnight.clear()
        self._midnight[key] = price
        return price

    def _day_parts(self, day_start_utc: int) -> dict:
        """Closed-trade result since local midnight. Caller holds the terminal lock."""
        off = self.server_offset
        now = int(time.time())
        # One history read covers entries that opened before today. A per-trade lookup was the slow part.
        deals = mt5.history_deals_get(_srv_dt(day_start_utc + off - 30 * 86400), _srv_dt(now + off + 60)) or ()
        trade_types = (mt5.DEAL_TYPE_BUY, mt5.DEAL_TYPE_SELL)
        entries: dict[int, object] = {}
        for deal in deals:
            if deal.type in trade_types and int(deal.entry) == mt5.DEAL_ENTRY_IN:
                pid = int(deal.position_id)
                prev = entries.get(pid)
                if prev is None or int(deal.time) < int(prev.time):
                    entries[pid] = deal
        realized = 0.0
        moved_cash = 0.0
        carried_closed: list[tuple[int, str, float, float]] = []
        carried_open: list[tuple[int, str, float, float]] = []
        for deal in deals:
            deal_utc = int(deal.time) - off
            if deal_utc < day_start_utc or deal_utc > now + 60:
                continue
            cost = float(deal.profit) + float(deal.commission) + float(deal.swap) + float(getattr(deal, "fee", 0.0))
            if deal.type not in trade_types:
                moved_cash += cost
                continue
            realized += cost
            if deal.entry in (mt5.DEAL_ENTRY_OUT, mt5.DEAL_ENTRY_INOUT, mt5.DEAL_ENTRY_OUT_BY):
                entry = entries.get(int(deal.position_id))
                if entry is None:
                    opened = mt5.history_deals_get(position=deal.position_id) or ()
                    entry = next((item for item in opened if item.entry == mt5.DEAL_ENTRY_IN), None)
                if entry is not None and int(entry.time) - off < day_start_utc:
                    carried_closed.append((int(entry.type), deal.symbol, float(deal.volume), float(entry.price)))
        for pos in mt5.positions_get() or ():
            if int(pos.time) - off < day_start_utc:
                carried_open.append((int(pos.type), pos.symbol, float(pos.volume), float(pos.price_open)))

        def mark(carried: list[tuple[int, str, float, float]]) -> float:
            total = 0.0
            for kind, symbol, volume, opened_at in carried:
                price = self._price_at_midnight(symbol, day_start_utc)
                if price is None:
                    continue
                action = mt5.ORDER_TYPE_SELL if kind == mt5.DEAL_TYPE_SELL else mt5.ORDER_TYPE_BUY
                value = mt5.order_calc_profit(action, symbol, volume, opened_at, price)
                if value is not None:
                    total += float(value)
            return total

        at_closed = mark(carried_closed)
        at_open = mark(carried_open)
        return {
            "realized": realized,
            "moved_cash": moved_cash,
            "at_midnight": at_closed + at_open,
            "at_closed": at_closed,
        }

    def _compose(self, live: dict | None, parts: dict | None) -> dict:
        if not live or not live.get("connected"):
            return {"connected": False}
        account = dict(live)
        if not parts:
            account.update({
                "realized_today": None,
                "floating_at_start": None,
                "closed_at_midnight": None,
                "today": None,
                "today_pct": None,
                "start_equity": None,
                "moved_cash_today": None,
            })
            return account
        realized = float(parts["realized"])
        moved = float(parts["moved_cash"])
        at_midnight = float(parts["at_midnight"])
        today = realized
        start_equity = float(live["balance"]) - realized - moved + at_midnight
        account.update({
            "realized_today": round(realized, 2),
            "floating_at_start": round(at_midnight, 2),
            "closed_at_midnight": round(float(parts["at_closed"]), 2),
            "today": round(today, 2),
            "today_pct": round(100 * today / start_equity, 2) if start_equity > 0 else None,
            "start_equity": round(start_equity, 2),
            "moved_cash_today": round(moved, 2),
        })
        return account

    def _refresh_fast(self) -> None:
        with self._for_read():
            if not self.connected:
                book, live = self._empty_book(), {"connected": False}
            else:
                book, live = self._book_body(), self._live_body()
        self._store_fast(book, live)

    def _refresh_day(self, day_start: int) -> None:
        if day_start <= 0 or not self._day_lock.acquire(blocking=False):
            return
        try:
            with self._for_read():
                if not self.connected:
                    return
                parts = self._day_parts(day_start)
            with self._cache_lock:
                self._parts = parts
                self._parts_key = day_start
                self._day_at = time.time()
                self._day_due = False
        finally:
            self._day_lock.release()

    def desk(self, day_start: int) -> dict:
        """Positions and account from one cache read, so the page does not wait on the terminal."""
        if day_start > 0:
            self._note_day(day_start)
        book, live, parts = self._cached_desk(day_start)
        if book is None or live is None:
            self._refresh_fast()
            book, live, parts = self._cached_desk(day_start)
        return {"book": book or self._empty_book(), "account": self._compose(live, parts)}

    def account_summary(self, day_start_utc: int) -> dict:
        """Balance, equity, and closed-trade profit since `day_start_utc`. Floating profit is reported separately."""
        return self.desk(day_start_utc)["account"]

    def _pace(self) -> None:
        """Keep the latest price, positions, and balance warm so the page and an order are not waiting on each other."""
        while not self._tick_stop.is_set():
            started = time.monotonic()
            try:
                self._pace_once()
            except Exception:
                log.exception("mt5 pace failed")
            self._tick_stop.wait(max(0.0, 0.008 - (time.monotonic() - started)))

    def _pace_once(self) -> None:
        now = time.time()
        if not self.connected:
            if now - self._connect_try > 2 and not self._trade_waiting.is_set():
                self._connect_try = now
                self.connect()
            if not self.connected and self._book is None:
                self._store_fast(self._empty_book(), {"connected": False})
        if not self.connected or not self._offset_ready:
            return
        if self._trade_waiting.is_set():
            return
        if now - self._pushed_at > 0.015:
            self._poll_quote()
        if self._trade_waiting.is_set():
            return
        if now - self._fast_at > 0.1:
            self._refresh_fast()
        due = False
        day_key = None
        with self._cache_lock:
            due = self._day_due or (self._day_key is not None and now - self._day_at > 2)
            day_key = self._day_key
        if due and day_key and not self._trade_waiting.is_set():
            self._refresh_day(day_key)
        if now - self._offset_at > 3600 and not self._trade_waiting.is_set():
            self._refresh_offset()

    def _poll_quote(self) -> None:
        with self._for_read():
            if not self.connected:
                return
            tick = mt5.symbol_info_tick(self.symbol)
        if tick is None or tick.bid <= 0 or tick.ask <= 0:
            return
        self._publish({
            "symbol": self.symbol,
            "time_utc": int(tick.time) - self.server_offset,
            "time_msc_utc": int(tick.time_msc) - self.server_offset * 1000,
            "bid": float(tick.bid),
            "ask": float(tick.ask),
        })

    def tick_flow(self, window_s: int = 300, baseline_s: int = 3600) -> dict | None:
        """Buy vs sell pressure from price ticks. Each bid move up counts as a buy tick, each move down as a sell tick."""
        now = time.time()
        if not self.connected and not self.connect():
            return None
        with self._cache_lock:
            if self._flow is not None and now - self._flow_at < 4 and self._flow.get("window_s") == window_s:
                return self._flow
        with self._for_read():
            if not self.connected:
                return None
            end = int(time.time()) + self.server_offset + 5
            ticks = mt5.copy_ticks_range(self.symbol, _srv_dt(end - baseline_s - 5), _srv_dt(end), mt5.COPY_TICKS_ALL)
        if ticks is None or len(ticks) < 2:
            return None
        cut = (end - 5 - window_s) * 1000
        times = ticks["time_msc"]
        bids = ticks["bid"]
        recent = times >= cut
        moves = bids[1:] - bids[:-1]
        recent_moves = moves[recent[1:]]
        up = int((recent_moves > 0).sum())
        down = int((recent_moves < 0).sum())
        count = int(recent.sum())
        span_min = max(1.0, (int(times[-1]) - int(times[0])) / 60000)
        typical = len(ticks) / span_min
        per_min = count / (window_s / 60)
        recent_bids = bids[recent]
        moved = float(recent_bids[-1] - recent_bids[0]) if len(recent_bids) else 0.0
        result = {
            "window_s": window_s,
            "ticks": count,
            "up": up,
            "down": down,
            "buy_pct": round(100 * up / (up + down), 1) if up + down else 50.0,
            "per_min": round(per_min, 1),
            "typical_per_min": round(typical, 1),
            "activity": round(per_min / typical, 2) if typical else None,
            "moved": round(moved, 3),
        }
        with self._cache_lock:
            self._flow = result
            self._flow_at = time.time()
        return result

    def trade_history(self, from_utc: int) -> dict:
        """Closed positions whose exit is at or after `from_utc`. Read only."""
        empty = {
            "connected": False, "from": from_utc, "count": 0, "net": 0.0,
            "wins": 0, "losses": 0, "flat": 0, "best": None, "worst": None,
            "avg_win": None, "avg_loss": None, "truncated": False,             "trades": [],
        }
        if not self.connected and not self.connect():
            return empty
        with self._for_read():
            if not self.connected:
                return empty
            off = self.server_offset
            now = int(time.time())
            # Entries can sit before the window, so read a little further back and fetch the rest only when needed.
            deals = mt5.history_deals_get(_srv_dt(from_utc + off - 14 * 86400), _srv_dt(now + off + 120))
            if deals is None:
                log.warning("MT5 history read failed: %s", mt5.last_error())
                return empty
            open_ids = {int(p.ticket) for p in (mt5.positions_get() or ())}
            grouped = _deals_by_position(deals)
            for pid in [pid for pid, group in grouped.items() if not _entries(group)]:
                extra = mt5.history_deals_get(position=pid) or ()
                grouped[pid] = _deals_by_position(extra).get(pid, [])

        rows = []
        for pid, group in grouped.items():
            if pid in open_ids:
                continue
            ins = _entries(group)
            outs = _exits(group)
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
            if reason == "closed" and "gold app" in (last.comment or "").lower():
                reason = "closed here"
            opened = min(ins, key=lambda d: int(d.time))
            source, source_name = placed_by(getattr(opened, "reason", None), getattr(opened, "magic", None), opened.comment)
            rows.append({
                "position": pid,
                "symbol": opened.symbol,
                "side": "sell" if int(opened.type) == mt5.DEAL_TYPE_SELL else "buy",
                "volume": round(out_vol, 2),
                "open_price": round(sum(float(d.price) * float(d.volume) for d in ins) / in_vol, 5),
                "close_price": round(sum(float(d.price) * float(d.volume) for d in outs) / out_vol, 5),
                "open_utc": int(opened.time) - off,
                "close_utc": close_utc,
                "net": round(net, 2),
                "costs": round(costs, 2),
                "reason": reason,
                "closes": len(outs),
                "magic": int(getattr(opened, "magic", 0) or 0),
                "source": source,
                "source_name": source_name,
            })
        rows.sort(key=lambda r: r["close_utc"], reverse=True)
        nets = [r["net"] for r in rows]
        win_nets = [n for n in nets if n > 0.005]
        loss_nets = [n for n in nets if n < -0.005]
        cap = 1000
        return {
            "connected": True,
            "from": from_utc,
            "count": len(rows),
            "net": round(sum(nets), 2),
            "wins": len(win_nets),
            "losses": len(loss_nets),
            "flat": len(rows) - len(win_nets) - len(loss_nets),
            "best": round(max(win_nets), 2) if win_nets else None,
            "worst": round(min(loss_nets), 2) if loss_nets else None,
            "avg_win": round(sum(win_nets) / len(win_nets), 2) if win_nets else None,
            "avg_loss": round(sum(loss_nets) / len(loss_nets), 2) if loss_nets else None,
            "truncated": len(rows) > cap,
            "trades": rows[:cap],
        }

    def _serve_ticks(self) -> None:
        """Accept the line `symbol|time_msc|bid|ask` from the MetaTrader service."""
        # On Windows SO_REUSEADDR lets a second process bind the same port and take the ticks.
        # Exclusive use makes a second copy of the app fail to bind instead. Right after a restart the
        # old connections can still hold the port, so the bind is retried until it is free.
        exclusive = getattr(socket, "SO_EXCLUSIVEADDRUSE", None)
        warned = False
        while True:
            srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
            srv.setsockopt(socket.SOL_SOCKET, exclusive if exclusive is not None else socket.SO_REUSEADDR, 1)
            try:
                srv.bind(("127.0.0.1", TICK_PUSH_PORT))
                break
            except OSError as exc:
                srv.close()
                if not warned:
                    log.warning("Tick push port %s is in use, retrying every 5 s: %s", TICK_PUSH_PORT, exc)
                    warned = True
                if self._tick_stop.wait(5):
                    return
        srv.listen(2)
        srv.settimeout(1.0)
        log.info("Listening for MetaTrader ticks on 127.0.0.1:%s", TICK_PUSH_PORT)
        try:
            while not self._tick_stop.is_set():
                try:
                    conn, _ = srv.accept()
                except socket.timeout:
                    continue
                except OSError:
                    break
                self._read_push(conn)
        finally:
            srv.close()

    def _read_push(self, conn: socket.socket) -> None:
        try:
            conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        except OSError:
            pass
        conn.settimeout(1.0)
        buf = b""
        try:
            while not self._tick_stop.is_set():
                try:
                    chunk = conn.recv(4096)
                except socket.timeout:
                    continue
                except OSError:
                    break
                if not chunk:
                    break
                buf += chunk
                while b"\n" in buf:
                    line, buf = buf.split(b"\n", 1)
                    self._take_push(line.decode("utf-8", "replace").strip("\x00 ").strip())
        finally:
            conn.close()

    def _take_push(self, line: str) -> None:
        parts = line.split("|")
        if len(parts) != 4 or parts[0] != self.symbol:
            return
        try:
            msc = int(parts[1])
            bid = float(parts[2])
            ask = float(parts[3])
        except ValueError:
            return
        if bid <= 0 or ask <= 0:
            return
        self._publish({
            "symbol": self.symbol,
            "time_utc": int(msc / 1000) - self.server_offset,
            "time_msc_utc": msc - self.server_offset * 1000,
            "bid": bid,
            "ask": ask,
        })

    def _publish(self, tick: dict) -> None:
        """Wake the page only when the price or the second changes. Repeats still count as fresh."""
        with self._tick_cond:
            prev = self._pushed
            self._pushed_at = time.time()
            if prev and prev["bid"] == tick["bid"] and prev["ask"] == tick["ask"] and prev["time_utc"] == tick["time_utc"]:
                return
            self._pushed = tick
            self._tick_seq += 1
            self._tick_cond.notify_all()

    def wait_tick(self, seq: int, timeout: float) -> tuple[int, dict | None]:
        """Wait for a tick pushed by MetaTrader. Returns the latest one if it is still fresh."""
        with self._tick_cond:
            if self._tick_seq == seq:
                self._tick_cond.wait(timeout)
            fresh = self._pushed if self._pushed and time.time() - self._pushed_at < 2 else None
            return self._tick_seq, fresh

    def tick(self) -> dict | None:
        with self._tick_cond:
            if self._pushed and time.time() - self._pushed_at < 2:
                return dict(self._pushed)
        if not self.connected and not self.connect():
            return None
        with self._for_read():
            if not self.connected:
                return None
            t = mt5.symbol_info_tick(self.symbol)
        if t is None:
            return None
        tick = {
            "symbol": self.symbol,
            "time_utc": int(t.time) - self.server_offset,
            "time_msc_utc": int(t.time_msc) - self.server_offset * 1000,
            "bid": float(t.bid),
            "ask": float(t.ask),
        }
        self._publish(tick)
        return tick
