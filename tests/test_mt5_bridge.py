"""What the bridge does when the broker refuses a stop.

Run from the repo root:  python -m unittest discover -s tests
A fake MetaTrader5 module stands in for the terminal, so nothing here can trade.
"""
import importlib.util
import sys
import types
import unittest
from pathlib import Path
from types import SimpleNamespace as NS

DONE, INVALID_STOPS = 10009, 10016
SLTP, DEAL = 6, 1


def fake_mt5():
    m = types.ModuleType("MetaTrader5")
    for i, name in enumerate("M1 M5 M15 M30 H1 H4 D1".split()):
        setattr(m, f"TIMEFRAME_{name}", i)
    m.TRADE_RETCODE_DONE, m.TRADE_RETCODE_PLACED, m.TRADE_RETCODE_DONE_PARTIAL = DONE, 10008, 10010
    m.TRADE_RETCODE_REQUOTE, m.TRADE_RETCODE_PRICE_CHANGED, m.TRADE_RETCODE_PRICE_OFF = 10004, 10020, 10021
    m.TRADE_RETCODE_INVALID_STOPS, m.TRADE_RETCODE_TIMEOUT, m.TRADE_RETCODE_CONNECTION = INVALID_STOPS, 10012, 10031
    m.ORDER_TYPE_BUY, m.ORDER_TYPE_SELL = 0, 1
    m.POSITION_TYPE_BUY, m.POSITION_TYPE_SELL = 0, 1
    m.TRADE_ACTION_DEAL, m.TRADE_ACTION_SLTP, m.TRADE_ACTION_REMOVE = DEAL, SLTP, 8
    m.ORDER_FILLING_FOK, m.ORDER_FILLING_IOC, m.ORDER_FILLING_RETURN, m.ORDER_TIME_GTC = 0, 1, 2, 0
    return m


mt5 = fake_mt5()
sys.modules["MetaTrader5"] = mt5
_spec = importlib.util.spec_from_file_location(
    "mt5_bridge", Path(__file__).resolve().parents[1] / "assets" / "mt5_bridge.py")
bridge = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(bridge)


class Broker:
    """A scripted terminal: decides how each kind of request is answered and records them all."""

    def __init__(self, *, refuse_stops_on_entry=False, refuse_sltp=False, fill_price=2650.2, close_fails=False):
        self.sent = []
        self.refuse_stops_on_entry = refuse_stops_on_entry
        self.refuse_sltp = refuse_sltp
        self.fill_price = fill_price
        self.close_fails = close_fails
        self.open_volume = 0.0
        info = NS(volume_step=0.01, volume_min=0.01, volume_max=100, trade_tick_size=0.001, point=0.001,
                  digits=3, trade_stops_level=0, filling_mode=1)
        mt5.terminal_info = lambda: NS(trade_allowed=True)
        mt5.symbol_info = lambda s: info
        mt5.symbol_info_tick = lambda s: NS(bid=2650.0, ask=2650.2)
        mt5.order_calc_profit = lambda a, s, v, e, lvl: (lvl - e) * v * 100 * (1 if a == 0 else -1)
        mt5.history_deals_get = lambda **k: ()
        mt5.last_error = lambda: (1, "ok")
        mt5.orders_get = lambda **k: ()
        mt5.positions_get = self.positions_get
        mt5.order_send = self.order_send

    def positions_get(self, ticket=None):
        if self.open_volume > 0:
            return (NS(ticket=777, symbol="XAUUSD247", type=mt5.POSITION_TYPE_BUY, volume=self.open_volume),)
        return ()

    def order_send(self, req):
        self.sent.append(dict(req))
        if req["action"] == SLTP:
            return NS(retcode=INVALID_STOPS, comment="Invalid stops") if self.refuse_sltp else NS(retcode=DONE, comment="done")
        if req.get("position"):  # a close
            if self.close_fails:
                return NS(retcode=10019, comment="No money")
            self.open_volume -= req["volume"]
            return NS(retcode=DONE, price=2650.0, volume=req["volume"], comment="done")
        if self.refuse_stops_on_entry and (req["sl"] or req["tp"]):
            return NS(retcode=INVALID_STOPS, comment="Invalid stops")
        self.open_volume += req["volume"]
        return NS(retcode=DONE, price=self.fill_price, volume=req["volume"], position=777, order=777, deal=0, comment="done")

    def kinds(self):
        return ["sltp" if r["action"] == SLTP else "close" if r.get("position") else "open" for r in self.sent]


def place(**kw):
    b = bridge.Bridge("XAUUSD247")
    b.connected = True
    return b._place_one("buy", 0.05, kw.get("profit"), kw.get("loss", 35.0))


class RefusedStopTests(unittest.TestCase):
    def test_a_fill_whose_stop_is_refused_is_closed_at_once(self):
        broker = Broker(refuse_stops_on_entry=True, refuse_sltp=True)
        with self.assertRaisesRegex(RuntimeError, "refused the stop.*closed at once"):
            place()
        self.assertEqual(broker.kinds(), ["open", "open", "sltp", "close"])
        self.assertAlmostEqual(broker.sent[-1]["volume"], 0.05)
        self.assertAlmostEqual(broker.open_volume, 0.0)

    def test_the_close_takes_only_this_fill_on_a_netting_position(self):
        broker = Broker(refuse_stops_on_entry=True, refuse_sltp=True)
        broker.open_volume = 0.30  # earlier trades already in the same net position
        with self.assertRaises(RuntimeError):
            place()
        self.assertAlmostEqual(broker.sent[-1]["volume"], 0.05)
        self.assertAlmostEqual(broker.open_volume, 0.30)

    def test_when_the_close_fails_the_error_says_to_close_it_by_hand(self):
        Broker(refuse_stops_on_entry=True, refuse_sltp=True, close_fails=True)
        with self.assertRaisesRegex(RuntimeError, r"NO stop.*Close #777 in MetaTrader 5 now"):
            place()

    def test_a_stop_refused_with_the_order_but_accepted_after_stays_open(self):
        broker = Broker(refuse_stops_on_entry=True, refuse_sltp=False)
        done = place()
        self.assertEqual(broker.kinds(), ["open", "open", "sltp"])
        self.assertGreater(done["sl"], 0)
        self.assertIsNone(done["warning"])

    def test_a_slipped_fill_keeps_the_stop_it_was_sent_with(self):
        # The stop went out with the order, so the position has one even if moving it fails.
        broker = Broker(refuse_sltp=True, fill_price=2650.9)
        done = place()
        self.assertNotIn("close", broker.kinds())
        self.assertAlmostEqual(done["sl"], broker.sent[0]["sl"])
        self.assertIn("Stop: ", done["warning"])

    def test_without_a_stop_requested_nothing_is_closed(self):
        broker = Broker(refuse_stops_on_entry=True, refuse_sltp=True)
        done = place(profit=20.0, loss=None)
        self.assertNotIn("close", broker.kinds())
        self.assertEqual(done["sl"], 0.0)
        self.assertIn("target", done["warning"])


class ModifyTests(unittest.TestCase):
    """`modify_sltp`: moving a position's stop or target (the chart's dragged lines)."""

    def modify(self, retcode, comment):
        broker = Broker()
        broker.open_volume = 0.05
        mt5.positions_get = lambda ticket=None: (NS(ticket=777, symbol="XAUUSD247", sl=2640.0, tp=2660.0),)
        mt5.order_send = lambda req: (broker.sent.append(dict(req)), NS(retcode=retcode, comment=comment))[1]
        b = bridge.Bridge("XAUUSD247")
        b.ensure_connected = lambda symbol=None: True
        return broker, b.cmd_modify_sltp({"ticket": 777, "tp": 2660.0})

    def test_no_changes_is_success_not_a_failure(self):
        # MetaTrader 5 answers 10025 "No changes" when the levels are already where asked.
        broker, done = self.modify(10025, "No changes")
        self.assertEqual(done, {"ticket": 777, "sl": 2640.0, "tp": 2660.0})
        self.assertEqual(len(broker.sent), 1)

    def test_a_refusal_is_still_an_error(self):
        with self.assertRaisesRegex(RuntimeError, "Invalid stops"):
            self.modify(INVALID_STOPS, "Invalid stops")


class RatesTests(unittest.TestCase):
    """The `rates` command: what the chart's history is built from."""

    START = 1_796_800_000 // 60 * 60  # 2026-12-09, a minute boundary

    def bridge(self, *, connected=True, rates=None, offset=7200):
        b = bridge.Bridge("XAUUSD247")
        b.server_offset = offset
        b.ensure_connected = lambda symbol=None: connected
        self.asked = []

        def copy_rates_range(symbol, tf, start, end):
            self.asked.append((symbol, tf, start, end))
            return rates

        mt5.copy_rates_range = copy_rates_range
        mt5.last_error = lambda: (-10004, "No IPC connection")
        return b

    def rates(self, b, start, end, tf="M1"):
        return b.cmd_rates({"tf": tf, "start_utc": start, "end_utc": end})

    def test_a_terminal_that_is_not_connected_is_an_error_not_an_empty_history(self):
        b = self.bridge(connected=False)
        with self.assertRaisesRegex(RuntimeError, "not connected"):
            self.rates(b, self.START, self.START + 3600)
        self.assertEqual(self.asked, [])

    def test_a_failed_copy_is_an_error_with_the_terminal_reason(self):
        b = self.bridge(rates=None)
        with self.assertRaisesRegex(RuntimeError, "No IPC connection"):
            self.rates(b, self.START, self.START + 3600)

    def test_no_bars_from_a_connected_terminal_is_an_empty_answer(self):
        b = self.bridge(rates=[])
        self.assertEqual(self.rates(b, self.START, self.START + 3600),
                         {"connected": True, "symbol": "XAUUSD247", "rows": []})

    def test_bars_come_back_in_utc_with_the_symbol_they_belong_to(self):
        bar = {"time": self.START + 7200, "open": 1.0, "high": 2.0, "low": 0.5, "close": 1.5,
               "tick_volume": 9, "spread": 14}
        b = self.bridge(rates=[bar])
        got = self.rates(b, self.START, self.START + 60)
        self.assertEqual(got["symbol"], "XAUUSD247")
        self.assertEqual(got["rows"], [[self.START, 1.0, 2.0, 0.5, 1.5, 9, 14]])
        # The window was shifted to server time.
        self.assertEqual(self.asked[0][2].timestamp(), self.START + 7200)

    def test_a_window_wider_than_the_limit_is_refused_before_reaching_the_terminal(self):
        b = self.bridge(rates=[])
        limit = bridge.MAX_RATES_BARS
        self.rates(b, self.START, self.START + (limit - 1) * 3600, tf="H1")  # exactly the limit
        with self.assertRaisesRegex(RuntimeError, "too wide"):
            self.rates(b, self.START, self.START + limit * 3600, tf="H1")
        with self.assertRaisesRegex(RuntimeError, "start_utc and end_utc"):
            b.cmd_rates({"tf": "M1", "count": 500})
        self.assertEqual(len(self.asked), 1)

    def test_a_2000_bar_chunk_is_served_well_under_100_ms(self):
        try:
            import numpy as np
        except ImportError:
            self.skipTest("numpy not installed")
        # The structured array MetaTrader5 returns.
        dtype = [("time", "<i8"), ("open", "<f8"), ("high", "<f8"), ("low", "<f8"), ("close", "<f8"),
                 ("tick_volume", "<u8"), ("spread", "<i4"), ("real_volume", "<u8")]
        n = 2000
        arr = np.zeros(n, dtype=dtype)
        arr["time"] = self.START + 60 * np.arange(n)
        arr["open"] = arr["high"] = arr["low"] = arr["close"] = 4211.123
        b = self.bridge(rates=arr)
        import json, time as clock
        t0 = clock.perf_counter()
        line = json.dumps({"id": 1, "ok": True, "data": self.rates(b, self.START, self.START + (n - 1) * 60)},
                          separators=(",", ":"))
        took_ms = (clock.perf_counter() - t0) * 1000
        self.assertIn("4211.123", line)
        self.assertLess(took_ms, 100.0)


if __name__ == "__main__":
    unittest.main()
