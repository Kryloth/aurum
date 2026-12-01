import { type UTCTimestamp } from "lightweight-charts";
import { type Candle, type ChartSpan, type Tick, money } from "../../api";
import { lowerBound } from "./time";

export const SHADE_UP = "rgba(34, 197, 94, 0.13)";
export const SHADE_DOWN = "rgba(239, 68, 68, 0.13)";
export const EDGE_UP = "rgba(74, 222, 128, 0.9)";
export const EDGE_DOWN = "rgba(248, 113, 113, 0.9)";
export const MARK_COLOR = "#f5c451";
export const AVG_COLOR = "#f5c451";
export const AVG_HALO = "rgba(15, 17, 21, 0.9)";
export const WAVE_UP = "#86efac";
export const WAVE_DOWN = "#fca5a5";
export const WAVE_UP_FILL = "rgba(34, 197, 94, 0.62)";
export const WAVE_DOWN_FILL = "rgba(248, 113, 113, 0.62)";
export const PRICE_UP = "#4ade80";
export const PRICE_DOWN = "#f87171";

type Wave = { t0: number; p0: number; t1: number; p1: number; change: number };
export type DayFit = {
  t0: number; p0: number; t1: number; p1: number;
  startPrice: number; endPrice: number;
  startText: string; endText: string;
  upper: number; lower: number;
  waves: Wave[];
};

type Pivot = { time: number; price: number };

// Swings big enough to see: a turn counts once price reverses by `dev`.
function swingPivots(bars: { time: number; high: number; low: number }[], dev: number): Pivot[] {
  if (!bars.length) return [];
  const pivots: Pivot[] = [];
  let mode: "up" | "down" | "none" = "none";
  let hi = bars[0].high;
  let hiT = bars[0].time;
  let lo = bars[0].low;
  let loT = bars[0].time;
  for (const b of bars) {
    if (mode === "none") {
      if (b.high >= hi) { hi = b.high; hiT = b.time; }
      if (b.low <= lo) { lo = b.low; loT = b.time; }
      if (hi - lo < dev) continue;
      if (hiT >= loT) {
        pivots.push({ time: loT, price: lo });
        mode = "up";
        hi = b.high;
        hiT = b.time;
      } else {
        pivots.push({ time: hiT, price: hi });
        mode = "down";
        lo = b.low;
        loT = b.time;
      }
      continue;
    }
    if (mode === "up") {
      if (b.high >= hi) { hi = b.high; hiT = b.time; }
      if (hi - b.low >= dev) {
        pivots.push({ time: hiT, price: hi });
        mode = "down";
        lo = b.low;
        loT = b.time;
      }
    } else {
      if (b.low <= lo) { lo = b.low; loT = b.time; }
      if (b.high - lo >= dev) {
        pivots.push({ time: loT, price: lo });
        mode = "up";
        hi = b.high;
        hiT = b.time;
      }
    }
  }
  if (mode === "up") pivots.push({ time: hiT, price: hi });
  else if (mode === "down") pivots.push({ time: loT, price: lo });
  return pivots;
}

function dayWaves(bars: { time: number; high: number; low: number }[], range: number): Wave[] {
  if (bars.length < 2 || range <= 0) return [];
  let dev = range * 0.2;
  let pivots = swingPivots(bars, dev);
  while (pivots.length > 7 && dev < range * 0.45) {
    dev *= 1.3;
    pivots = swingPivots(bars, dev);
  }
  if (pivots.length < 3) {
    const finer = swingPivots(bars, range * 0.12);
    if (finer.length >= 3 && finer.length <= 7) pivots = finer;
  }
  const waves: Wave[] = [];
  for (let i = 1; i < pivots.length; i++) {
    const a = pivots[i - 1];
    const b = pivots[i];
    if (b.time <= a.time) continue;
    waves.push({ t0: a.time, p0: a.price, t1: b.time, p1: b.price, change: b.price - a.price });
  }
  return waves.length >= 2 ? waves : [];
}

// Best-fit line through the middle of each candle in the shaded day, plus the day's open and last price.
export function fitDay(candles: Candle[], span: ChartSpan, step: number, tick: Tick | null): DayFit | null {
  const until = Math.min(span.end, Date.now() / 1000);
  const liveBar = tick ? Math.floor(tick.time_utc / step) * step : -1;
  let n = 0;
  let sx = 0;
  let sy = 0;
  let sxy = 0;
  let sxx = 0;
  let startPrice = 0;
  let endPrice = 0;
  let tFirst = 0;
  let tLast = 0;
  const bars: { time: number; high: number; low: number }[] = [];
  const take = (time: number, open: number, high: number, low: number, close: number) => {
    if (n === 0) {
      startPrice = open;
      tFirst = time;
    }
    endPrice = close;
    tLast = time;
    bars.push({ time, high, low });
    const y = (high + low) / 2;
    n += 1;
    sx += time;
    sy += y;
    sxy += time * y;
    sxx += time * time;
  };
  for (const c of candles) {
    if (c.time >= until || c.time + step <= span.start) continue;
    const live = tick && c.time === liveBar ? tick.bid : null;
    take(
      c.time,
      c.open,
      live === null ? c.high : Math.max(c.high, live),
      live === null ? c.low : Math.min(c.low, live),
      live ?? c.close,
    );
  }
  if (tick && liveBar >= span.start && liveBar < until && liveBar !== tLast && (n === 0 || liveBar > tLast)) {
    take(liveBar, tick.bid, tick.bid, tick.bid, tick.bid);
  }
  if (!n) return null;
  const texts = {
    startPrice, endPrice,
    startText: `Start ${money(startPrice)}`, endText: `${span.today ? "Now" : "End"} ${money(endPrice)}`,
  };
  const plain = { t0: tFirst, p0: startPrice, t1: tLast, p1: endPrice, upper: 0, lower: 0, waves: [] as Wave[], ...texts };
  if (n < 2) return plain;
  const den = n * sxx - sx * sx;
  if (den === 0) return plain;
  const slope = (n * sxy - sx * sy) / den;
  const intercept = (sy - slope * sx) / n;
  const above: number[] = [];
  const below: number[] = [];
  let hi = -Infinity;
  let lo = Infinity;
  for (const b of bars) {
    const mid = intercept + slope * b.time;
    above.push(b.high - mid);
    below.push(b.low - mid);
    hi = Math.max(hi, b.high);
    lo = Math.min(lo, b.low);
  }
  // A high percentile, so one news spike does not blow the whole channel open.
  const atPct = (vals: number[], p: number) => {
    const sorted = [...vals].sort((a, b) => a - b);
    return sorted[Math.min(sorted.length - 1, Math.round((sorted.length - 1) * p))];
  };
  const upper = atPct(above, 0.9);
  const lower = atPct(below, 0.1);
  return {
    t0: tFirst, p0: intercept + slope * tFirst, t1: tLast, p1: intercept + slope * tLast,
    upper, lower, waves: dayWaves(bars, hi - lo), ...texts,
  };
}

// Logical index of a unix time on a scale whose real bars are `times` and whose bars after the
// last one continue one `step` apart (the future-news slots).
export function logicalOf(times: number[], t: number, step: number): number {
  const i = lowerBound(times, t);
  if (i < times.length && times[i] === t) return i;
  if (i <= 0) return (t - times[0]) / step;
  if (i >= times.length) return times.length - 1 + (t - times[times.length - 1]) / step;
  return i - 1 + (t - times[i - 1]) / (times[i] - times[i - 1]);
}

type HourMove = { t0: number; p0: number; t1: number; p1: number; change: number; done: boolean };
export type NewsMark = { time: UTCTimestamp; candle: Candle | null; dots: number[]; move: HourMove | null; times: number[]; step: number };

// From the news candle's open to the price one hour later. That is the move the release had time to cause.
export function hourMove(data: Candle[], newsBar: number, step: number): HourMove | null {
  const times = data.map((c) => c.time);
  const i = lowerBound(times, newsBar);
  if (i >= times.length || times[i] !== newsBar) return null;
  const doneBy = newsBar + 3600;
  let j = lowerBound(times, doneBy - step + 1) - 1;
  if (j < i) j = times.length - 1;
  if (j <= i) return null;
  const end = data[j];
  const p0 = data[i].open;
  const p1 = end.close;
  const t1 = end.time + step;
  return { t0: data[i].time, p0, t1, p1, change: p1 - p0, done: t1 >= newsBar + 3600 - 1 };
}

export function drawWaveArrow(
  ctx: CanvasRenderingContext2D,
  a: { x: number; y: number },
  b: { x: number; y: number },
  fill: string,
  border: string,
  hr: number,
): void {
  const ang = Math.atan2(b.y - a.y, b.x - a.x);
  const ux = Math.cos(ang);
  const uy = Math.sin(ang);
  const px = -uy;
  const py = ux;
  const shaft = 4.5 * hr;
  const headLen = Math.min(16 * hr, Math.hypot(b.x - a.x, b.y - a.y) * 0.45);
  const headW = 9 * hr;
  const baseX = b.x - ux * headLen;
  const baseY = b.y - uy * headLen;
  ctx.beginPath();
  ctx.moveTo(a.x + px * shaft, a.y + py * shaft);
  ctx.lineTo(baseX + px * shaft, baseY + py * shaft);
  ctx.lineTo(baseX + px * headW, baseY + py * headW);
  ctx.lineTo(b.x, b.y);
  ctx.lineTo(baseX - px * headW, baseY - py * headW);
  ctx.lineTo(baseX - px * shaft, baseY - py * shaft);
  ctx.lineTo(a.x - px * shaft, a.y - py * shaft);
  ctx.closePath();
  ctx.fillStyle = fill;
  ctx.fill();
  ctx.strokeStyle = border;
  ctx.lineWidth = 1.25 * hr;
  ctx.stroke();
}
