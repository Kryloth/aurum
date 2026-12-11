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


class Row(dict):
    """A position as MetaTrader5 returns it: fields by attribute and by `_asdict()`."""

    __getattr__ = dict.__getitem__

    def _asdict(self):
        return dict(self)


class DeskDayTests(unittest.TestCase):
    """The day parts of `desk`: what the account was worth at midnight (B1.8d)."""

    MIDNIGHT_CLOSE = 3700.0

    def setUp(self):
        import time as clock
        self.day_start = int(clock.time()) - 3600  # local midnight an hour ago
        d = self.day_start
        for name, value in dict(ORDER_TYPE_BUY_LIMIT=2, ORDER_TYPE_SELL_LIMIT=3, ORDER_TYPE_BUY_STOP=4,
                                ORDER_TYPE_SELL_STOP=5, DEAL_TYPE_BUY=0, DEAL_TYPE_SELL=1, DEAL_TYPE_BALANCE=2,
                                DEAL_ENTRY_IN=0, DEAL_ENTRY_OUT=1, DEAL_ENTRY_INOUT=2, DEAL_ENTRY_OUT_BY=3).items():
            setattr(mt5, name, value)

        def pos(ticket, side, volume, price, opened):
            return Row(ticket=ticket, symbol="XAUUSD247", type=side, volume=volume, price_open=price, sl=0.0,
                       tp=0.0, profit=0.0, swap=0.0, time=opened, reason=0, magic=0, comment="")

        def deal(pid, side, entry, volume, price, at, profit=0.0, commission=-0.35):
            return NS(position_id=pid, type=side, entry=entry, volume=volume, price=price, time=at, profit=profit,
                      commission=commission, swap=0.0, fee=0.0, symbol="XAUUSD247")

        # 1: a buy carried over midnight, still open. 3: a buy opened today, still open.
        self.positions = (pos(1, 0, 0.10, 3690.0, d - 7200), pos(3, 0, 0.05, 3705.0, d + 900))
        # 2: a sell carried over midnight and closed today for +$20 (less $0.35 commission each way).
        # 4: a deposit of $500 today. 1 and 3 have their entry deals too.
        self.deals = [deal(1, 0, 0, 0.10, 3690.0, d - 7200), deal(2, 1, 0, 0.05, 3710.0, d - 3600),
                      deal(2, 0, 1, 0.05, 3706.0, d + 600, profit=20.0), deal(3, 0, 0, 0.05, 3705.0, d + 900),
                      NS(position_id=0, type=2, entry=0, volume=0.0, price=0.0, time=d + 1200, profit=500.0,
                         commission=0.0, swap=0.0, fee=0.0, symbol="")]
        self.closes = {"XAUUSD247": [{"close": self.MIDNIGHT_CLOSE}], "EURUSD": [{"close": 1.08}]}
        mt5.terminal_info = lambda: NS(trade_allowed=True)
        mt5.account_info = lambda: NS(login=1, server="Demo", currency="USD", trade_allowed=True, balance=10_000.0,
                                      equity=10_120.0, profit=120.0, margin_free=9_000.0, margin=1_120.0,
                                      margin_level=903.6, margin_so_call=100.0, margin_so_so=50.0)
        mt5.positions_get = lambda **k: self.positions
        mt5.orders_get = lambda **k: ()
        mt5.history_deals_get = lambda *a, **k: [x for x in self.deals if k.get("position") in (None, x.position_id)]
        mt5.copy_rates_from = lambda symbol, tf, when, count: (self.closes or {}).get(symbol)
        mt5.symbol_info = lambda s: NS(point=0.01, trade_contract_size=100.0, digits=2, trade_tick_size=0.01,
                                       volume_step=0.01, volume_min=0.01, volume_max=100.0, trade_stops_level=0)
        mt5.symbol_info_tick = lambda s: NS(bid=3773.46, ask=3773.6, time=int(clock.time()))
        mt5.order_calc_profit = lambda a, s, v, e, lvl: (lvl - e) * v * 100 * (1 if a == 0 else -1)
        self.b = bridge.Bridge("XAUUSD247")
        self.b.server_offset = 0
        self.b.ensure_connected = lambda symbol=None: True

    def account(self):
        return self.b.cmd_desk({"day_start_utc": self.day_start})["account"]

    def test_carried_positions_are_marked_to_the_close_before_midnight(self):
        a = self.account()
        # Realized, MT5's deals made today: position 2's close 20.00 - 0.35, and position 3's
        # opening commission -0.35 (its entry yesterday stays in yesterday): 19.30. Moved: +500.
        self.assertEqual((a["realized_today"], a["moved_cash_today"]), (19.3, 500.0))
        # At the 3,700.00 close before midnight: the open buy (3700 - 3690) x 0.10 x 100 = +100.00,
        # the sell closed today (3710 - 3700) x 0.05 x 100 = +50.00; the buy opened today does not count.
        self.assertEqual(a["floating_at_start"], 150.0)
        # 10,000 - 19.30 - 500 + 150 = 9,630.70, and today 19.30 / 9,630.70 = 0.20%.
        self.assertEqual(a["start_equity"], 9630.7)
        self.assertEqual(a["today_pct"], 0.2)
        # Unchanged: the balance at the start of the day.
        self.assertEqual(a["start_balance"], 9480.7)
        # The fake account reports no stop-out mode: unknown, not guessed.
        self.assertIsNone(a["stop_mode_pct"])

    def test_a_failed_history_read_is_reported_not_summed_as_zero(self):
        # MT5 answers None when the history call fails. That is no day result, and the Iron
        # Guard must not read it as $0.00 (it locked twice on a false $0.00, 2026-12-10 and -11).
        self.assertTrue(self.account()["realized_known"])
        mt5.history_deals_get = lambda *a, **k: None
        self.assertFalse(self.account()["realized_known"])

    def test_a_failing_midnight_read_never_stops_the_days_result(self):
        # The day result feeds the Iron Guard; the midnight figure is only shown. A terminal call
        # that raises inside the midnight work leaves that figure unknown and the desk whole.
        def boom(*a, **k):
            raise RuntimeError("terminal hiccup")
        mt5.copy_rates_from = boom
        a = self.account()
        self.assertEqual(a["realized_today"], 19.3)
        self.assertIsNone(a["floating_at_start"])
        # The lookup of an entry older than the week read raising: the same.
        self.deals[1] = NS(**{**vars(self.deals[1]), "time": self.day_start - 10 * 86400})
        mt5.history_deals_get = lambda *a, **k: boom() if "position" in k else [
            x for x in self.deals if x.time >= self.day_start - 7 * 86400]
        a = self.account()
        # Today's deals are the same whatever happened to the old entry: 19.30.
        self.assertEqual(a["realized_today"], 19.3)
        self.assertIsNone(a["floating_at_start"])

    # The day's result, which the Iron Guard reads, is exactly MT5's (Mulla, 2026-12-10: "pull the
    # history from MT5, check for yesterday and just sum it all up"): every trade deal made today.

    def test_a_part_closed_yesterday_stays_out_of_today(self):
        # Mulla's example: a buy of 0.10 opened yesterday ($0.70 commission), half closed yesterday
        # for +$100, the rest closed today for -$80 ($0.35 commission). Today's deal: -80.35.
        d = self.day_start
        self.positions = ()
        self.deals = [
            NS(position_id=7, type=0, entry=0, volume=0.10, price=3700.0, time=d - 20_000, profit=0.0,
               commission=-0.70, swap=0.0, fee=0.0, symbol="XAUUSD247"),
            NS(position_id=7, type=1, entry=1, volume=0.05, price=3720.0, time=d - 10_000, profit=100.0,
               commission=-0.35, swap=0.0, fee=0.0, symbol="XAUUSD247"),
            NS(position_id=7, type=1, entry=1, volume=0.05, price=3684.0, time=d + 600, profit=-80.0,
               commission=-0.35, swap=0.0, fee=0.0, symbol="XAUUSD247"),
        ]
        a = self.account()
        self.assertEqual(a["realized_today"], -80.35)
        self.assertEqual((a["closed_count_today"], a["losses_today"], a["wins_today"]), (1, 1, 0))
        self.assertEqual(a["last_loss_utc"], d + 600)

    def test_a_netting_reversal_counts_its_loss_today(self):
        # A netting account: a buy from yesterday reversed today by one deal that closes it for
        # -$500 ($1.40 commission), then the new sell closed later ($1.40 commission).
        d = self.day_start
        self.positions = ()
        self.deals = [
            NS(position_id=9, type=0, entry=0, volume=1.0, price=3700.0, time=d - 3_000, profit=0.0,
               commission=-1.40, swap=0.0, fee=0.0, symbol="XAUUSD247"),
            NS(position_id=9, type=1, entry=2, volume=2.0, price=3695.0, time=d + 600, profit=-500.0,
               commission=-1.40, swap=0.0, fee=0.0, symbol="XAUUSD247"),
            NS(position_id=9, type=0, entry=1, volume=1.0, price=3695.0, time=d + 1_200, profit=0.0,
               commission=-1.40, swap=0.0, fee=0.0, symbol="XAUUSD247"),
        ]
        a = self.account()
        # Today's deals: -500 - 1.40 and -1.40 = -502.80; two closing deals, both losses.
        self.assertEqual(a["realized_today"], -502.8)
        self.assertEqual((a["closed_count_today"], a["losses_today"], a["consecutive_losses"]), (2, 2, 2))

    def test_a_close_exactly_at_midnight_is_today_and_a_second_before_is_not(self):
        d = self.day_start
        self.positions = ()
        self.deals = [
            NS(position_id=4, type=1, entry=1, volume=0.05, price=3700.0, time=d - 1, profit=-30.0,
               commission=0.0, swap=0.0, fee=0.0, symbol="XAUUSD247"),
            NS(position_id=5, type=1, entry=1, volume=0.05, price=3700.0, time=d, profit=12.0,
               commission=0.0, swap=-0.5, fee=0.0, symbol="XAUUSD247"),
        ]
        a = self.account()
        # Only the second, with its swap: 12.00 - 0.50.
        self.assertEqual(a["realized_today"], 11.5)
        self.assertEqual(a["closed_count_today"], 1)

    def test_the_broker_stop_out_mode_is_reported(self):
        for mode, pct in ((0, True), (1, False)):
            info = mt5.account_info()
            mt5.account_info = lambda info=info, mode=mode: NS(**{**vars(info), "margin_so_mode": mode})
            self.assertIs(self.account()["stop_mode_pct"], pct)

    def test_an_entry_older_than_the_week_read_is_looked_up_by_position(self):
        # Position 2's entry deal falls outside the 7-day window the desk reads.
        old = self.deals[1]
        self.deals[1] = NS(**{**vars(old), "time": self.day_start - 10 * 86400})
        window = lambda *a, **k: [x for x in self.deals if "position" in k and x.position_id == k["position"]
                                  or "position" not in k and x.time >= self.day_start - 7 * 86400]
        mt5.history_deals_get = window
        self.assertEqual(self.account()["floating_at_start"], 150.0)

    def test_without_a_close_before_midnight_the_day_parts_are_unknown(self):
        self.closes = None
        a = self.account()
        self.assertIsNone(a["floating_at_start"])
        self.assertIsNone(a["start_equity"])
        # The percent falls back to the balance at the start of the day: 19.30 / 9,480.70.
        self.assertEqual(a["today_pct"], 0.2)

    def test_nothing_carried_means_nothing_at_midnight(self):
        self.positions = (self.positions[1],)
        self.deals = [x for x in self.deals if x.position_id not in (1, 2)]
        a = self.account()
        self.assertEqual(a["floating_at_start"], 0.0)
        # Nothing carried. Today's only trade deal is position 3's opening commission (-0.35), so
        # midnight was 10,000 + 0.35 - 500 (today's deposit) = 9,500.35.
        self.assertEqual(a["start_equity"], 9_500.35)

    # Review of 1fc0797.

    def test_each_carried_symbol_is_marked_to_its_own_close(self):
        # A EURUSD buy of 0.10 at 1.07 held over midnight, at that symbol's 1.08 close and its own
        # 100,000 contract: (1.08 - 1.07) x 0.10 x 100,000 = 100, so 150 + 100 = 250.
        contract = {"XAUUSD247": 100, "EURUSD": 100_000}
        mt5.order_calc_profit = lambda a, s, v, e, lvl: (lvl - e) * v * contract[s] * (1 if a == 0 else -1)
        eur = Row(ticket=5, symbol="EURUSD", type=0, volume=0.10, price_open=1.07, sl=0.0, tp=0.0, profit=0.0,
                  swap=0.0, time=self.day_start - 600, reason=0, magic=0, comment="")
        self.positions = self.positions + (eur,)
        self.assertEqual(self.account()["floating_at_start"], 250.0)

    def test_a_part_closed_before_midnight_was_not_held_at_midnight(self):
        # Position 2 sold 0.05; 0.02 of it closed before midnight, 0.03 today. Only 0.03 was held
        # at midnight: (3710 - 3700) x 0.03 x 100 = 30, so 100 + 30 = 130.
        d = self.day_start
        self.deals[2] = NS(**{**vars(self.deals[2]), "volume": 0.03})
        self.deals.append(NS(position_id=2, type=0, entry=1, volume=0.02, price=3712.0, time=d - 1800, profit=0.0,
                             commission=0.0, swap=0.0, fee=0.0, symbol="XAUUSD247"))
        self.assertEqual(self.account()["floating_at_start"], 130.0)

    def test_a_carried_position_whose_entry_cannot_be_read_makes_the_figure_unknown(self):
        # Position 2's entry is older than the week read and the lookup by position fails.
        self.deals[1] = NS(**{**vars(self.deals[1]), "time": self.day_start - 10 * 86400})
        mt5.history_deals_get = lambda *a, **k: None if "position" in k else [
            x for x in self.deals if x.time >= self.day_start - 7 * 86400]
        a = self.account()
        self.assertIsNone(a["floating_at_start"])
        self.assertIsNone(a["start_equity"])

    def test_the_percent_is_against_the_value_at_midnight(self):
        # A $1,000 account: midnight value 1,000 - 19.30 - 500 + 150 = 630.70, today 19.30 / 630.70 =
        # 3.06% (against the 480.70 start balance it would be 4.01%).
        mt5.account_info = lambda: NS(login=1, server="Demo", currency="USD", trade_allowed=True, balance=1_000.0,
                                      equity=1_120.0, profit=120.0, margin_free=900.0, margin=220.0,
                                      margin_level=509.1, margin_so_call=100.0, margin_so_so=50.0)
        a = self.account()
        self.assertEqual((a["start_equity"], a["today_pct"]), (630.7, 3.06))


if __name__ == "__main__":
    unittest.main()
