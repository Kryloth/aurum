import { useSyncExternalStore } from "react";
import { api, type AccountBook, type AccountSummary, type Tick } from "./api";
import { playClosedChime } from "./sound";

// Live data lives outside React. Only the components that read it re-render when it changes,
// so a new tick no longer redraws the whole page.

type Listener = () => void;

// Runs `start` when the first listener subscribes and the cleanup it returns after the last one leaves.
function createSource(start: (notify: () => void) => () => void) {
  const listeners = new Set<Listener>();
  let stop: (() => void) | null = null;
  const notify = () => { for (const l of listeners) l(); };
  return {
    subscribe(listener: Listener) {
      listeners.add(listener);
      if (listeners.size === 1) stop = start(notify);
      return () => {
        listeners.delete(listener);
        if (listeners.size === 0 && stop) { stop(); stop = null; }
      };
    },
  };
}

// Ticks arrive over /ws/ticks. Listeners hear about them at most once per animation frame.
let tick: Tick | null = null;
let tickLive = false;

const ticks = createSource((notify) => {
  let ws: WebSocket | null = null;
  let retry: ReturnType<typeof setTimeout> | undefined;
  let frame = 0;
  let closed = false;
  const connect = () => {
    const proto = location.protocol === "https:" ? "wss" : "ws";
    ws = new WebSocket(`${proto}://${location.host}/ws/ticks`);
    ws.onopen = () => { tickLive = true; notify(); };
    ws.onmessage = (m) => {
      const msg = JSON.parse(m.data) as Tick | { kind: "closed"; net: number };
      // The backend watches positions itself, so this arrives even when the tab is hidden and its timers are slowed.
      if ("kind" in msg) {
        playClosedChime(msg.net >= 0);
        return;
      }
      const next = msg;
      if (frame) { tick = next; return; }
      tick = next;
      frame = requestAnimationFrame(() => { frame = 0; notify(); });
    };
    ws.onclose = () => {
      // Drop the last tick so disconnected tabs fall back to server-computed profit instead of a frozen price.
      tick = null;
      tickLive = false;
      cancelAnimationFrame(frame);
      frame = 0;
      notify();
      if (!closed) retry = setTimeout(connect, 3000);
    };
  };
  connect();
  return () => {
    closed = true;
    clearTimeout(retry);
    cancelAnimationFrame(frame);
    ws?.close();
  };
});

export const tickSource = {
  subscribe: ticks.subscribe,
  current: () => tick,
};

export function useTick(): Tick | null {
  return useSyncExternalStore(ticks.subscribe, () => tick);
}

export function useTickLive(): boolean {
  return useSyncExternalStore(ticks.subscribe, () => tickLive);
}

// Positions and account, polled from the backend's in-memory cache. A reply that matches the
// last one keeps the old objects, so nothing re-renders while the account stands still.
type Desk = { book: AccountBook | null; acct: AccountSummary | null };
let desk: Desk = { book: null, acct: null };
let deskText = "";
let deskDay = 0;
let deskReload: () => void = () => {};

const DESK_POLL_MS = 200;

const desks = createSource((notify) => {
  let seq = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let stopped = false;
  let inFlight = false;
  const schedule = () => {
    clearTimeout(timer);
    if (!stopped) timer = setTimeout(() => load(false), DESK_POLL_MS);
  };
  const load = (force: boolean) => {
    if (stopped || (inFlight && !force)) return;
    clearTimeout(timer);
    inFlight = true;
    const id = ++seq;
    api.desk(deskDay).then((d) => {
      if (stopped || id !== seq) return;
      const text = JSON.stringify(d);
      if (text === deskText) return;
      deskText = text;
      desk = { book: d.book, acct: d.account };
      notify();
    }).catch(() => {}).finally(() => {
      if (id === seq) {
        inFlight = false;
        schedule();
      }
    });
  };
  deskReload = () => load(true);
  load(false);
  return () => {
    stopped = true;
    clearTimeout(timer);
    deskReload = () => {};
  };
});

/** Positions and account for the day that starts at `dayStart` (local midnight, unix seconds). */
export function useDesk(dayStart: number): Desk {
  // The next poll, at most DESK_POLL_MS away, asks for the new day.
  deskDay = dayStart;
  return useSyncExternalStore(desks.subscribe, () => desk);
}

/** Polls right away, for example after an order was placed or closed. */
export function reloadDesk() {
  deskReload();
}
