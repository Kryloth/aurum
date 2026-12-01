import { type IChartApiBase, type IPrimitivePaneRenderer, type IPrimitivePaneView, type ISeriesApi, type ISeriesPrimitive, type Logical, type SeriesAttachedParameter, type SeriesType, type Time, type UTCTimestamp } from "lightweight-charts";
import { type AccountTrade, money } from "../../api";
import { FONT } from "./news";
import { AVG_HALO, drawWaveArrow, logicalOf } from "./waves";

export function signedMoney(n: number) {
  return n >= 0 ? `+${money(n)}` : `-${money(Math.abs(n))}`;
}

// Selected order's own levels. Distinct from the shared cyan TP line.
export const POTENTIAL_COLOR = "#f5c451";

function dollarStep(span: number): number {
  for (const step of [1, 2, 5, 10, 20, 50, 100, 200, 500]) {
    if (Math.ceil(span / step) <= 8) return step;
  }
  return 500;
}

// Whole-dollar prices on the profit side of the entry, inside the visible range.
export function potentialPrices(entry: number, sell: boolean, lo: number, hi: number): number[] {
  const sideLo = sell ? lo : entry;
  const sideHi = sell ? entry : hi;
  const span = sideHi - sideLo;
  if (span <= 0.05) return [];
  const step = dollarStep(span);
  const out: number[] = [];
  if (sell) {
    for (let p = Math.floor((entry - 1e-6) / step) * step; p >= sideLo - 1e-6 && out.length < 8; p -= step) out.push(p);
  } else {
    for (let p = Math.ceil((entry + 1e-6) / step) * step; p <= sideHi + 1e-6 && out.length < 8; p += step) out.push(p);
  }
  return out;
}

// Account profit for a move from one gold price to another. A target calibrates it; otherwise 0.1 lot is $10 per $1.
export function moveProfit(trade: AccountTrade, from: number, to: number): number {
  const points = trade.side.startsWith("sell") ? from - to : to - from;
  if (trade.tp > 0 && trade.potential != null) {
    const span = trade.side.startsWith("sell") ? trade.price - trade.tp : trade.tp - trade.price;
    if (span !== 0) return Math.round(trade.potential * (points / span) * 100) / 100;
  }
  return Math.round(points * trade.volume * 100 * 100) / 100;
}

function candleX(chart: IChartApiBase<Time>, times: number[], t: number, step: number): number | null {
  if (t <= 0) return null;
  const exact = chart.timeScale().timeToCoordinate(t as UTCTimestamp);
  if (exact !== null) return exact;
  if (!times.length) return null;
  return chart.timeScale().logicalToCoordinate(logicalOf(times, t, step) as Logical);
}

// Shades the room between an order and its target. The arrow runs from the order's own
// price on the candle that opened it, across to the target on the live candle.
export class OrderZone implements ISeriesPrimitive<Time> {
  private chart: IChartApiBase<Time> | null = null;
  private series: ISeriesApi<SeriesType, Time> | null = null;
  private requestUpdate: (() => void) | null = null;
  private trade: AccountTrade | null = null;
  private closed: { endTime: number; endPrice: number; amount: number } | null = null;
  private times: number[] = [];
  private step = 60;
  private liveTime = 0;
  private livePrice = 0;
  private readonly paneViewsList: readonly IPrimitivePaneView[];

  constructor() {
    const draw = (band: boolean): IPrimitivePaneRenderer["draw"] => (target) => {
      const chart = this.chart;
      const series = this.series;
      const trade = this.trade;
      if (!chart || !series || !trade) return;
      const yEntry = series.priceToCoordinate(trade.price);
      if (yEntry === null) return;
      const closed = this.closed;
      const hasTp = closed != null || trade.tp > 0;
      const headPrice = closed ? closed.endPrice : hasTp ? trade.tp : (this.livePrice || trade.price);
      const yHead = series.priceToCoordinate(headPrice);
      if (yHead === null) return;
      const times = this.times;
      const barTime = trade.time_utc > 0 ? Math.floor(trade.time_utc / this.step) * this.step : 0;
      const closeBar = closed ? Math.floor(closed.endTime / this.step) * this.step : 0;
      const plotted = series.data();
      const last = plotted.length ? plotted[plotted.length - 1] : null;
      const xTail = candleX(chart, times, barTime || trade.time_utc, this.step);
      const xHead = closed
        ? candleX(chart, times, closeBar || closed.endTime, this.step)
        : last
          ? chart.timeScale().timeToCoordinate(last.time as UTCTimestamp)
            ?? chart.timeScale().logicalToCoordinate((plotted.length - 1) as Logical)
          : candleX(chart, times, this.liveTime, this.step);
      const sell = trade.side.startsWith("sell");
      target.useBitmapCoordinateSpace(({ context: ctx, bitmapSize, horizontalPixelRatio: hr, verticalPixelRatio: vr }) => {
        const rawLeft = xTail === null ? 0 : Math.round(xTail * hr);
        const left = Math.max(0, rawLeft);
        if (hasTp && left < bitmapSize.width) {
          const top = Math.min(yEntry, yHead) * vr;
          const bot = Math.max(yEntry, yHead) * vr;
          const right = closed && xHead !== null ? Math.max(left, Math.round(xHead * hr)) : bitmapSize.width;
          if (band) {
            ctx.fillStyle = "rgba(125, 211, 252, 0.16)";
            ctx.fillRect(left, top, Math.max(hr, right - left), Math.max(hr, bot - top));
            return;
          }
        } else if (band) return;
        if (xTail === null || xHead === null) return;
        const ax0 = xTail * hr;
        const ax1 = xHead * hr;
        const ay0 = yEntry * vr;
        const ay1 = yHead * vr;
        drawWaveArrow(
          ctx,
          { x: ax0, y: ay0 },
          { x: ax1, y: ay1 },
          hasTp ? "rgba(125, 211, 252, 0.45)" : (sell ? "rgba(251, 113, 133, 0.45)" : "rgba(74, 222, 128, 0.45)"),
          hasTp ? "#7dd3fc" : (sell ? "#fb7185" : "#4ade80"),
          hr,
        );
        const amount = closed ? closed.amount : hasTp ? trade.potential : moveProfit(trade, trade.price, headPrice);
        if (amount == null) return;
        const text = signedMoney(amount);
        ctx.font = `600 ${12 * vr}px ${FONT}`;
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        const dx = ax1 - ax0;
        const dy = ay1 - ay0;
        const len = Math.hypot(dx, dy) || 1;
        let ox = (-dy / len) * 16 * hr;
        let oy = (dx / len) * 16 * hr;
        if (oy > 0) { ox = -ox; oy = -oy; }
        const tx = (ax0 + ax1) / 2 + ox;
        const ty = (ay0 + ay1) / 2 + oy;
        ctx.lineWidth = 4;
        ctx.strokeStyle = AVG_HALO;
        ctx.strokeText(text, tx, ty);
        ctx.fillStyle = amount >= 0 ? (hasTp ? "#7dd3fc" : "#4ade80") : "#fdba74";
        ctx.fillText(text, tx, ty);
      });
    };
    this.paneViewsList = [
      { zOrder: () => "bottom", renderer: () => ({ draw: draw(true) }) },
      { zOrder: () => "top", renderer: () => ({ draw: draw(false) }) },
    ];
  }

  attached(param: SeriesAttachedParameter<Time>): void {
    this.chart = param.chart;
    this.series = param.series;
    this.requestUpdate = param.requestUpdate;
  }

  detached(): void {
    this.chart = null;
    this.series = null;
    this.requestUpdate = null;
  }

  setTrade(trade: AccountTrade | null, times: number[], step: number, live: { time: number; price: number } | null, closed: { endTime: number; endPrice: number; amount: number } | null = null): void {
    this.trade = trade;
    this.closed = closed;
    this.times = times;
    this.step = step;
    if (live && live.time >= this.liveTime) {
      this.liveTime = live.time;
      this.livePrice = live.price;
    }
    this.requestUpdate?.();
  }

  setLive(time: number, price: number): void {
    if (time < this.liveTime) return;
    this.liveTime = time;
    this.livePrice = price;
    if (this.trade) this.requestUpdate?.();
  }

  paneViews(): readonly IPrimitivePaneView[] {
    return this.paneViewsList;
  }
}

const lots = (v: number) => v.toLocaleString(undefined, { minimumFractionDigits: 2, maximumFractionDigits: 2 });

export function tradeTitle(side: string, volume: number, profit: number | null) {
  const name = side.replace(/(^|\s)\w/g, (c) => c.toUpperCase());
  const pnl = profit == null ? "" : profit >= 0 ? ` +${money(profit)}` : ` -${money(Math.abs(profit))}`;
  return `${name} ${lots(volume)}${pnl}`;
}
