import { CandlestickSeries, ColorType, HistogramSeries, type IChartApi, type IPriceLine, type ISeriesApi, type ISeriesMarkersPluginApi, LineSeries, LineStyle, type Logical, type SeriesMarker, type Time, type UTCTimestamp, createChart, createSeriesMarkers } from "lightweight-charts";
import { memo, useEffect, useRef } from "react";
import { type AccountTrade, type Candle, type ChartEvent, type ChartSpan, type ClosedTrade, IMPORTANCE_COLOR, TF_SECONDS, type Tick, type Timeframe } from "../api";
import { tickSource } from "../live";
import { DayShade } from "./chart/dayShade";
import { computeEmaPair, type EmaPair, liveEmaRead, projectHigherEma, stepEma } from "./chart/ema";
import { NewsHighlight } from "./chart/highlight";
import { type Column, type DropLine, FLOOR_PX, FUTURE_LABEL_COLOR, FUTURE_MAX_BARS, FUTURE_SPAN_S, type FutureColumn, GROUND_PX, LABEL_COLOR, NewsDropLines, type NewsLabel, SCALE_BOTTOM, SCALE_TOP, SUBFLOOR_PX, type Stack, dueLabel, futurePoints, shortName, stackOf } from "./chart/news";
import { OrderZone, POTENTIAL_COLOR, moveProfit, potentialPrices, signedMoney, tradeTitle } from "./chart/orderZone";
import { SessionShade } from "./chart/sessions";
import { SpikeNote, explainMove } from "./chart/spike";
import { crosshairTime, lowerBound, tickMark } from "./chart/time";
import { fitDay, hourMove, logicalOf } from "./chart/waves";

interface Props {
  tf: Timeframe;
  candles: Candle[];
  events: ChartEvent[];
  focus: { time: number; nonce: number } | null;
  span: ChartSpan | null;
  /** For Today and This week: the opening price the top bar's change is measured from. The shading colour follows the same sum. */
  spanOpen: number | null;
  highlight: number | null;
  yday: { high: number; low: number } | null;
  trades: AccountTrade[];
  orderFocus: AccountTrade | null;
  closedFocus: ClosedTrade | null;
  showEma: boolean;
  showM15Ema: boolean;
  m15Candles: Candle[];
  onBarClick: (barTime: number) => void;
  onVisibleRangeChange: (from: number, to: number) => void;
  onNeedOlder: () => void;
}

function PriceChart({ tf, candles, events, focus, span, spanOpen, highlight, yday, trades, orderFocus, closedFocus, showEma, showM15Ema, m15Candles, onBarClick, onVisibleRangeChange, onNeedOlder }: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<IChartApi | null>(null);
  const candleRef = useRef<ISeriesApi<"Candlestick"> | null>(null);
  const volumeRef = useRef<ISeriesApi<"Histogram"> | null>(null);
  const futureRef = useRef<ISeriesApi<"Line"> | null>(null);
  const ema20Ref = useRef<ISeriesApi<"Line"> | null>(null);
  const ema50Ref = useRef<ISeriesApi<"Line"> | null>(null);
  const m15Ema20Ref = useRef<ISeriesApi<"Line"> | null>(null);
  const m15Ema50Ref = useRef<ISeriesApi<"Line"> | null>(null);
  const emaStateRef = useRef<{ time: number; prev20: number | null; prev50: number | null; cur20: number | null; cur50: number | null } | null>(null);
  const m15EmaBaseRef = useRef<EmaPair | null>(null);
  const showEmaRef = useRef(showEma);
  showEmaRef.current = showEma;
  const showM15EmaRef = useRef(showM15Ema);
  showM15EmaRef.current = showM15Ema;
  const markersRef = useRef<ISeriesMarkersPluginApi<Time> | null>(null);
  const futureMarkersRef = useRef<ISeriesMarkersPluginApi<Time> | null>(null);
  const dropsRef = useRef<NewsDropLines | null>(null);
  const sessionRef = useRef<SessionShade | null>(null);
  const spikeRef = useRef<SpikeNote | null>(null);
  const shadeRef = useRef<DayShade | null>(null);
  const orderZoneRef = useRef<OrderZone | null>(null);
  const highlightRef = useRef<NewsHighlight | null>(null);
  const highlightTimeRef = useRef<number | null>(null);
  const zoomedNews = useRef("");
  const zoomedClose = useRef("");
  const fittedSpan = useRef("");
  const columnsRef = useRef<Column[]>([]);
  const futureColumnsRef = useRef<FutureColumn[]>([]);
  const hadCandlesRef = useRef(false);
  const candlesRef = useRef<Candle[]>([]);
  const layoutRef = useRef<() => void>(() => {});
  const lastBarRef = useRef<Candle | null>(null);
  const orderLinesRef = useRef<Map<string, IPriceLine>>(new Map());
  const syncLinesRef = useRef<() => void>(() => {});
  const askLineRef = useRef<IPriceLine | null>(null);
  // Candles the chart has actually drawn, including bars that formed after the page loaded.
  const plottedRef = useRef<Candle[]>([]);
  const plottedTfRef = useRef<Timeframe>(tf);
  const upcomingTimesRef = useRef<Set<number>>(new Set());
  // Future-series times that carry a real value. Markers on a whitespace slot throw and blank the chart.
  const futureValuedRef = useRef<Set<number>>(new Set());
  const eventsRef = useRef(events);
  eventsRef.current = events;
  const tfRef = useRef(tf);
  tfRef.current = tf;
  const refreshSpikeRef = useRef(() => {});
  refreshSpikeRef.current = () => {
    spikeRef.current?.setSpike(explainMove(plottedRef.current, TF_SECONDS[tfRef.current], eventsRef.current));
  };
  const callbacks = useRef({ onBarClick, onVisibleRangeChange, onNeedOlder });
  callbacks.current = { onBarClick, onVisibleRangeChange, onNeedOlder };

  useEffect(() => {
    const el = containerRef.current!;
    const chart = createChart(el, {
      autoSize: true,
      layout: { background: { type: ColorType.Solid, color: "#0f1115" }, textColor: "#c9ced6", attributionLogo: false },
      grid: { vertLines: { color: "#1c2028" }, horzLines: { color: "#1c2028" } },
      rightPriceScale: { borderColor: "#2a2f3a" },
      timeScale: { borderColor: "#2a2f3a", timeVisible: true, secondsVisible: false, rightOffset: 8, tickMarkFormatter: tickMark },
      localization: { timeFormatter: crosshairTime },
      crosshair: { mode: 0 },
    });
    const candleSeries = chart.addSeries(CandlestickSeries, {
      upColor: "#22c55e", downColor: "#ef4444", borderVisible: false, wickUpColor: "#22c55e", wickDownColor: "#ef4444",
      priceFormat: { type: "price", precision: 2, minMove: 0.01 },
    });
    candleSeries.priceScale().applyOptions({ scaleMargins: { top: SCALE_TOP, bottom: SCALE_BOTTOM } });
    const volumeSeries = chart.addSeries(HistogramSeries, { priceScaleId: "vol", priceFormat: { type: "volume" }, color: "#334155" });
    chart.priceScale("vol").applyOptions({ scaleMargins: { top: 0.85, bottom: 0 } });
    const sessions = new SessionShade();
    candleSeries.attachPrimitive(sessions);
    sessionRef.current = sessions;
    const spike = new SpikeNote();
    candleSeries.attachPrimitive(spike);
    spikeRef.current = spike;
    const orderZone = new OrderZone();
    candleSeries.attachPrimitive(orderZone);
    orderZoneRef.current = orderZone;
    const shade = new DayShade();
    candleSeries.attachPrimitive(shade);
    shadeRef.current = shade;
    const highlightMark = new NewsHighlight();
    candleSeries.attachPrimitive(highlightMark);
    highlightRef.current = highlightMark;
    const drops = new NewsDropLines();
    candleSeries.attachPrimitive(drops);
    dropsRef.current = drops;
    markersRef.current = createSeriesMarkers(candleSeries, []);
    // Whitespace-only series: extends the time axis past the last candle so scheduled news has a slot.
    // Markers skip whitespace, so release slots carry a dummy value kept out of autoscale.
    const futureSeries = chart.addSeries(LineSeries, {
      lineVisible: false, pointMarkersVisible: false, crosshairMarkerVisible: false,
      lastValueVisible: false, priceLineVisible: false, autoscaleInfoProvider: () => null,
    });
    futureMarkersRef.current = createSeriesMarkers(futureSeries, []);
    futureRef.current = futureSeries;
    const emaOpts = {
      crosshairMarkerVisible: false,
      lastValueVisible: false,
      priceLineVisible: false,
      autoscaleInfoProvider: () => null,
    };
    ema20Ref.current = chart.addSeries(LineSeries, { ...emaOpts, color: "#38bdf8", lineWidth: 2, lineStyle: LineStyle.Solid });
    ema50Ref.current = chart.addSeries(LineSeries, { ...emaOpts, color: "#f59e0b", lineWidth: 2, lineStyle: LineStyle.Solid });
    m15Ema20Ref.current = chart.addSeries(LineSeries, { ...emaOpts, color: "rgba(56, 189, 248, 0.7)", lineWidth: 1, lineStyle: LineStyle.Dashed });
    m15Ema50Ref.current = chart.addSeries(LineSeries, { ...emaOpts, color: "rgba(245, 158, 11, 0.7)", lineWidth: 1, lineStyle: LineStyle.Dashed });

    chart.subscribeClick((param) => {
      const id = param.hoveredObjectId;
      if (typeof id === "string" && id.startsWith("spike:")) {
        const bar = Number(id.slice(6));
        if (Number.isFinite(bar)) callbacks.current.onBarClick(bar);
        return;
      }
      if (param.time !== undefined) callbacks.current.onBarClick(param.time as number);
    });
    let frame = 0;
    chart.timeScale().subscribeVisibleLogicalRangeChange((range) => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        layoutRef.current();
        syncLinesRef.current();
      });
      const vr = chart.timeScale().getVisibleRange();
      if (vr) callbacks.current.onVisibleRangeChange(vr.from as number, vr.to as number);
      if (range && range.from < 20) callbacks.current.onNeedOlder();
    });

    chartRef.current = chart;
    candleRef.current = candleSeries;
    volumeRef.current = volumeSeries;
    return () => {
      cancelAnimationFrame(frame);
      chart.remove();
      chartRef.current = null;
      candleRef.current = null;
      volumeRef.current = null;
      futureRef.current = null;
      ema20Ref.current = null;
      ema50Ref.current = null;
      m15Ema20Ref.current = null;
      m15Ema50Ref.current = null;
      markersRef.current = null;
      futureMarkersRef.current = null;
      dropsRef.current = null;
      sessionRef.current = null;
      spikeRef.current = null;
      shadeRef.current = null;
      orderZoneRef.current = null;
      highlightRef.current = null;
      orderLinesRef.current.clear();
    };
  }, []);

  useEffect(() => {
    const series = candleRef.current;
    if (!series || !yday) return;
    const high = series.createPriceLine({
      price: yday.high, color: "#fca5a5", lineWidth: 1, lineStyle: LineStyle.Dashed,
      axisLabelVisible: true, title: "Yday high",
    });
    const low = series.createPriceLine({
      price: yday.low, color: "#86efac", lineWidth: 1, lineStyle: LineStyle.Dashed,
      axisLabelVisible: true, title: "Yday low",
    });
    return () => {
      series.removePriceLine(high);
      series.removePriceLine(low);
    };
  }, [yday]);

  syncLinesRef.current = () => {
    const series = candleRef.current;
    const chart = chartRef.current;
    if (!series) return;
    const wanted = new Map<string, { price: number; color: string; lineStyle: LineStyle; title: string }>();
    const tpCount = new Map<string, number>();
    const slCount = new Map<string, number>();
    for (const t of trades) {
      const sell = t.side.startsWith("sell");
      wanted.set(`e:${t.kind}:${t.ticket}`, {
        price: t.price,
        color: sell ? "#fb7185" : "#4ade80",
        lineStyle: t.kind === "order" ? LineStyle.Dashed : LineStyle.Solid,
        title: tradeTitle(t.side, t.volume, t.profit),
      });
      if (t.tp > 0) {
        const key = t.tp.toFixed(3);
        tpCount.set(key, (tpCount.get(key) ?? 0) + 1);
      }
      if (t.sl > 0) {
        const key = t.sl.toFixed(3);
        slCount.set(key, (slCount.get(key) ?? 0) + 1);
      }
    }
    const tpPotential = new Map<string, number>();
    for (const t of trades) {
      if (t.tp <= 0 || t.potential == null) continue;
      const key = t.tp.toFixed(3);
      tpPotential.set(key, (tpPotential.get(key) ?? 0) + t.potential);
    }
    for (const [price, n] of tpCount) {
      const gain = tpPotential.get(price);
      const name = n > 1 ? `TP ×${n}` : "TP";
      wanted.set(`tp:${price}`, {
        price: Number(price), color: "#7dd3fc", lineStyle: LineStyle.Dotted,
        title: gain == null ? name : `${name} ${signedMoney(gain)}`,
      });
    }
    for (const [price, n] of slCount) {
      wanted.set(`sl:${price}`, { price: Number(price), color: "#fdba74", lineStyle: LineStyle.Dotted, title: n > 1 ? `SL ×${n}` : "SL" });
    }
    if (orderFocus && !closedFocus && chart) {
      const height = chart.paneSize(0).height;
      const top = height > 0 ? series.coordinateToPrice(0) : null;
      const bottom = height > 0 ? series.coordinateToPrice(height) : null;
      if (top != null && bottom != null) {
        const sell = orderFocus.side.startsWith("sell");
        const taken = [...wanted.values()].map((o) => o.price);
        for (const price of potentialPrices(orderFocus.price, sell, Math.min(top, bottom), Math.max(top, bottom))) {
          if (taken.some((q) => Math.abs(q - price) < 0.05)) continue;
          wanted.set(`pot:${price.toFixed(2)}`, {
            price,
            color: POTENTIAL_COLOR,
            lineStyle: LineStyle.Dotted,
            title: signedMoney(moveProfit(orderFocus, orderFocus.price, price)),
          });
        }
      }
    }
    if (closedFocus) {
      const sell = closedFocus.side.startsWith("sell");
      wanted.set("hx:open", {
        price: closedFocus.open_price,
        color: sell ? "#fb7185" : "#4ade80",
        lineStyle: LineStyle.Solid,
        title: tradeTitle(closedFocus.side, closedFocus.volume, null),
      });
      wanted.set("hx:close", {
        price: closedFocus.close_price,
        color: closedFocus.net >= 0 ? "#4ade80" : "#fb7185",
        lineStyle: LineStyle.Dashed,
        title: `Closed ${signedMoney(closedFocus.net)}`,
      });
    }
    const lines = orderLinesRef.current;
    for (const key of [...lines.keys()]) {
      if (wanted.has(key)) continue;
      series.removePriceLine(lines.get(key)!);
      lines.delete(key);
    }
    for (const [key, opt] of wanted) {
      const focusedEntry = orderFocus != null && key === `e:${orderFocus.kind}:${orderFocus.ticket}`;
      const focusedTp = orderFocus != null && orderFocus.tp > 0 && key === `tp:${orderFocus.tp.toFixed(3)}`;
      const focused = key.startsWith("hx:") || focusedEntry || focusedTp;
      const gain = focusedTp
        ? orderFocus.potential ?? moveProfit(orderFocus, orderFocus.price, orderFocus.tp)
        : null;
      const options = {
        ...opt,
        ...(focusedTp ? { color: POTENTIAL_COLOR, title: `TP ${signedMoney(gain ?? 0)}` } : {}),
        lineWidth: (focused ? 2 : 1) as 1 | 2,
        axisLabelVisible: true,
      };
      const existing = lines.get(key);
      if (existing) existing.applyOptions(options);
      else lines.set(key, series.createPriceLine(options));
    }
  };

  useEffect(() => {
    syncLinesRef.current();
  }, [trades, orderFocus, closedFocus]);

  useEffect(() => {
    const saved = candles[candles.length - 1];
    const formed = lastBarRef.current;
    const last = formed && (!saved || formed.time >= saved.time) ? formed : saved;
    const shown: AccountTrade | null = closedFocus
      ? {
          ticket: closedFocus.position,
          symbol: closedFocus.symbol,
          side: closedFocus.side,
          kind: "position",
          volume: closedFocus.volume,
          price: closedFocus.open_price,
          sl: 0,
          tp: 0,
          profit: closedFocus.net,
          potential: closedFocus.net,
          swap: 0,
          time_utc: closedFocus.open_utc,
          comment: "",
        }
      : orderFocus;
    orderZoneRef.current?.setTrade(
      shown,
      candles.map((c) => c.time),
      TF_SECONDS[tf],
      last ? { time: last.time, price: last.close } : null,
      closedFocus ? { endTime: closedFocus.close_utc, endPrice: closedFocus.close_price, amount: closedFocus.net } : null,
    );
  }, [orderFocus, closedFocus, candles, tf]);

  useEffect(() => {
    const chart = chartRef.current;
    if (!closedFocus) {
      zoomedClose.current = "";
      return;
    }
    if (!chart || !candles.length) return;
    const id = `${tf}:${closedFocus.position}:${closedFocus.open_utc}`;
    if (zoomedClose.current === id) return;
    const step = TF_SECONDS[tf];
    const openBar = Math.floor(closedFocus.open_utc / step) * step;
    const closeBar = Math.floor(closedFocus.close_utc / step) * step;
    if (candles[0].time > openBar || candles[candles.length - 1].time < closeBar) return;
    zoomedClose.current = id;
    const span = Math.max(step * 12, closeBar - openBar);
    const pad = Math.max(step * 6, span * 0.2);
    chart.timeScale().setVisibleRange({
      from: (openBar - pad) as UTCTimestamp,
      to: (closeBar + pad) as UTCTimestamp,
    });
  }, [closedFocus, candles, tf]);

  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || !candleRef.current || !volumeRef.current || !futureRef.current) return;
    const step = TF_SECONDS[tf];
    const merged = candles.slice();
    // Keep any live-formed bars for this timeframe that arrived since the last DB sync so scrolling back never drops them.
    const dbLast = merged.length ? merged[merged.length - 1].time : -1;
    if (dbLast >= 0 && plottedTfRef.current === tf) {
      for (const liveBar of plottedRef.current) {
        if (liveBar.time > dbLast) merged.push(liveBar);
      }
    }
    plottedTfRef.current = tf;
    const plotted = merged.map((c) => ({ time: c.time as UTCTimestamp, open: c.open, high: c.high, low: c.low, close: c.close }));
    // The bar still forming opens where the previous one closed, so the two stay joined.
    const forming = Math.floor(Date.now() / 1000 / step) * step;
    if (plotted.length >= 2 && plotted[plotted.length - 1].time >= forming) {
      const prevClose = plotted[plotted.length - 2].close;
      const lastBar = plotted[plotted.length - 1];
      lastBar.high = Math.max(lastBar.high, prevClose);
      lastBar.low = Math.min(lastBar.low, prevClose);
      lastBar.open = prevClose;
    }
    // Drop dots before the series is replaced. A dot left on a whitespace slot crashes the chart.
    markersRef.current?.setMarkers([]);
    futureMarkersRef.current?.setMarkers([]);
    candleRef.current.setData(plotted);
    volumeRef.current.setData(
      merged.map((c, i) => ({ time: c.time as UTCTimestamp, value: c.tick_volume, color: plotted[i].close >= plotted[i].open ? "#14532d" : "#7f1d1d" })),
    );
    const tail = plotted.length ? plotted[plotted.length - 1] : null;
    lastBarRef.current = tail && merged.length ? { ...merged[merged.length - 1], open: tail.open, high: tail.high, low: tail.low, close: tail.close } : null;
    plottedRef.current = plotted.map((c, i) => ({
      time: c.time as number, open: c.open, high: c.high, low: c.low, close: c.close,
      tick_volume: merged[i]?.tick_volume ?? 0,
    }));

    const last = tail ? tail.time : 0;
    const slots = tail ? futurePoints(last, step, upcomingTimesRef.current, tail.close) : [];
    futureValuedRef.current = new Set(slots.flatMap((p) => (p.value == null ? [] : [p.time as number])));
    futureRef.current.setData(slots);

    // The future slots push the axis' right edge out, so a fresh load must re-anchor on the last candle.
    if (candles.length && !hadCandlesRef.current) {
      const end = candles.length - 1;
      chart.timeScale().setVisibleLogicalRange({ from: end - 140, to: end + 30 });
    }
    hadCandlesRef.current = candles.length > 0;
    sessionRef.current?.setTimes(plotted.map((c) => c.time as number), step);
    refreshSpikeRef.current();
  }, [candles, tf]);

  useEffect(() => {
    const e20 = ema20Ref.current;
    const e50 = ema50Ref.current;
    if (!e20 || !e50) return;
    if (!showEma || !candles.length) {
      e20.setData([]);
      e50.setData([]);
      emaStateRef.current = null;
      return;
    }
    const source = plottedRef.current.length >= candles.length ? plottedRef.current : candles;
    const pair = computeEmaPair(source);
    e20.setData(pair.ema20);
    e50.setData(pair.ema50);
    emaStateRef.current = {
      time: pair.lastTime,
      prev20: pair.prev20,
      prev50: pair.prev50,
      cur20: pair.last20,
      cur50: pair.last50,
    };
  }, [candles, tf, showEma]);

  useEffect(() => {
    const m20 = m15Ema20Ref.current;
    const m50 = m15Ema50Ref.current;
    if (!m20 || !m50) return;
    const lowerTf = tf === "M1" || tf === "M5";
    if (!showM15Ema || !lowerTf || !candles.length || !m15Candles.length) {
      m20.setData([]);
      m50.setData([]);
      m15EmaBaseRef.current = null;
      return;
    }
    const source = plottedRef.current.length >= candles.length ? plottedRef.current : candles;
    const proj = projectHigherEma(source, m15Candles, TF_SECONDS.M15);
    m20.setData(proj.ema20);
    m50.setData(proj.ema50);
    m15EmaBaseRef.current = proj.base;
  }, [candles, m15Candles, tf, showM15Ema]);

  layoutRef.current = () => {
    const chart = chartRef.current;
    const data = candlesRef.current;
    if (!chart || !markersRef.current || !data.length) return;
    const range = chart.timeScale().getVisibleLogicalRange();
    const drawn = plottedRef.current.length >= data.length ? plottedRef.current : data;
    const from = Math.max(0, Math.floor(range?.from ?? 0));
    const to = Math.min(data.length - 1, Math.ceil(range?.to ?? data.length - 1));
    const drawnTo = Math.min(drawn.length - 1, Math.ceil(range?.to ?? drawn.length - 1));
    // Scrolled fully into the future: keep the ground floor where the latest candles left it.
    const hiFrom = from > drawnTo ? Math.max(0, drawn.length - 100) : from;
    const hiTo = from > drawnTo ? drawn.length - 1 : drawnTo;

    let hi = -Infinity;
    let lo = Infinity;
    for (let j = hiFrom; j <= hiTo; j++) {
      hi = Math.max(hi, drawn[j].high);
      lo = Math.min(lo, drawn[j].low);
    }
    const plotHeight = chart.paneSize(0).height * (1 - SCALE_TOP - SCALE_BOTTOM);
    const perPx = plotHeight > 0 && hi > lo ? (hi - lo) / plotHeight : 0.1;
    const ground = hi + GROUND_PX * perPx;

    const drops: DropLine[] = [];
    const labels: NewsLabel[] = [];
    const place = (time: UTCTimestamp, { shown, total }: Stack, future: boolean) =>
      shown.map((e, i): SeriesMarker<Time> => {
        const price = ground + (shown.length - 1 - i) * FLOOR_PX * perPx;
        if (i === 0 && e.importance >= 3) {
          const more = total > 1 ? ` +${total - 1}` : "";
          labels.push({
            time,
            price: price + SUBFLOOR_PX * perPx,
            text: future ? `${shortName(e)}${more} · ${dueLabel(e.time_utc)}` : `${shortName(e)}${more}`,
            color: future ? FUTURE_LABEL_COLOR : LABEL_COLOR,
          });
        }
        return {
          time,
          position: "atPriceMiddle",
          price,
          shape: "circle",
          color: IMPORTANCE_COLOR[e.importance] ?? "#9ca3af",
          size: e.importance >= 3 ? 1 : 0.8,
        };
      });

    const markers: SeriesMarker<Time>[] = [];
    for (const col of columnsRef.current) {
      const time = data[col.idx].time as UTCTimestamp;
      markers.push(...place(time, col, false));
      if (col.idx < from || col.idx > to) continue;
      const live = lastBarRef.current;
      const candle = live && live.time === data[col.idx].time ? live : data[col.idx];
      drops.push({ time, top: ground, bottom: candle.high });
    }

    const future: SeriesMarker<Time>[] = [];
    for (const col of futureColumnsRef.current) {
      if (!futureValuedRef.current.has(col.time)) continue;
      const time = col.time as UTCTimestamp;
      future.push(...place(time, col, true));
      drops.push({ time, top: ground, bottom: null });
    }

    markersRef.current.setMarkers(markers);
    futureMarkersRef.current?.setMarkers(future);
    const latest = Math.max(data[data.length - 1].time, lastBarRef.current?.time ?? 0);
    const next = (latest + TF_SECONDS[tf]) as UTCTimestamp;
    // Crowded names are dropped in this order: the nearest upcoming release wins, then the most recent past one.
    const rank = (t: number) => (t > latest ? t - latest : latest - t + FUTURE_SPAN_S * 10);
    labels.sort((a, b) => rank(a.time) - rank(b.time));
    dropsRef.current?.setOverlay(drops, labels, next);

    const picked = highlightTimeRef.current;
    if (picked == null) {
      highlightRef.current?.setMark(null);
    } else {
      const times = data.map((c) => c.time);
      const i = lowerBound(times, picked);
      const found = i < times.length && times[i] === picked ? data[i] : null;
      const live = lastBarRef.current;
      const candle = found && live && live.time === found.time ? live : found;
      const dots = [...markers, ...future].flatMap((m) => (m.time === picked && m.price != null ? [m.price] : []));
      const seriesBars = plottedRef.current.length >= data.length ? plottedRef.current : data;
      const move = hourMove(seriesBars, picked, TF_SECONDS[tf]);
      highlightRef.current?.setMark(dots.length || candle || move ? {
        time: picked as UTCTimestamp, candle, dots, move, times: seriesBars.map((c) => c.time), step: TF_SECONDS[tf],
      } : null);
    }
  };

  useEffect(() => {
    candlesRef.current = candles;
    if (!candles.length) return;
    const step = TF_SECONDS[tf];
    const times = candles.map((c) => c.time);
    const last = times[times.length - 1];
    const horizon = last + Math.min(FUTURE_MAX_BARS, Math.ceil(FUTURE_SPAN_S / step)) * step;

    const columns = new Map<number, ChartEvent[]>();
    const upcoming = new Map<number, ChartEvent[]>();
    for (const e of events) {
      if (e.importance < 2) continue;
      const bar = Math.floor(e.time_utc / step) * step;
      if (bar < times[0] || bar > horizon) continue;
      if (bar > last) {
        upcoming.set(bar, [...(upcoming.get(bar) ?? []), e]);
        continue;
      }
      const idx = lowerBound(times, bar);
      columns.set(idx, [...(columns.get(idx) ?? []), e]);
    }

    columnsRef.current = [...columns.entries()]
      .sort((a, b) => a[0] - b[0])
      .map(([idx, evs]) => ({ idx, ...stackOf(evs) }));
    futureColumnsRef.current = [...upcoming.entries()]
      .sort((a, b) => a[0] - b[0])
      .map(([time, evs]) => ({ time, ...stackOf(evs) }));
    const close = candles[candles.length - 1].close;
    upcomingTimesRef.current = new Set(upcoming.keys());
    // Start after the live bar when it has already moved past the last saved candle, so no empty minute sits between them.
    const liveTime = lastBarRef.current?.time ?? last;
    const from = Math.max(last, liveTime);
    const slots = futurePoints(from, step, upcomingTimesRef.current, close);
    futureValuedRef.current = new Set(slots.flatMap((p) => (p.value == null ? [] : [p.time as number])));
    futureMarkersRef.current?.setMarkers([]);
    futureRef.current?.setData(slots);
    requestAnimationFrame(() => layoutRef.current());
    refreshSpikeRef.current();
  }, [events, candles, tf]);

  // Called for every tick (at most once a frame). Updates the forming candle, the ask line and today's shading in place.
  const onTickRef = useRef<(tick: Tick) => void>(() => {});
  onTickRef.current = (tick) => {
    applyShadeRef.current();
    const series = candleRef.current;
    if (series) {
      if (askLineRef.current) askLineRef.current.applyOptions({ price: tick.ask });
      else {
        askLineRef.current = series.createPriceLine({
          price: tick.ask, color: "#34d399", lineWidth: 1, lineStyle: LineStyle.Dotted,
          axisLabelVisible: true, title: "Buy (ask)",
        });
      }
    }
    const bar = lastBarRef.current;
    if (!bar || !candleRef.current) return;
    const step = TF_SECONDS[tf];
    const barTime = Math.floor(tick.time_utc / step) * step;
    const price = tick.bid;
    if (barTime < bar.time) return;
    const next =
      barTime === bar.time
        ? { ...bar, high: Math.max(bar.high, price), low: Math.min(bar.low, price), close: price }
        : { time: barTime, open: bar.close, high: Math.max(bar.close, price), low: Math.min(bar.close, price), close: price, tick_volume: 0 };
    lastBarRef.current = next;
    const drawn = plottedRef.current;
    if (drawn.length && next.time === drawn[drawn.length - 1].time) drawn[drawn.length - 1] = next;
    else if (!drawn.length || next.time > drawn[drawn.length - 1].time) drawn.push(next);
    // A skipped minute leaves empty future slots between the two candles. Drop those so the new bar sits against the last one.
    if (next.time > bar.time + step) {
      const slots = futurePoints(next.time, step, upcomingTimesRef.current, next.close);
      futureValuedRef.current = new Set(slots.flatMap((p) => (p.value == null ? [] : [p.time as number])));
      futureMarkersRef.current?.setMarkers([]);
      futureRef.current?.setData(slots);
    }
    // The news arrow reads these bars. A close-only tick still has to move it; high and low are not enough.
    if (highlightTimeRef.current != null || next.high > bar.high || next.low < bar.low || next.time !== bar.time) layoutRef.current();
    candleRef.current.update({ time: next.time as UTCTimestamp, open: next.open, high: next.high, low: next.low, close: next.close });
    if (showEmaRef.current && emaStateRef.current) {
      const st = emaStateRef.current;
      if (next.time > st.time && st.cur20 != null && st.cur50 != null) {
        st.prev20 = st.cur20;
        st.prev50 = st.cur50;
        st.time = next.time;
      }
      if (st.prev20 != null && st.prev50 != null) {
        st.cur20 = stepEma(st.prev20, next.close, 20);
        st.cur50 = stepEma(st.prev50, next.close, 50);
        ema20Ref.current?.update({ time: next.time as UTCTimestamp, value: st.cur20 });
        ema50Ref.current?.update({ time: next.time as UTCTimestamp, value: st.cur50 });
      }
    }
    if (showM15EmaRef.current && (tf === "M1" || tf === "M5") && m15EmaBaseRef.current) {
      const liveM15 = liveEmaRead(m15EmaBaseRef.current, TF_SECONDS.M15, next.close, next.time);
      if (liveM15) {
        m15Ema20Ref.current?.update({ time: next.time as UTCTimestamp, value: liveM15.ema20 });
        m15Ema50Ref.current?.update({ time: next.time as UTCTimestamp, value: liveM15.ema50 });
      }
    }
    orderZoneRef.current?.setLive(next.time, next.close);
    refreshSpikeRef.current();
  };

  useEffect(() => tickSource.subscribe(() => {
    const tick = tickSource.current();
    if (tick) onTickRef.current(tick);
  }), []);

  useEffect(() => () => {
    if (askLineRef.current) candleRef.current?.removePriceLine(askLineRef.current);
    askLineRef.current = null;
  }, []);

  // Today's and this week's shading follow the live price, so its colour comes from the fit, not the click.
  const applyShadeRef = useRef(() => {});
  applyShadeRef.current = () => {
    const shade = shadeRef.current;
    if (!shade) return;
    const step = TF_SECONDS[tf];
    const tick = tickSource.current();
    const fit = span ? fitDay(candles, span, step, tick) : null;
    const shown = span && spanOpen != null && tick ? { ...span, up: tick.bid >= spanOpen } : span;
    shade.setSpan(shown, candles.map((c) => c.time), step, fit);
  };

  useEffect(() => {
    const chart = chartRef.current;
    applyShadeRef.current();
    if (!shadeRef.current) return;
    const step = TF_SECONDS[tf];
    const times = candles.map((c) => c.time);
    if (!span) {
      fittedSpan.current = "";
      return;
    }
    const id = `${tf}:${span.key}`;
    if (!chart || !times.length || fittedSpan.current === id) return;
    const now = Math.floor(Date.now() / 1000);
    const covered = times[0] <= span.start + step && times[times.length - 1] >= Math.min(span.end, now) - step;
    if (!covered) return;
    fittedSpan.current = id;
    const pad = Math.max(step * 4, (span.end - span.start) * 0.06);
    chart.timeScale().setVisibleLogicalRange({
      from: logicalOf(times, span.start - pad, step) as Logical,
      to: logicalOf(times, span.end + pad, step) as Logical,
    });
  }, [span, candles, tf]);

  useEffect(() => {
    highlightTimeRef.current = highlight;
    requestAnimationFrame(() => layoutRef.current());
    const chart = chartRef.current;
    if (highlight == null) {
      zoomedNews.current = "";
      return;
    }
    const id = `${tf}:${highlight}`;
    if (!chart || !candles.length || zoomedNews.current === id) return;
    zoomedNews.current = id;
    // 4 hours before the release and 8 hours after. On a 15-minute chart that is 16 candles, then 32.
    const before = 4 * 3600;
    const after = 8 * 3600;
    chart.timeScale().setVisibleRange({
      from: (highlight - before) as UTCTimestamp,
      to: (highlight + after) as UTCTimestamp,
    });
  }, [highlight, candles, tf]);

  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || !focus || !candles.length) return;
    const step = TF_SECONDS[tf];
    const picked = highlightTimeRef.current;
    if (picked != null && Math.abs(focus.time - picked) < step) return;
    const span = step * 60;
    chart.timeScale().setVisibleRange({ from: (focus.time - span) as UTCTimestamp, to: (focus.time + span) as UTCTimestamp });
  }, [focus, tf]);

  return <div className="chart" ref={containerRef} />;
}

export default memo(PriceChart);
