import { type IChartApiBase, type IPrimitivePaneRenderer, type IPrimitivePaneView, type ISeriesApi, type ISeriesPrimitive, type Logical, type SeriesAttachedParameter, type SeriesType, type Time } from "lightweight-charts";
import { money } from "../../api";
import { FONT } from "./news";
import { AVG_HALO, MARK_COLOR, type NewsMark, WAVE_DOWN, WAVE_DOWN_FILL, WAVE_UP, WAVE_UP_FILL, drawWaveArrow, logicalOf } from "./waves";

// Outlines the candle for the release being read, and rings the news dots on that candle.
export class NewsHighlight implements ISeriesPrimitive<Time> {
  private chart: IChartApiBase<Time> | null = null;
  private series: ISeriesApi<SeriesType, Time> | null = null;
  private requestUpdate: (() => void) | null = null;
  private mark: NewsMark | null = null;
  private readonly paneViewsList: readonly IPrimitivePaneView[];

  constructor() {
    const renderer: IPrimitivePaneRenderer = {
      draw: (target) => {
        const chart = this.chart;
        const series = this.series;
        const mark = this.mark;
        if (!chart || !series || !mark) return;
        const x = chart.timeScale().timeToCoordinate(mark.time);
        if (x === null) return;
        const half = chart.timeScale().options().barSpacing * 0.42;
        target.useBitmapCoordinateSpace(({ context: ctx, horizontalPixelRatio: hr, verticalPixelRatio: vr }) => {
          ctx.lineJoin = "round";
          ctx.lineCap = "round";
          const cx = Math.round(x * hr);
          if (mark.candle) {
            const yOf = (p: number) => {
              const y = series.priceToCoordinate(p);
              return y === null ? null : y * vr;
            };
            const yHigh = yOf(mark.candle.high);
            const yLow = yOf(mark.candle.low);
            const yOpen = yOf(mark.candle.open);
            const yClose = yOf(mark.candle.close);
            if (yHigh !== null && yLow !== null && yOpen !== null && yClose !== null) {
              const bodyTop = Math.min(yOpen, yClose);
              const bodyBot = Math.max(yOpen, yClose);
              const w = Math.max(2 * hr, half * hr);
              ctx.strokeStyle = MARK_COLOR;
              ctx.lineWidth = 1.5 * hr;
              ctx.beginPath();
              ctx.moveTo(cx, yHigh);
              ctx.lineTo(cx, yLow);
              ctx.stroke();
              ctx.fillStyle = "rgba(245, 196, 81, 0.28)";
              ctx.fillRect(cx - w, bodyTop, w * 2, Math.max(hr, bodyBot - bodyTop));
              ctx.strokeRect(cx - w, bodyTop, w * 2, Math.max(hr, bodyBot - bodyTop));
            }
          }
          ctx.strokeStyle = MARK_COLOR;
          ctx.lineWidth = 1.5 * hr;
          for (const price of mark.dots) {
            const y = series.priceToCoordinate(price);
            if (y === null) continue;
            ctx.beginPath();
            ctx.arc(cx, y * vr, 7 * vr, 0, Math.PI * 2);
            ctx.stroke();
          }
          const move = mark.move;
          if (!move || mark.times.length < 2) return;
          const xOf = (t: number) => chart.timeScale().logicalToCoordinate(logicalOf(mark.times, t, mark.step) as Logical);
          const yOf = (p: number) => series.priceToCoordinate(p);
          const x1 = xOf(move.t0);
          const x2 = xOf(move.t1);
          const y1 = yOf(move.p0);
          const y2 = yOf(move.p1);
          if (x1 === null || x2 === null || y1 === null || y2 === null) return;
          const up = move.change >= 0;
          drawWaveArrow(ctx, { x: x1 * hr, y: y1 * vr }, { x: x2 * hr, y: y2 * vr }, up ? WAVE_UP_FILL : WAVE_DOWN_FILL, up ? WAVE_UP : WAVE_DOWN, hr);
          const text = `${up ? "+" : "-"}${money(Math.abs(move.change))} · ${move.done ? "1h" : "so far"}`;
          ctx.font = `600 ${11 * vr}px ${FONT}`;
          ctx.textAlign = "center";
          ctx.textBaseline = "middle";
          ctx.lineWidth = 4;
          ctx.strokeStyle = AVG_HALO;
          ctx.strokeText(text, ((x1 + x2) / 2) * hr, ((y1 + y2) / 2) * vr - 14 * vr);
          ctx.fillStyle = up ? WAVE_UP : WAVE_DOWN;
          ctx.fillText(text, ((x1 + x2) / 2) * hr, ((y1 + y2) / 2) * vr - 14 * vr);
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
  }

  setMark(mark: NewsMark | null): void {
    this.mark = mark;
    this.requestUpdate?.();
  }

  paneViews(): readonly IPrimitivePaneView[] {
    return this.paneViewsList;
  }
}
