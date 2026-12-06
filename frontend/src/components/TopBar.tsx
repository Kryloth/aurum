import { useEffect, useRef, useState } from "react";
import {
  fmtNum, fmtTime, money, TF_SECONDS,
  type AccountBook, type AccountSummary, type ChartSpan, type McpLink, type Outlook, type Snapshot, type Tick, type Timeframe,
} from "../api";
import { useTick, useTickLive } from "../live";
import AccountBar from "./AccountBar";
import MarketFlow from "./MarketFlow";
import SpreadPop from "./SpreadPop";
import { type EmaPair, liveEmaRead } from "./chart/ema";

export const TIMEFRAMES: { tf: Timeframe; label: string }[] = [
  { tf: "M1", label: "1m" }, { tf: "M5", label: "5m" }, { tf: "M15", label: "15m" }, { tf: "M30", label: "30m" },
  { tf: "H1", label: "1h" }, { tf: "H4", label: "4h" }, { tf: "D1", label: "1D" },
];
const TF_WORDS: Record<Timeframe, string> = {
  M1: "1 minute", M5: "5 minutes", M15: "15 minutes", M30: "30 minutes", H1: "1 hour", H4: "4 hours", D1: "1 day",
};

function McpButton({ link }: { link: McpLink | null }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", close);
    return () => document.removeEventListener("mousedown", close);
  }, [open]);
  const connected = link?.connected === true;
  return (
    <div className="ind" ref={ref}>
      <button
        type="button"
        className={connected ? "on" : ""}
        onClick={() => setOpen((v) => !v)}
        title={connected ? "The AI data connection is live" : "The AI data connection is not running"}
      >
        <span className={`live ${connected ? "on" : ""}`} />
        MCP
      </button>
      {open && (
        <div className="ind-menu">
          <p><b>{connected ? "Connected" : "Not connected"}</b></p>
          <p className="muted">
            {connected
              ? "Cursor has the gold data server open, so an AI chat can read prices and news from here."
              : "Cursor has not started the gold data server. Enable gold-mcp in Cursor’s MCP settings, then start a chat that can use it."}
          </p>
          {link?.last_seen_utc != null && <p className="muted">Last seen {fmtTime(link.last_seen_utc, false)}</p>}
        </div>
      )}
    </div>
  );
}

function EmaButton({
  tf, showEma, showM15Ema, onToggleEma, onToggleM15Ema, chartEma, m15Ema, tick,
}: {
  tf: Timeframe;
  showEma: boolean;
  showM15Ema: boolean;
  onToggleEma: () => void;
  onToggleM15Ema: () => void;
  chartEma: EmaPair | null;
  m15Ema: EmaPair | null;
  tick: Tick | null;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", close);
    return () => document.removeEventListener("mousedown", close);
  }, [open]);

  const lowerTf = tf === "M1" || tf === "M5";
  const tfLabel = TIMEFRAMES.find((t) => t.tf === tf)?.label ?? tf;
  const m15 = liveEmaRead(m15Ema, TF_SECONDS.M15, tick?.bid, tick?.time_utc);
  const cur = liveEmaRead(chartEma, TF_SECONDS[tf], tick?.bid, tick?.time_utc);
  const active = showEma || (lowerTf && showM15Ema);
  const dirClass = m15?.dir === "up" ? "tone-up" : m15?.dir === "down" ? "tone-down" : "muted";
  const dirArrow = m15?.dir === "up" ? "▲" : m15?.dir === "down" ? "▼" : "·";

  let cue: string | null = null;
  if (lowerTf && m15 && cur && m15.dir !== "flat" && cur.dir !== "flat") {
    if (m15.dir === "up" && cur.dir === "down") cue = `${tfLabel} pullback inside 15m uptrend (buy-dip zone)`;
    else if (m15.dir === "down" && cur.dir === "up") cue = `${tfLabel} bounce inside 15m downtrend (sell-bounce zone)`;
    else if (m15.dir === "up") cue = `15m and ${tfLabel} both pointing up`;
    else cue = `15m and ${tfLabel} both pointing down`;
  }

  return (
    <div className="ind" ref={ref}>
      <button
        type="button"
        className={active ? "on" : ""}
        onClick={() => setOpen((v) => !v)}
        title="EMA 20 / 50 overlay and 15m trend filter"
      >
        EMA
        {m15 && <span className={`ema-pill ${dirClass}`}>15m {dirArrow}</span>}
      </button>
      {open && (
        <div className="ind-menu ema-menu">
          <p><b>EMA 20 / 50 overlay</b></p>
          <label className="ema-toggle">
            <input type="checkbox" checked={showEma} onChange={onToggleEma} />
            <span>{tfLabel} EMA 20 / 50 <small className="muted">(solid)</small></span>
          </label>
          {lowerTf && (
            <label className="ema-toggle">
              <input type="checkbox" checked={showM15Ema} onChange={onToggleM15Ema} />
              <span>15m EMA 20 / 50 <small className="muted">(dashed)</small></span>
            </label>
          )}
          {m15 && (
            <div className="ema-read">
              <div>
                <span className="muted">15m trend</span>
                <b className={dirClass}>{m15.dir === "up" ? "Up ▲" : m15.dir === "down" ? "Down ▼" : "Flat"}</b>
              </div>
              <div className="muted">
                EMA20 {fmtNum(m15.ema20, 2)} · EMA50 {fmtNum(m15.ema50, 2)}
              </div>
            </div>
          )}
          {lowerTf && cur && (
            <div className="ema-read">
              <div>
                <span className="muted">{tfLabel} trend</span>
                <b className={cur.dir === "up" ? "tone-up" : cur.dir === "down" ? "tone-down" : "muted"}>
                  {cur.dir === "up" ? "Up ▲" : cur.dir === "down" ? "Down ▼" : "Flat"}
                </b>
              </div>
              <div className="muted">
                EMA20 {fmtNum(cur.ema20, 2)} · EMA50 {fmtNum(cur.ema50, 2)}
              </div>
            </div>
          )}
          {cue && <p className="ema-cue">{cue}</p>}
        </div>
      )}
    </div>
  );
}

function Legend({ showEma, showM15Ema }: { showEma: boolean; showM15Ema: boolean }) {
  return (
    <div className="legend">
      <span><i className="c-up" /> price went up</span>
      <span><i className="c-down" /> price went down</span>
      {showEma && <span><i className="ema-20" /> EMA 20</span>}
      {showEma && <span><i className="ema-50" /> EMA 50</span>}
      {showM15Ema && <span><i className="ema-m15" /> 15m EMA</span>}
      <span><i className="m-big" /> big news</span>
      <span><i className="m-med" /> medium news</span>
      <span title="Pacific session, 08:00–17:00 Sydney time"><i className="s-syd" /> Sydney</span>
      <span title="Asian session, 09:00–18:00 Tokyo time"><i className="s-tyo" /> Tokyo</span>
      <span title="08:00–17:00 London time"><i className="s-lon" /> London</span>
      <span title="08:00–17:00 New York time"><i className="s-ny" /> New York</span>
      <span title="Two sessions open at once"><i className="s-overlap" /> overlap</span>
      <span title="Profit for the selected order if price hits this level"><i className="tp-pot" /> potential</span>
      <span><i className="o-line" /> your order</span>
      <span><i className="ask-line" /> buy price (ask)</span>
      <span className="muted">Click a marked candle to see what happened</span>
    </div>
  );
}

export interface Periods {
  dayStart: number;
  weekStart: number;
  todayKey: string;
  weekKey: string;
}

/** The price strip, account chips and timeframe buttons. The only part of the page that follows every tick. */
export default function TopBar({
  tf, onTf, snapshot, outlook, anchors, periods, spanKey, onPickSpan, mcp, book, acct,
  showEma, showM15Ema, onToggleEma, onToggleM15Ema, chartEma, m15Ema, onShowOrders, onShowOutlook,
}: {
  tf: Timeframe;
  onTf: (tf: Timeframe) => void;
  snapshot: Snapshot | null;
  outlook: Outlook | null;
  anchors: { todayOpen: number; weekOpen: number } | null;
  periods: Periods;
  spanKey: string | null;
  onPickSpan: (span: ChartSpan) => void;
  mcp: McpLink | null;
  book: AccountBook | null;
  acct: AccountSummary | null;
  showEma: boolean;
  showM15Ema: boolean;
  onToggleEma: () => void;
  onToggleM15Ema: () => void;
  chartEma: EmaPair | null;
  m15Ema: EmaPair | null;
  onShowOrders: () => void;
  onShowOutlook: () => void;
}) {
  const tick = useTick();
  const live = useTickLive();
  const price = tick?.bid ?? snapshot?.price;
  const ch24 = snapshot?.change?.["24h"];
  const { dayStart, weekStart, todayKey, weekKey } = periods;
  const todayChange = anchors && price != null ? price - anchors.todayOpen : null;
  const weekChange = anchors && price != null ? price - anchors.weekOpen : null;

  return (
    <header className="topbar">
      <div className="top-row">
        <div className="symbol" title="Gold price in US dollars per ounce, from your MetaTrader 5 broker">
          <span className={`live ${live ? "on" : ""}`} title={live ? "Live prices from MT5" : "Not connected to MT5"} />
          Gold (XAUUSD)
        </div>
        <div className="price num num-price">{money(price)}</div>
        {ch24 != null && (
          <div className={ch24 >= 0 ? "tone-up" : "tone-down"} title="Change compared with 24 hours ago">
            {ch24 >= 0 ? "up" : "down"} <span className="num num-chg">{money(Math.abs(ch24))}</span> in 24h
          </div>
        )}
        {todayChange != null && (
          <button
            type="button"
            className={`chg ${todayChange >= 0 ? "up" : "down"} ${spanKey === todayKey ? "on" : ""}`}
            title="Since local midnight. Click to shade today on the chart."
            onClick={() => onPickSpan({
              key: todayKey, label: "Today", start: dayStart, end: dayStart + 86400, up: todayChange >= 0, today: true,
            })}
          >
            Today <span className="num num-chg">{todayChange >= 0 ? "+" : "-"}{money(Math.abs(todayChange))}</span>
          </button>
        )}
        {weekChange != null && (
          <button
            type="button"
            className={`chg ${weekChange >= 0 ? "up" : "down"} ${spanKey === weekKey ? "on" : ""}`}
            title="Since Monday. Click to shade this week on the chart."
            onClick={() => onPickSpan({
              key: weekKey, label: "This week", start: weekStart, end: weekStart + 7 * 86400, up: weekChange >= 0, today: true,
            })}
          >
            Week <span className="num num-chg">{weekChange >= 0 ? "+" : "-"}{money(Math.abs(weekChange))}</span>
          </button>
        )}
        {tick && <SpreadPop tick={tick} />}
        <AccountBar acct={acct} book={book} tick={tick} onShowOrders={onShowOrders} />
        <MarketFlow />
        {outlook && !outlook.error && (
          <button className="outlook-chip" onClick={onShowOutlook} title="Click for an explanation">
            Next 4 hours: likely {money(outlook.likely_low)} - {money(outlook.likely_high)}
          </button>
        )}
        <div className="tfs" title="How much time each candle on the chart covers">
          <McpButton link={mcp} />
          <EmaButton
            tf={tf}
            showEma={showEma}
            showM15Ema={showM15Ema}
            onToggleEma={onToggleEma}
            onToggleM15Ema={onToggleM15Ema}
            chartEma={chartEma}
            m15Ema={m15Ema}
            tick={tick}
          />
          <span className="muted">Each candle =</span>
          {TIMEFRAMES.map((t) => (
            <button key={t.tf} className={t.tf === tf ? "active" : ""} onClick={() => onTf(t.tf)} title={TF_WORDS[t.tf]}>{t.label}</button>
          ))}
        </div>
      </div>
      <Legend showEma={showEma} showM15Ema={showM15Ema && (tf === "M1" || tf === "M5")} />
    </header>
  );
}
