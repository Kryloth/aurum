import { type IChartApiBase, type IPrimitivePaneRenderer, type IPrimitivePaneView, type ISeriesApi, type ISeriesPrimitive, type Logical, type PrimitiveHoveredItem, type SeriesAttachedParameter, type SeriesType, type Time } from "lightweight-charts";
import { type CalendarEvent, type Candle, money } from "../../api";
import { FONT, shortName } from "./news";
import { MARK_COLOR, logicalOf } from "./waves";

const SPIKE_MULT = 2;
const SPIKE_FLOOR = 2;
const SPIKE_HOLD_S = 5 * 60;
const NEWS_WINDOW_S = 45 * 60;

function medianOf(xs: number[]) {
  if (!xs.length) return 0;
  const s = [...xs].sort((a, b) => a - b);
  const m = Math.floor(s.length / 2);
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
}

type SpikeMark = {
  time: number;
  high: number;
  low: number;
  open: number;
  close: number;
  text: string;
  eventBar: number | null;
  step: number;
  times: number[];
};

// The newest candle, when its range is at least twice a normal one. Names the nearest report, or says none was due.
export function explainMove(bars: Candle[], step: number, events: CalendarEvent[]): SpikeMark | null {
  if (bars.length < 12) return null;
  const base = bars.slice(Math.max(0, bars.length - 43), -1);
  const med = medianOf(base.map((c) => c.high - c.low));
  if (med <= 0) return null;
  const now = Math.floor(Date.now() / 1000);
  let candle: Candle | null = null;
  for (let i = bars.length - 1; i >= Math.max(0, bars.length - 8); i--) {
    const c = bars[i];
    const range = c.high - c.low;
    if (range < med * SPIKE_MULT || range < SPIKE_FLOOR) continue;
    const forming = i === bars.length - 1;
    if (forming || now - (c.time + step) <= SPIKE_HOLD_S) candle = c;
    break;
  }
  if (!candle) return null;
  const end = candle.time + step;
  const hits = events
    .filter((e) => e.importance >= 2 && e.time_utc <= end && end - e.time_utc <= NEWS_WINDOW_S)
    .sort((a, b) => Math.abs(a.time_utc - end) - Math.abs(b.time_utc - end) || b.importance - a.importance);
  const names: CalendarEvent[] = [];
  const seen = new Set<string>();
  for (const e of hits) {
    const key = e.plain_name || e.name;
    if (seen.has(key)) continue;
    seen.add(key);
    names.push(e);
  }
  const lead = names[0];
  const net = candle.close - candle.open;
  const range = candle.high - candle.low;
  const move = Math.abs(net) >= range * 0.4
    ? `${net >= 0 ? "+" : "-"}${money(Math.abs(net))}`
    : `${money(range)} range`;
  const title = lead ? (names.length > 1 ? `${shortName(lead)} +${names.length - 1}` : shortName(lead)) : "No report was due";
  return {
    time: candle.time, high: candle.high, low: candle.low, open: candle.open, close: candle.close,
    text: `${title} · ${move}`,
    eventBar: lead ? Math.floor(lead.time_utc / step) * step : null,
    step, times: bars.map((c) => c.time),
  };
}

export class SpikeNote implements ISeriesPrimitive<Time> {
  private chart: IChartApiBase<Time> | null = null;
  private series: ISeriesApi<SeriesType, Time> | null = null;
  private requestUpdate: (() => void) | null = null;
  private mark: SpikeMark | null = null;
  private key = "";
  private box: { l: number; t: number; r: number; b: number } | null = null;
  private readonly paneViewsList: readonly IPrimitivePaneView[];

  constructor() {
    const renderer: IPrimitivePaneRenderer = {
      draw: (target) => {
        const chart = this.chart;
        const series = this.series;
        const mark = this.mark;
        if (!chart || !series || !mark) return;
        const x = chart.timeScale().logicalToCoordinate(logicalOf(mark.times, mark.time, mark.step) as Logical);
        const yHigh = series.priceToCoordinate(mark.high);
        const yLow = series.priceToCoordinate(mark.low);
        const yOpen = series.priceToCoordinate(mark.open);
        const yClose = series.priceToCoordinate(mark.close);
        if (x === null || yHigh === null || yLow === null || yOpen === null || yClose === null) return;
        const half = chart.timeScale().options().barSpacing * 0.42;
        target.useBitmapCoordinateSpace(({ context: ctx, bitmapSize, horizontalPixelRatio: hr, verticalPixelRatio: vr }) => {
          const cx = x * hr;
          const top = Math.min(yOpen, yClose) * vr;
          const bot = Math.max(yOpen, yClose) * vr;
          const w = Math.max(2 * hr, half * hr);
          ctx.strokeStyle = MARK_COLOR;
          ctx.lineWidth = 1.5 * hr;
          ctx.beginPath();
          ctx.moveTo(cx, yHigh * vr);
          ctx.lineTo(cx, yLow * vr);
          ctx.stroke();
          ctx.strokeRect(cx - w, top, w * 2, Math.max(hr, bot - top));
          ctx.font = `600 ${11 * vr}px ${FONT}`;
          const padX = 6 * hr;
          const padY = 3 * vr;
          const tw = ctx.measureText(mark.text).width;
          const th = 14 * vr;
          let lx = cx - tw / 2;
          let ly = yHigh * vr - th - 8 * vr;
          if (ly < 4 * vr) ly = yLow * vr + 8 * vr;
          lx = Math.max(4 * hr, Math.min(lx, bitmapSize.width - tw - padX * 2 - 4 * hr));
          ctx.fillStyle = "rgba(15, 17, 21, 0.92)";
          ctx.strokeStyle = MARK_COLOR;
          ctx.lineWidth = hr;
          ctx.beginPath();
          ctx.roundRect(lx - padX, ly, tw + padX * 2, th + padY, 4 * hr);
          ctx.fill();
          ctx.stroke();
          ctx.fillStyle = "#f8fafc";
          ctx.textAlign = "left";
          ctx.textBaseline = "middle";
          ctx.fillText(mark.text, lx, ly + (th + padY) / 2);
          this.box = {
            l: (lx - padX) / hr,
            t: ly / vr,
            r: (lx + tw + padX) / hr,
            b: (ly + th + padY) / vr,
          };
        });
      },
    };
    this.paneViewsList = [{ zOrder: () => "top", renderer: () => renderer }];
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
    this.box = null;
  }

  setSpike(mark: SpikeMark | null): void {
    const key = mark ? `${mark.time}|${mark.text}|${mark.high}|${mark.low}|${mark.open}|${mark.close}|${mark.times.length}` : "";
    if (key === this.key) return;
    this.key = key;
    this.mark = mark;
    if (!mark) this.box = null;
    this.requestUpdate?.();
  }

  hitTest(x: number, y: number): PrimitiveHoveredItem | null {
    const b = this.box;
    if (!b || this.mark?.eventBar == null) return null;
    if (x < b.l || x > b.r || y < b.t || y > b.b) return null;
    return { externalId: `spike:${this.mark.eventBar}`, cursorStyle: "pointer", zOrder: "top", hitTestPriority: 2 };
  }

  paneViews(): readonly IPrimitivePaneView[] {
    return this.paneViewsList;
  }
}
