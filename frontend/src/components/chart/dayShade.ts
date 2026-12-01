import { type IChartApiBase, type IPrimitivePaneRenderer, type IPrimitivePaneView, type ISeriesApi, type ISeriesPrimitive, type Logical, type SeriesAttachedParameter, type SeriesType, type Time } from "lightweight-charts";
import { type ChartSpan, money } from "../../api";
import { FONT } from "./news";
import { AVG_COLOR, AVG_HALO, type DayFit, EDGE_DOWN, EDGE_UP, PRICE_DOWN, PRICE_UP, SHADE_DOWN, SHADE_UP, WAVE_DOWN, WAVE_DOWN_FILL, WAVE_UP, WAVE_UP_FILL, drawWaveArrow, logicalOf } from "./waves";

// Tints one day on the chart: a wash behind the candles and brackets on top of them.
export class DayShade implements ISeriesPrimitive<Time> {
  private chart: IChartApiBase<Time> | null = null;
  private series: ISeriesApi<SeriesType, Time> | null = null;
  private requestUpdate: (() => void) | null = null;
  private from = 0;
  private to = 0;
  private up = true;
  private step = 60;
  private times: number[] = [];
  private shown = false;
  private fit: DayFit | null = null;
  private readonly paneViewsList: readonly IPrimitivePaneView[];

  constructor() {
    const draw = (edges: boolean): IPrimitivePaneRenderer["draw"] => (target) => {
      const chart = this.chart;
      if (!chart || !this.shown || this.times.length < 1) return;
      const x1 = chart.timeScale().logicalToCoordinate(logicalOf(this.times, this.from, this.step) as Logical);
      const x2 = chart.timeScale().logicalToCoordinate(logicalOf(this.times, this.to, this.step) as Logical);
      if (x1 === null || x2 === null) return;
      target.useBitmapCoordinateSpace(({ context: ctx, bitmapSize, horizontalPixelRatio: hr, verticalPixelRatio: vr }) => {
        const left = Math.round(Math.min(x1, x2) * hr);
        const right = Math.round(Math.max(x1, x2) * hr);
        if (right < 0 || left > bitmapSize.width) return;
        if (!edges) {
          ctx.fillStyle = this.up ? SHADE_UP : SHADE_DOWN;
          ctx.fillRect(Math.max(0, left), 0, Math.min(bitmapSize.width, right) - Math.max(0, left), bitmapSize.height);
          return;
        }
        ctx.strokeStyle = this.up ? EDGE_UP : EDGE_DOWN;
        ctx.lineWidth = hr;
        ctx.beginPath();
        if (left >= 0 && left <= bitmapSize.width) {
          ctx.moveTo(left + hr / 2, 0);
          ctx.lineTo(left + hr / 2, bitmapSize.height);
        }
        if (right >= 0 && right <= bitmapSize.width) {
          ctx.moveTo(right + hr / 2, 0);
          ctx.lineTo(right + hr / 2, bitmapSize.height);
        }
        ctx.stroke();
        this.drawAverage(ctx, hr, vr, bitmapSize.width, bitmapSize.height);
      });
    };
    this.paneViewsList = [
      { zOrder: () => "bottom", renderer: () => ({ draw: draw(false) }) },
      { zOrder: () => "top", renderer: () => ({ draw: draw(true) }) },
    ];
  }

  // The day's average arrow, a channel around it, and one arrow per swing.
  private drawAverage(ctx: CanvasRenderingContext2D, hr: number, vr: number, width: number, height: number): void {
    const chart = this.chart;
    const series = this.series;
    const fit = this.fit;
    if (!chart || !series || !fit) return;
    ctx.setLineDash([]);
    ctx.lineJoin = "round";
    ctx.lineCap = "round";
    const at = (t: number, price: number) => {
      const x = chart.timeScale().logicalToCoordinate(logicalOf(this.times, t, this.step) as Logical);
      const y = series.priceToCoordinate(price);
      if (x === null || y === null) return null;
      return { x: x * hr, y: y * vr };
    };
    const x1 = at(fit.t0, fit.p0);
    const x2 = at(fit.t1, fit.p1);
    if (!x1 || !x2 || Math.hypot(x2.x - x1.x, x2.y - x1.y) < 8) return;

    const stroke = (a: { x: number; y: number }, b: { x: number; y: number }, color: string, widthPx: number) => {
      ctx.beginPath();
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      ctx.strokeStyle = AVG_HALO;
      ctx.lineWidth = widthPx + 2 * hr;
      ctx.stroke();
      ctx.strokeStyle = color;
      ctx.lineWidth = widthPx;
      ctx.stroke();
    };
    const hi0 = at(fit.t0, fit.p0 + fit.upper);
    const hi1 = at(fit.t1, fit.p1 + fit.upper);
    const lo0 = at(fit.t0, fit.p0 + fit.lower);
    const lo1 = at(fit.t1, fit.p1 + fit.lower);
    const bound = (a: { x: number; y: number }, b: { x: number; y: number }) => {
      ctx.beginPath();
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      ctx.strokeStyle = "rgba(245, 196, 81, 0.8)";
      ctx.lineWidth = 1.25 * hr;
      ctx.stroke();
    };
    if (hi0 && hi1) bound(hi0, hi1);
    if (lo0 && lo1) bound(lo0, lo1);

    const wavePts = fit.waves.flatMap((w) => {
      const a = at(w.t0, w.p0);
      const b = at(w.t1, w.p1);
      if (!a || !b || Math.hypot(b.x - a.x, b.y - a.y) < 10) return [];
      return [{ w, a, b }];
    });
    for (const { w, a, b } of wavePts) {
      this.arrow(ctx, a, b, w.change >= 0 ? WAVE_UP_FILL : WAVE_DOWN_FILL, w.change >= 0 ? WAVE_UP : WAVE_DOWN, hr);
    }

    stroke(x1, x2, AVG_COLOR, 1.5 * hr);
    this.arrowHead(ctx, x1, x2, AVG_COLOR, 8 * hr);

    const ang = Math.atan2(x2.y - x1.y, x2.x - x1.x);
    const len = Math.hypot(x2.x - x1.x, x2.y - x1.y) || 1;
    let px = -(x2.y - x1.y) / len;
    let py = (x2.x - x1.x) / len;
    if (py > 0) { px = -px; py = -py; }
    const taken: { l: number; r: number; t: number; b: number }[] = [];
    const label = (text: string, x: number, y: number, align: CanvasTextAlign, color: string, size: number) => {
      ctx.font = `600 ${size * vr}px ${FONT}`;
      const w = ctx.measureText(text).width;
      const h = (size + 2) * vr;
      const cx = Math.min(width - 8 * hr, Math.max(8 * hr, x));
      const cy = Math.min(height - 12 * vr, Math.max(18 * vr, y));
      const left = align === "right" ? cx - w : align === "center" ? cx - w / 2 : cx;
      const box = { l: left - 3 * hr, r: left + w + 3 * hr, t: cy - h / 2, b: cy + h / 2 };
      if (taken.some((o) => box.l < o.r && box.r > o.l && box.t < o.b && box.b > o.t)) return;
      taken.push(box);
      this.paintText(ctx, text, cx, cy, align, color);
    };
    const rose = fit.endPrice >= fit.startPrice;
    label(fit.startText, x1.x - Math.cos(ang) * 10 * hr + px * 14 * hr, x1.y - Math.sin(ang) * 10 * hr + py * 14 * hr, "right", rose ? PRICE_DOWN : PRICE_UP, 11);
    label(fit.endText, x2.x + Math.cos(ang) * 16 * hr + px * 14 * hr, x2.y + Math.sin(ang) * 16 * hr + py * 14 * hr, "left", rose ? PRICE_UP : PRICE_DOWN, 11);
    label("AVG", (x1.x + x2.x) / 2 + px * 14 * hr, (x1.y + x2.y) / 2 + py * 14 * hr, "center", AVG_COLOR, 11);
    const wavesBySize = [...wavePts].sort((p, q) => Math.abs(q.w.change) - Math.abs(p.w.change));
    for (const { w, a, b } of wavesBySize) {
      const mx = (a.x + b.x) / 2;
      const my = (a.y + b.y) / 2;
      const wl = Math.hypot(b.x - a.x, b.y - a.y) || 1;
      let ox = -(b.y - a.y) / wl;
      let oy = (b.x - a.x) / wl;
      if (oy > 0) { ox = -ox; oy = -oy; }
      const text = `${w.change >= 0 ? "+" : "-"}${money(Math.abs(w.change))}`;
      label(text, mx + ox * 12 * hr, my + oy * 12 * hr, "center", w.change >= 0 ? WAVE_UP : WAVE_DOWN, 10);
    }
  }

  private arrow(ctx: CanvasRenderingContext2D, a: { x: number; y: number }, b: { x: number; y: number }, fill: string, border: string, hr: number): void {
    drawWaveArrow(ctx, a, b, fill, border, hr);
  }

  private arrowHead(ctx: CanvasRenderingContext2D, a: { x: number; y: number }, b: { x: number; y: number }, color: string, head: number): void {
    const ang = Math.atan2(b.y - a.y, b.x - a.x);
    ctx.strokeStyle = color;
    ctx.beginPath();
    ctx.moveTo(b.x, b.y);
    ctx.lineTo(b.x - head * Math.cos(ang - 0.45), b.y - head * Math.sin(ang - 0.45));
    ctx.moveTo(b.x, b.y);
    ctx.lineTo(b.x - head * Math.cos(ang + 0.45), b.y - head * Math.sin(ang + 0.45));
    ctx.stroke();
  }

  private paintText(ctx: CanvasRenderingContext2D, text: string, x: number, y: number, align: CanvasTextAlign, color: string): void {
    ctx.textAlign = align;
    ctx.textBaseline = "middle";
    ctx.lineWidth = 4;
    ctx.strokeStyle = AVG_HALO;
    ctx.strokeText(text, x, y);
    ctx.fillStyle = color;
    ctx.fillText(text, x, y);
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

  setSpan(span: ChartSpan | null, times: number[], step: number, fit: DayFit | null): void {
    this.shown = span !== null;
    this.times = times;
    this.step = step;
    this.fit = span ? fit : null;
    if (span) {
      this.from = span.start;
      this.to = span.end;
      this.up = span.up;
    }
    this.requestUpdate?.();
  }

  paneViews(): readonly IPrimitivePaneView[] {
    return this.paneViewsList;
  }
}
