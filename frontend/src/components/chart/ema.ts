import { type UTCTimestamp } from "lightweight-charts";
import { type Candle } from "../../api";

export interface EmaPoint {
  time: UTCTimestamp;
  value: number;
}

export interface EmaPair {
  ema20: EmaPoint[];
  ema50: EmaPoint[];
  /** Values before the last bar (used to recompute the live forming bar on each tick). */
  prev20: number | null;
  prev50: number | null;
  last20: number | null;
  last50: number | null;
  lastTime: number;
}

export interface EmaRead {
  ema20: number;
  ema50: number;
  dir: "up" | "down" | "flat";
}

export function stepEma(prev: number, price: number, period: number): number {
  const k = 2 / (period + 1);
  return price * k + prev * (1 - k);
}

/** Matches backend analytics._ema (pandas ewm(span=n, adjust=False).mean()). */
export function computeEmaPair(candles: readonly Candle[]): EmaPair {
  if (!candles.length) {
    return { ema20: [], ema50: [], prev20: null, prev50: null, last20: null, last50: null, lastTime: 0 };
  }
  const ema20: EmaPoint[] = new Array(candles.length);
  const ema50: EmaPoint[] = new Array(candles.length);
  let v20 = candles[0].close;
  let v50 = candles[0].close;
  let prev20: number | null = null;
  let prev50: number | null = null;
  for (let i = 0; i < candles.length; i++) {
    const c = candles[i];
    if (i > 0) {
      prev20 = v20;
      prev50 = v50;
      v20 = stepEma(v20, c.close, 20);
      v50 = stepEma(v50, c.close, 50);
    }
    const time = c.time as UTCTimestamp;
    ema20[i] = { time, value: v20 };
    ema50[i] = { time, value: v50 };
  }
  return {
    ema20,
    ema50,
    prev20,
    prev50,
    last20: v20,
    last50: v50,
    lastTime: candles[candles.length - 1].time,
  };
}

/**
 * Projects higher-timeframe EMA20/50 (e.g. M15) onto lower-timeframe chart candles (e.g. M1).
 * Each chart bar gets the EMA of the M15 bar covering it (no lookahead into future M15 bars).
 */
export function projectHigherEma(
  bars: readonly Candle[],
  higher: readonly Candle[],
  higherStep: number,
): { ema20: EmaPoint[]; ema50: EmaPoint[]; base: EmaPair } {
  const base = computeEmaPair(higher);
  if (!bars.length || !higher.length) {
    return { ema20: [], ema50: [], base };
  }
  const out20: EmaPoint[] = [];
  const out50: EmaPoint[] = [];
  let j = 0;
  for (const b of bars) {
    const bucket = Math.floor(b.time / higherStep) * higherStep;
    while (j + 1 < higher.length && higher[j + 1].time <= bucket) {
      j += 1;
    }
    if (higher[j].time > bucket) continue;
    const time = b.time as UTCTimestamp;
    out20.push({ time, value: base.ema20[j].value });
    out50.push({ time, value: base.ema50[j].value });
  }
  return { ema20: out20, ema50: out50, base };
}

/** Evaluates live EMA20/50 direction given a precomputed EmaPair and an optional live bid tick. */
export function liveEmaRead(
  pair: EmaPair | null,
  step: number,
  liveBid?: number,
  liveTime?: number,
): EmaRead | null {
  if (!pair || pair.last20 == null || pair.last50 == null) return null;
  let ema20 = pair.last20;
  let ema50 = pair.last50;
  if (liveBid != null && liveTime != null) {
    const barTime = Math.floor(liveTime / step) * step;
    if (barTime === pair.lastTime && pair.prev20 != null && pair.prev50 != null) {
      ema20 = stepEma(pair.prev20, liveBid, 20);
      ema50 = stepEma(pair.prev50, liveBid, 50);
    } else if (barTime > pair.lastTime) {
      ema20 = stepEma(pair.last20, liveBid, 20);
      ema50 = stepEma(pair.last50, liveBid, 50);
    }
  }
  const diff = ema20 - ema50;
  const dir: EmaRead["dir"] = Math.abs(diff) < 0.01 ? "flat" : diff > 0 ? "up" : "down";
  return { ema20, ema50, dir };
}
