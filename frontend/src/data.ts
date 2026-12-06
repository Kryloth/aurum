import { useCallback, useEffect, useRef, useState } from "react";
import { api, TF_SECONDS, type Candle, type ChartEvent, type Timeframe } from "./api";

/** Calls `load` now and every `ms`, keeping the latest answer. A failed call keeps the previous one. */
export function usePoll<T>(load: () => Promise<T>, ms: number, deps: unknown[] = []): T | null {
  const [value, setValue] = useState<T | null>(null);
  const loadRef = useRef(load);
  loadRef.current = load;
  useEffect(() => {
    let cancel = false;
    const run = () => loadRef.current().then((v) => { if (!cancel) setValue(v); }).catch(() => {});
    run();
    const id = setInterval(run, ms);
    return () => { cancel = true; clearInterval(id); };
  }, [ms, ...deps]);
  return value;
}

function mergeCandles(cur: Candle[], extra: Candle[]): Candle[] {
  const byTime = new Map(cur.map((c) => [c.time, c]));
  for (const c of extra) byTime.set(c.time, c);
  return [...byTime.values()].sort((a, b) => a.time - b.time);
}

const FIRST_LOAD = 3000;
const OLDER_LOAD = 2000;
const MAX_LOAD = 20000;
const TAIL_REFRESH_MS = 60_000;

/**
 * Candles for one timeframe. `loadOlder` extends to the left when the chart scrolls there;
 * `ensureRange` fetches whatever part of [from, to) is missing, for a shaded day or a closed trade.
 */
export function useCandles(tf: Timeframe) {
  const [candles, setCandles] = useState<Candle[]>([]);
  const [error, setError] = useState<string | null>(null);
  const candlesRef = useRef(candles);
  candlesRef.current = candles;
  const busyOlder = useRef(false);
  const exhausted = useRef(false);
  const asked = useRef(new Set<string>());
  // Bumped on every timeframe change. A reply carrying an older number is for candles no longer shown.
  const generation = useRef(0);

  useEffect(() => {
    let cancelled = false;
    const gen = generation.current + 1;
    generation.current = gen;
    exhausted.current = false;
    asked.current.clear();
    setCandles([]);
    api.candles(tf, { limit: FIRST_LOAD })
      .then((c) => { if (!cancelled) { setCandles(c); setError(null); } })
      .catch((e) => { if (!cancelled) setError(String(e)); });

    // Periodically sync recent bars (and on tab resume) so live-formed bars and background highs/lows stay intact.
    const refreshTail = () => {
      const cur = candlesRef.current;
      if (!cur.length || cancelled) return;
      const step = TF_SECONDS[tf];
      const from = cur[cur.length - 1].time - step * 4;
      api.candles(tf, { from, limit: 1000 })
        .then((fresh) => {
          if (!cancelled && gen === generation.current && fresh.length) {
            setCandles((now) => mergeCandles(now, fresh));
          }
        })
        .catch(() => {});
    };
    const timer = setInterval(refreshTail, TAIL_REFRESH_MS);
    const onVisible = () => { if (!document.hidden) refreshTail(); };
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      cancelled = true;
      clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [tf]);

  const loadOlder = useCallback(() => {
    const cur = candlesRef.current;
    if (busyOlder.current || exhausted.current || !cur.length) return;
    busyOlder.current = true;
    const gen = generation.current;
    api.candles(tf, { to: cur[0].time - 1, limit: OLDER_LOAD })
      .then((older) => {
        if (gen !== generation.current) return;
        if (!older.length) exhausted.current = true;
        else setCandles((now) => mergeCandles(now, older));
      })
      .catch(() => {})
      .finally(() => { busyOlder.current = false; });
  }, [tf]);

  const ensureRange = useCallback((from: number, to: number) => {
    const cur = candlesRef.current;
    if (!cur.length) return;
    const step = TF_SECONDS[tf];
    const needUntil = Math.min(to, Math.floor(Date.now() / 1000)) - step;
    if (cur[0].time <= from + step && cur[cur.length - 1].time >= needUntil) return;
    const key = `${tf}:${from}:${to}`;
    if (asked.current.has(key)) return;
    asked.current.add(key);
    const need = Math.ceil((to - from) / step) + 10;
    const gen = generation.current;
    api.candles(tf, { from, to: to - 1, limit: Math.min(MAX_LOAD, Math.max(need, 50)) })
      .then((extra) => { if (gen === generation.current && extra.length) setCandles((now) => mergeCandles(now, extra)); })
      .catch(() => {});
  }, [tf]);

  return { candles, error, loadOlder, ensureRange };
}

const DAY_S = 86400;
const EVENTS_AHEAD_S = 14 * DAY_S;
const EVENTS_MIN_BACK_S = 35 * DAY_S;
const EVENTS_REFRESH_MS = 300_000;

/**
 * Calendar releases from `since` (rounded down to a day, and at least 35 days back) to two weeks ahead.
 * Moving `since` earlier, as older candles load, fetches the longer range.
 */
export function useEvents(since: number | null): ChartEvent[] {
  const now = Math.floor(Date.now() / 1000);
  const earliest = Math.min(since ?? now, now - EVENTS_MIN_BACK_S);
  const from = Math.floor(earliest / DAY_S) * DAY_S;
  const [events, setEvents] = useState<ChartEvent[]>([]);
  useEffect(() => {
    let cancel = false;
    const load = () => {
      const t = Math.floor(Date.now() / 1000);
      api.events(from, t + EVENTS_AHEAD_S, 1).then((e) => { if (!cancel) setEvents(e); }).catch(() => {});
    };
    load();
    const id = setInterval(load, EVENTS_REFRESH_MS);
    return () => { cancel = true; clearInterval(id); };
  }, [from]);
  return events;
}
