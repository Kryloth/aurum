import { useCallback, useEffect, useMemo, useState } from "react";
import {
  api, money, TF_SECONDS,
  type AccountBook, type AccountSummary, type CalendarEvent, type Headline, type Candle, type ChartEvent, type ChartSpan, type ClosedTrade, type Tick, type Timeframe,
} from "./api";
import { usePoll, useCandles, useEvents } from "./data";
import { reloadDesk, useDesk, useTick } from "./live";
import PriceChart from "./components/PriceChart";
import NewsPanel from "./components/NewsPanel";
import UpcomingPanel from "./components/UpcomingPanel";
import EventDetail from "./components/EventDetail";
import OutlookPanel from "./components/OutlookPanel";
import DigestPanel from "./components/DigestPanel";
import OrdersPanel from "./components/OrdersPanel";
import HistoryPanel from "./components/HistoryPanel";
import TopBar, { TIMEFRAMES, type Periods } from "./components/TopBar";
import { computeEmaPair } from "./components/chart/ema";

function localDateKey(d: Date) {
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${d.getFullYear()}-${m}-${day}`;
}

function periodBounds(now = Date.now()): Periods {
  const day = new Date(now);
  day.setHours(0, 0, 0, 0);
  const week = new Date(day);
  week.setDate(week.getDate() - ((week.getDay() + 6) % 7));
  return {
    dayStart: Math.floor(day.getTime() / 1000),
    weekStart: Math.floor(week.getTime() / 1000),
    todayKey: localDateKey(day),
    weekKey: `week:${Math.floor(week.getTime() / 1000)}`,
  };
}

function openAt(bars: Candle[], boundary: number) {
  return bars.find((b) => b.time >= boundary)?.open ?? null;
}

type Tab = "orders" | "history" | "outlook" | "summary" | "upcoming" | "news";
const TABS: { id: Tab; label: string }[] = [
  { id: "orders", label: "Orders" },
  { id: "history", label: "History" },
  { id: "outlook", label: "Outlook" },
  { id: "summary", label: "Daily summary" },
  { id: "upcoming", label: "Coming up" },
  { id: "news", label: "All news" },
];

function dayStats(candles: Candle[], span: ChartSpan, tf: Timeframe, tick: Tick | null) {
  const step = TF_SECONDS[tf];
  const until = Math.min(span.end, Date.now() / 1000);
  const liveBar = tick ? Math.floor(tick.time_utc / step) * step : -1;
  let open = 0;
  let close = 0;
  let high = -Infinity;
  let low = Infinity;
  let rangeSum = 0;
  let n = 0;
  for (const c of candles) {
    if (c.time >= until || c.time + step <= span.start) continue;
    const price = tick && c.time === liveBar ? tick.bid : null;
    const barHigh = price === null ? c.high : Math.max(c.high, price);
    const barLow = price === null ? c.low : Math.min(c.low, price);
    const barClose = price ?? c.close;
    if (n === 0) open = c.open;
    close = barClose;
    high = Math.max(high, barHigh);
    low = Math.min(low, barLow);
    rangeSum += barHigh - barLow;
    n += 1;
  }
  if (!n || open === 0) return null;
  const change = close - open;
  return { open, close, high, low, change, changePct: (change / open) * 100, avg: rangeSum / n, range: high - low, n };
}

const WARN_S = 15 * 60;

function NewsWarn({ events, onOpen }: { events: CalendarEvent[]; onOpen: (e: CalendarEvent) => void }) {
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now() / 1000), 1000);
    return () => clearInterval(id);
  }, []);
  const soon = events
    .filter((e) => e.importance >= 3 && e.time_utc - now > 0 && e.time_utc - now <= WARN_S)
    .sort((a, b) => a.time_utc - b.time_utc || b.importance - a.importance);
  if (!soon.length) return null;
  const when = soon[0].time_utc;
  const byName = new Map<string, CalendarEvent>();
  for (const e of soon) {
    if (e.time_utc !== when) break;
    const key = e.plain_name || e.name;
    if (!byName.has(key)) byName.set(key, e);
  }
  const names = [...byName.values()];
  const lead = names[0];
  const extra = names.length - 1;
  const moves = names.map((e) => e.history?.typical_move_1h).filter((n): n is number => n != null);
  const typical = moves.length ? Math.max(...moves) : null;
  const wait = when - now;
  const mins = Math.floor(wait / 60);
  const secs = Math.floor(wait % 60).toString().padStart(2, "0");
  const left = mins > 0 ? `${mins}m ${secs}s` : `${secs}s`;
  return (
    <button type="button" className="news-warn" onClick={() => onOpen(lead)}>
      <span className="when">in {left}</span>
      <span>
        <b>{lead.plain_name || lead.name}</b>
        {extra > 0 ? ` and ${extra} more` : ""}
        {typical != null ? ` · usually about $${Math.round(typical)} in the hour after` : ""}
      </span>
    </button>
  );
}

function DayReadout({ span, candles, tf, onClose }: {
  span: ChartSpan; candles: Candle[]; tf: Timeframe; onClose: () => void;
}) {
  const tick = useTick();
  const stats = dayStats(candles, span, tf, tick);
  const tfLabel = TIMEFRAMES.find((t) => t.tf === tf)?.label ?? tf;
  const up = stats ? stats.change >= 0 : span.up;
  return (
    <aside className={`day-card ${up ? "up" : "down"}`}>
      <header>
        <b>{span.label}</b>
        <button type="button" onClick={onClose} title="Clear the shading">×</button>
      </header>
      {!stats && <p className="muted">Loading candles…</p>}
      {stats && (
        <>
          <div className={`day-card-move ${up ? "up" : "down"}`}>
            {up ? "+" : "-"}{money(Math.abs(stats.change))}
            <small> ({up ? "+" : ""}{stats.changePct.toFixed(2)}%)</small>
          </div>
          <dl>
            <div><dt>Start price</dt><dd>{money(stats.open)}</dd></div>
            <div><dt>{span.today ? "Price now" : "End price"}</dt><dd>{money(stats.close)}</dd></div>
            <div><dt>Avg {tfLabel} candle move</dt><dd title="Average distance from each candle's low to its high">{money(stats.avg)}</dd></div>
            <div><dt>High to low</dt><dd>{money(stats.range)}</dd></div>
          </dl>
          <p className="muted">High {money(stats.high)} · low {money(stats.low)} · {stats.n} candle{stats.n === 1 ? "" : "s"}</p>
        </>
      )}
    </aside>
  );
}

/** The orders tab follows every tick for live profit, without making the rest of the page do so. */
function LiveOrders(props: {
  book: AccountBook | null; acct: AccountSummary | null; selected: number | null;
  onSelect: (ticket: number) => void; onPlaced: () => void;
}) {
  const tick = useTick();
  return <OrdersPanel {...props} tick={tick} />;
}

const NO_HEADLINES: Headline[] = [];
const NO_EVENTS: CalendarEvent[] = [];
const NO_CANDLES: Candle[] = [];
const SLOW_MS = 300_000;
const MINUTE_MS = 60_000;
const STATUS_MS = 15_000;

function readFlag(key: string, fallback: boolean): boolean {
  try {
    const raw = localStorage.getItem(key);
    if (raw === "1") return true;
    if (raw === "0") return false;
  } catch { /* ignore storage errors */ }
  return fallback;
}

export default function App() {
  const [tf, setTf] = useState<Timeframe>("M15");
  const [showEma, setShowEma] = useState(() => readFlag("gold-mcp:ema", true));
  const [showM15Ema, setShowM15Ema] = useState(() => readFlag("gold-mcp:ema-m15", false));
  const [selected, setSelected] = useState<number[]>([]);
  const [visibleRange, setVisibleRange] = useState<{ from: number; to: number } | null>(null);
  const [focus, setFocus] = useState<{ time: number; nonce: number } | null>(null);
  const [span, setSpan] = useState<ChartSpan | null>(null);
  const [tab, setTab] = useState<Tab>("outlook");
  const [refreshKey, setRefreshKey] = useState(0);
  const [orderId, setOrderId] = useState<number | null>(null);
  const [closedTrade, setClosedTrade] = useState<ClosedTrade | null>(null);

  const { candles, error, loadOlder, ensureRange } = useCandles(tf);
  const m15Candles = usePoll(() => api.candles("M15", { limit: 300 }), MINUTE_MS) ?? NO_CANDLES;
  const freshTf = usePoll(
    () => (tf === "M15" ? Promise.resolve(null) : api.candles(tf, { limit: 150 }).then((bars) => ({ tf, bars }))),
    MINUTE_MS,
    [tf],
  );
  const events = useEvents(candles.length ? candles[0].time : null);
  const headlines = usePoll(() => api.headlines(0, Math.floor(Date.now() / 1000) + 3600, 2000), SLOW_MS) ?? NO_HEADLINES;
  const upcoming = usePoll(() => api.upcoming(168, 2), MINUTE_MS) ?? NO_EVENTS;
  const snapshot = usePoll(api.snapshot, MINUTE_MS);
  const outlook4h = usePoll(() => api.outlook(4), MINUTE_MS);
  const mcp = usePoll(() => api.status().then((s) => s.mcp).catch(() => null), STATUS_MS);
  const anchors = usePoll(async () => {
    const { dayStart, weekStart } = periodBounds();
    const bars = await api.candles("H1", { from: weekStart, limit: 400 });
    const todayOpen = openAt(bars, dayStart);
    const weekOpen = openAt(bars, weekStart);
    if (todayOpen == null || weekOpen == null) throw new Error("no anchor bars yet");
    return { todayOpen, weekOpen };
  }, MINUTE_MS);
  const yday = usePoll(async () => {
    const { dayStart } = periodBounds();
    const bars = await api.candles("H1", { from: dayStart - 86400, to: dayStart - 1, limit: 48 });
    const inDay = bars.filter((b) => b.time < dayStart);
    if (!inDay.length) throw new Error("no bars for yesterday");
    return { high: Math.max(...inDay.map((b) => b.high)), low: Math.min(...inDay.map((b) => b.low)) };
  }, MINUTE_MS);

  // Outlook and daily summary reload on this beat.
  useEffect(() => {
    const id = setInterval(() => setRefreshKey((k) => k + 1), SLOW_MS);
    return () => clearInterval(id);
  }, []);

  useEffect(() => {
    if (span) ensureRange(span.start, span.end);
  }, [span, candles, ensureRange]);

  useEffect(() => {
    if (!closedTrade) return;
    const step = TF_SECONDS[tf];
    ensureRange(closedTrade.open_utc - step * 8, closedTrade.close_utc + step * 8);
  }, [closedTrade, tf, candles, ensureRange]);

  const periods = periodBounds();
  const { book, acct } = useDesk(periods.dayStart);


  const onBarClick = useCallback((barTime: number) => {
    const step = TF_SECONDS[tf];
    const hits = events
      .filter((e) => e.importance >= 2 && e.time_utc >= barTime && e.time_utc < barTime + step)
      .sort((a, b) => b.importance - a.importance);
    if (hits.length) setSelected(hits.map((e) => e.value_id));
  }, [events, tf]);

  const focusTime = useCallback((t: number) => setFocus({ time: t, nonce: Date.now() }), []);
  const onVisibleRangeChange = useCallback((from: number, to: number) => setVisibleRange({ from, to }), []);
  const selectEvent = useCallback((e: ChartEvent) => {
    const bundle = events
      .filter((item) => item.importance >= 2 && item.time_utc === e.time_utc)
      .sort((a, b) => b.importance - a.importance);
    setSelected((bundle.length ? bundle : [e]).map((item) => item.value_id));
  }, [events]);
  const highlightBar = useMemo(() => {
    const event = events.find((item) => item.value_id === selected[0]);
    if (!event) return null;
    const step = TF_SECONDS[tf];
    return Math.floor(event.time_utc / step) * step;
  }, [events, selected, tf]);
  const selectEventId = useCallback((id: number) => {
    const event = events.find((item) => item.value_id === id);
    if (event) selectEvent(event);
    else setSelected([id]);
  }, [events, selectEvent]);
  const pickSpan = useCallback((next: ChartSpan) => setSpan((cur) => (cur?.key === next.key ? null : next)), []);
  const clearSpan = useCallback(() => setSpan(null), []);
  const clearSelected = useCallback(() => setSelected([]), []);
  const showOrders = useCallback(() => setTab("orders"), []);
  const showOutlook = useCallback(() => setTab("outlook"), []);
  const pickOrder = useCallback((ticket: number) => {
    setClosedTrade(null);
    setOrderId((cur) => (cur === ticket ? null : ticket));
  }, []);
  const pickClosed = useCallback((trade: ClosedTrade | null) => {
    setOrderId(null);
    setClosedTrade(trade);
  }, []);

  const toggleEma = useCallback(() => {
    setShowEma((cur) => {
      const next = !cur;
      try { localStorage.setItem("gold-mcp:ema", next ? "1" : "0"); } catch { /* ignore */ }
      return next;
    });
  }, []);
  const toggleM15Ema = useCallback(() => {
    setShowM15Ema((cur) => {
      const next = !cur;
      try { localStorage.setItem("gold-mcp:ema-m15", next ? "1" : "0"); } catch { /* ignore */ }
      return next;
    });
  }, []);
  const chartEma = useMemo(() => {
    const src = tf === "M15" ? m15Candles : freshTf?.tf === tf && freshTf.bars.length ? freshTf.bars : candles;
    return src.length ? computeEmaPair(src) : null;
  }, [tf, m15Candles, freshTf, candles]);
  const m15Ema = useMemo(() => (m15Candles.length ? computeEmaPair(m15Candles) : null), [m15Candles]);

  const spanOpen = !span || !anchors ? null
    : span.key === periods.todayKey ? anchors.todayOpen
    : span.key === periods.weekKey ? anchors.weekOpen
    : null;

  const chartTrades = useMemo(
    () => (book?.connected ? [...book.positions, ...book.orders].filter((t) => t.symbol === book.symbol) : []),
    [book],
  );
  const orderCount = (book?.positions.length ?? 0) + (book?.orders.length ?? 0);
  const orderFocus = chartTrades.find((t) => t.ticket === orderId) ?? null;

  return (
    <div className="app">
      <TopBar
        tf={tf}
        onTf={setTf}
        snapshot={snapshot}
        outlook={outlook4h}
        anchors={anchors}
        periods={periods}
        spanKey={span?.key ?? null}
        onPickSpan={pickSpan}
        mcp={mcp}
        book={book}
        acct={acct}
        showEma={showEma}
        showM15Ema={showM15Ema}
        onToggleEma={toggleEma}
        onToggleM15Ema={toggleM15Ema}
        chartEma={chartEma}
        m15Ema={m15Ema}
        onShowOrders={showOrders}
        onShowOutlook={showOutlook}
      />
      {error && <div className="error">Can't reach the backend ({error}). Is the API running on port 8000?</div>}
      <main>
        <div className="left">
          <div className="chart-wrap">
            <PriceChart
              tf={tf}
              candles={candles}
              events={events}
              focus={focus}
              span={span}
              spanOpen={spanOpen}
              highlight={highlightBar}
              yday={yday}
              trades={chartTrades}
              orderFocus={orderFocus}
              closedFocus={closedTrade}
              showEma={showEma}
              showM15Ema={showM15Ema}
              m15Candles={m15Candles}
              onBarClick={onBarClick}
              onVisibleRangeChange={onVisibleRangeChange}
              onNeedOlder={loadOlder}
            />
            <NewsWarn events={upcoming} onOpen={selectEvent} />
            {span && <DayReadout span={span} candles={candles} tf={tf} onClose={clearSpan} />}
          </div>
          <EventDetail valueIds={selected} onClose={clearSelected} />
        </div>
        <aside className="right">
          <nav className="tabs">
            {TABS.map((t) => (
              <button key={t.id} className={t.id === tab ? "active" : ""} onClick={() => setTab(t.id)}>
                {t.id === "orders" && orderCount > 0 ? `Orders ${orderCount}` : t.label}
              </button>
            ))}
          </nav>
          <div className="tab-body">
            {tab === "orders" && (
              <LiveOrders book={book} acct={acct} selected={orderId} onSelect={pickOrder} onPlaced={reloadDesk} />
            )}
            {tab === "history" && (
              <HistoryPanel dayStart={periods.dayStart} selected={closedTrade?.position ?? null} onPick={pickClosed} />
            )}
            {tab === "outlook" && <OutlookPanel onFocusTime={focusTime} refreshKey={refreshKey} />}
            {tab === "summary" && (
              <DigestPanel activeDay={span?.key ?? null} activeIds={selected} onFocusTime={focusTime} onSelectDay={setSpan} onSelectRelease={selectEventId} refreshKey={refreshKey} />
            )}
            {tab === "upcoming" && <UpcomingPanel events={upcoming} onSelect={selectEvent} />}
            {tab === "news" && (
              <NewsPanel events={events} headlines={headlines} visibleRange={visibleRange} onSelectEvent={selectEvent} onFocusTime={focusTime} />
            )}
          </div>
        </aside>
      </main>
    </div>
  );
}
