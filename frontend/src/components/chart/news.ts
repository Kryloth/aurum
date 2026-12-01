import { type IChartApiBase, type IPrimitivePaneRenderer, type IPrimitivePaneView, type ISeriesApi, type ISeriesPrimitive, LineStyle, type SeriesAttachedParameter, type SeriesType, type Time, type UTCTimestamp } from "lightweight-charts";
import { type CalendarEvent } from "../../api";

export const shortName = (e: CalendarEvent) => {
  const name = (e.plain_name || e.name).replace(/\s*\(.*\)/, "");
  return name.length > 22 ? `${name.slice(0, 20)}..` : name;
};

// Dots share a ground floor GROUND_PX above the highest visible candle and stack FLOOR_PX apart.
// A name sits on a subfloor SUBFLOOR_PX above its dot, in the gap before the next dot row.
export const GROUND_PX = 12;
export const FLOOR_PX = 22;
export const SUBFLOOR_PX = 11;
const FONT_PX = 10;
const MAX_STACK = 4;
export const SCALE_TOP = 0.24;
export const SCALE_BOTTOM = 0.1;
// Scheduled news gets empty bar slots this far past the last candle (capped so M1 stays light, but still a full day ahead).
export const FUTURE_SPAN_S = 14 * 86400;
export const FUTURE_MAX_BARS = 1440;

// Empty slots begin the bar after `after`. A news time keeps a dummy value so its dot has a point to sit on.
export function futurePoints(after: number, step: number, marks: Set<number>, price: number) {
  const count = Math.min(FUTURE_MAX_BARS, Math.ceil(FUTURE_SPAN_S / step));
  const points: { time: UTCTimestamp; value?: number }[] = [];
  if (marks.has(after)) points.push({ time: after as UTCTimestamp, value: price });
  for (let k = 1; k <= count; k++) {
    const time = (after + k * step) as UTCTimestamp;
    points.push(marks.has(time) ? { time, value: price } : { time });
  }
  return points;
}
export const FONT = `-apple-system, BlinkMacSystemFont, "Trebuchet MS", Roboto, Ubuntu, sans-serif`;

export type Stack = { shown: CalendarEvent[]; total: number };
export type Column = Stack & { idx: number };
export type FutureColumn = Stack & { time: number };
// bottom === null marks a scheduled release: its stem runs to the bottom of the pane.
export type DropLine = { time: UTCTimestamp; top: number; bottom: number | null };
export type NewsLabel = { time: UTCTimestamp; price: number; text: string; color: string };

const DROP_COLOR = "rgba(156, 163, 175, 0.7)";
const FUTURE_DROP_COLOR = "rgba(245, 196, 81, 0.35)";
const FUTURE_FILL = "rgba(245, 196, 81, 0.035)";
const FUTURE_EDGE = "rgba(245, 196, 81, 0.4)";
const FUTURE_TEXT = "rgba(245, 196, 81, 0.75)";
export const LABEL_COLOR = "#e9d5ff";
export const FUTURE_LABEL_COLOR = "#f5d0fe";

export const dueLabel = (t: number) =>
  new Date(t * 1000).toLocaleString(undefined, { weekday: "short", hour: "2-digit", minute: "2-digit", hour12: false });

// Draws one stem per news column (dotted to the candle's high, dashed for scheduled news),
// the news names, and a shaded "coming up" zone right of the last candle.
export class NewsDropLines implements ISeriesPrimitive<Time> {
  private chart: IChartApiBase<Time> | null = null;
  private series: ISeriesApi<SeriesType, Time> | null = null;
  private requestUpdate: (() => void) | null = null;
  private lines: DropLine[] = [];
  private labels: NewsLabel[] = [];
  private futureFrom: UTCTimestamp | null = null;
  private readonly paneViewsList: readonly IPrimitivePaneView[];

  constructor() {
    const zoneRenderer: IPrimitivePaneRenderer = {
      draw: (target) => {
        const chart = this.chart;
        if (!chart || this.futureFrom === null) return;
        const x = chart.timeScale().timeToCoordinate(this.futureFrom);
        if (x === null) return;
        const half = chart.timeScale().options().barSpacing / 2;
        target.useBitmapCoordinateSpace(({ context: ctx, bitmapSize, horizontalPixelRatio: hr, verticalPixelRatio: vr }) => {
          const left = Math.max(0, Math.round((x - half) * hr));
          if (left >= bitmapSize.width) return;
          ctx.fillStyle = FUTURE_FILL;
          ctx.fillRect(left, 0, bitmapSize.width - left, bitmapSize.height);
          ctx.strokeStyle = FUTURE_EDGE;
          ctx.lineWidth = hr;
          ctx.setLineDash([4 * hr, 4 * hr]);
          ctx.beginPath();
          ctx.moveTo(left + hr / 2, 0);
          ctx.lineTo(left + hr / 2, bitmapSize.height);
          ctx.stroke();
          ctx.setLineDash([]);
          ctx.font = `600 ${FONT_PX * vr}px ${FONT}`;
          ctx.fillStyle = FUTURE_TEXT;
          ctx.textAlign = "left";
          ctx.textBaseline = "top";
          ctx.fillText("COMING UP", left + 6 * hr, 6 * vr);
        });
      },
    };
    const renderer: IPrimitivePaneRenderer = {
      draw: (target, utils) => {
        const chart = this.chart;
        const series = this.series;
        if (!chart || !series || !this.lines.length) return;
        target.useBitmapCoordinateSpace(({ context: ctx, bitmapSize, horizontalPixelRatio: hr, verticalPixelRatio: vr }) => {
          ctx.lineWidth = hr;
          ctx.lineCap = "round";
          for (const future of [false, true]) {
            ctx.strokeStyle = future ? FUTURE_DROP_COLOR : DROP_COLOR;
            utils?.setLineStyle(ctx, future ? LineStyle.Dashed : LineStyle.SparseDotted);
            ctx.beginPath();
            for (const line of this.lines) {
              if ((line.bottom === null) !== future) continue;
              const x = chart.timeScale().timeToCoordinate(line.time);
              const yTop = series.priceToCoordinate(line.top);
              const yBot = line.bottom === null ? bitmapSize.height / vr : series.priceToCoordinate(line.bottom);
              if (x === null || yTop === null || yBot === null) continue;
              const start = yTop * vr + 4 * vr;
              const end = yBot * vr;
              if (end - start < 3 * vr) continue;
              const xB = Math.round(x * hr);
              ctx.moveTo(xB, start);
              ctx.lineTo(xB, end);
            }
            ctx.stroke();
          }
        });
      },
    };
    const labelRenderer: IPrimitivePaneRenderer = {
      draw: (target) => {
        const chart = this.chart;
        const series = this.series;
        if (!chart || !series || !this.labels.length) return;
        target.useBitmapCoordinateSpace(({ context: ctx, horizontalPixelRatio: hr, verticalPixelRatio: vr }) => {
          ctx.font = `${FONT_PX * vr}px ${FONT}`;
          ctx.textAlign = "center";
          ctx.textBaseline = "middle";
          const taken: { l: number; r: number; t: number; b: number }[] = [];
          const gap = 6 * hr;
          const half = (FONT_PX / 2 + 1) * vr;
          for (const label of this.labels) {
            const x = chart.timeScale().timeToCoordinate(label.time);
            const y = series.priceToCoordinate(label.price);
            if (x === null || y === null) continue;
            const cx = Math.round(x * hr);
            const cy = Math.round(y * vr);
            const w = ctx.measureText(label.text).width / 2;
            const box = { l: cx - w - gap, r: cx + w + gap, t: cy - half, b: cy + half };
            if (taken.some((o) => box.l < o.r && box.r > o.l && box.t < o.b && box.b > o.t)) continue;
            taken.push(box);
            ctx.fillStyle = label.color;
            ctx.fillText(label.text, cx, cy);
          }
        });
      },
    };
    this.paneViewsList = [
      { zOrder: () => "bottom", renderer: () => zoneRenderer },
      { zOrder: () => "normal", renderer: () => renderer },
      { zOrder: () => "top", renderer: () => labelRenderer },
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

  setOverlay(lines: DropLine[], labels: NewsLabel[], futureFrom: UTCTimestamp | null): void {
    this.lines = lines;
    this.labels = labels;
    this.futureFrom = futureFrom;
    this.requestUpdate?.();
  }

  paneViews(): readonly IPrimitivePaneView[] {
    return this.paneViewsList;
  }
}

// Same plain name released together (e.g. CPI m/m and CPI y/y) is one item in the stack.
export function stackOf(evs: CalendarEvent[]): Stack {
  const byName = new Map<string, CalendarEvent>();
  for (const e of [...evs].sort((a, b) => b.importance - a.importance)) {
    const key = e.plain_name || e.name;
    if (!byName.has(key)) byName.set(key, e);
  }
  const unique = [...byName.values()];
  return { shown: unique.slice(0, MAX_STACK), total: unique.length };
}
