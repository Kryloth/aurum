import { useEffect, useRef, useState } from "react";
import { api, fmtNum, fmtTime, liveAccount, money, placedTitle, positionProfit, quoteOrder, type AccountBook, type AccountSummary, type AccountTrade, type OrderPlan, type Tick } from "../api";
import { cash, marginTone } from "./AccountBar";

const OZ_PER_LOT = 100;
const MAX_ORDERS = 20;
// Minimum pause between arming "Confirm?" and confirming, so an accidental double-click cannot fire a close.
const CONFIRM_GUARD_MS = 400;

function perLotValue(book: AccountBook | null): number {
  if (book?.value_per_lot && book.value_per_lot > 0) return book.value_per_lot;
  if (book?.contract && book.contract > 0) return book.contract;
  return OZ_PER_LOT;
}

function fixed(v: number, digits = 2) {
  return v.toLocaleString(undefined, { minimumFractionDigits: digits, maximumFractionDigits: digits });
}

function ago(ts: number) {
  const s = Math.max(0, Math.floor(Date.now() / 1000) - ts);
  if (s < 3600) return `${Math.max(1, Math.round(s / 60))}m ago`;
  if (s < 86400) return `${Math.floor(s / 3600)}h ${Math.round((s % 3600) / 60)}m ago`;
  return `${Math.floor(s / 86400)}d ago`;
}

function signed(n: number) {
  return n >= 0 ? `+${money(n)}` : `-${money(Math.abs(n))}`;
}

/** Profit as a share of the account's equity right now, e.g. "+0.42%". */
function ofEquity(profit: number | null, equity: number | null) {
  if (profit == null || equity == null || equity <= 0) return null;
  const pct = (profit / equity) * 100;
  return `${pct >= 0 ? "+" : "-"}${fmtNum(Math.abs(pct), 2)}%`;
}

function label(side: string) {
  return side.replace(/(^|\s)\w/g, (c) => c.toUpperCase());
}

function Switch({ on, onToggle, what }: { on: boolean; onToggle: () => void; what: string }) {
  return (
    <button
      type="button"
      className={`switch${on ? " on" : ""}`}
      aria-pressed={on}
      title={on ? `Lock ${what}` : `Unlock ${what}`}
      onClick={(e) => { e.stopPropagation(); onToggle(); }}
    >
      <span className="switch-text">{on ? "Live" : "Locked"}</span>
      <i />
    </button>
  );
}

function Row({ t, tick, perLot, equity, showSymbol, on, onSelect, canClose, onClosed }: {
  t: AccountTrade;
  tick: Tick | null;
  perLot: number;
  equity: number | null;
  showSymbol: boolean;
  on: boolean;
  onSelect: () => void;
  canClose: boolean;
  onClosed: (message: string, failed: boolean) => void;
}) {
  const sell = t.side.startsWith("sell");
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const armedAt = useRef(0);

  useEffect(() => {
    if (!confirm) return;
    const id = setTimeout(() => setConfirm(false), 3000);
    return () => clearTimeout(id);
  }, [confirm]);

  useEffect(() => {
    if (!canClose) setConfirm(false);
  }, [canClose]);

  const close = (e: React.MouseEvent) => {
    e.stopPropagation();
    if (!canClose || busy) return;
    if (!confirm) {
      armedAt.current = performance.now();
      setConfirm(true);
      return;
    }
    if (performance.now() - armedAt.current < CONFIRM_GUARD_MS) return;
    setBusy(true);
    api.closeOrder(t.ticket).then((done) => {
      if (done.warning) {
        onClosed(done.warning, true);
        return;
      }
      onClosed(done.kind === "order"
        ? `Cancelled ${label(t.side)} ${t.volume.toFixed(2)}.`
        : `Closed ${label(t.side)} ${t.volume.toFixed(2)} at ${fmtNum(done.price, 3)}.`, false);
    }).catch((err: Error) => onClosed(err.message, true)).finally(() => { setBusy(false); setConfirm(false); });
  };

  const reach = t.tp > 0 && t.potential && t.potential > 0 && t.profit != null
    ? Math.max(0, Math.min(1, t.profit / t.potential))
    : null;
  const live = tick && t.kind === "position";
  const closeAt = live ? (sell ? tick.ask : tick.bid) : null;
  const toTarget = closeAt != null && t.tp > 0 ? (sell ? closeAt - t.tp : t.tp - closeAt) : null;
  const toStop = closeAt != null && t.sl > 0 ? (sell ? t.sl - closeAt : closeAt - t.sl) : null;
  const perDollar = t.volume * perLot;
  const pct = t.kind === "position" ? ofEquity(t.profit, equity) : null;

  return (
    <li className={`trade ${sell ? "sell" : "buy"}${on ? " on" : ""}`} onClick={onSelect}>
      <div className="trade-top">
        <span className="badge">{sell ? "SELL" : "BUY"}</span>
        <span className="lots">{t.volume.toFixed(2)}</span>
        {t.kind === "order" && <span className="waiting">{label(t.side.replace(/^(buy|sell)\s*/, "")) || "Waiting"}</span>}
        {showSymbol && <span className="sym">{t.symbol}</span>}
        <span className={`pl ${t.profit == null ? "" : t.profit >= 0 ? "tone-up" : "tone-down"}`}>
          {t.profit != null ? signed(t.profit) : "-"}
          {pct && <small className="pl-pct" title="Share of your equity right now">{pct}</small>}
        </span>
      </div>
      <div className="trade-path">
        <div>
          <small>{t.kind === "order" ? "Waits at" : "Entry"}</small>
          <b>{fmtNum(t.price, 3)}</b>
        </div>
        <span className="arrow">→</span>
        <div>
          <small>Target</small>
          <b>{t.tp > 0 ? fmtNum(t.tp, 3) : "None"}</b>
        </div>
        <div className="gain">
          <small>If stopped</small>
          {t.sl > 0 && t.risk != null
            ? <b className={t.risk < 0 ? "tone-down" : "tone-up"} title={t.risk < 0 ? "Estimated loss if the stop triggers. A fast market can fill it a little worse." : "This stop is past the entry, so it locks in a profit."}>{signed(t.risk)}</b>
            : <b className="tone-warn" title="No stop is set, so the loss has no limit.">No stop</b>}
        </div>
        <div className="gain">
          <small>If hit</small>
          <b className="tone-up">{t.potential != null ? signed(t.potential) : "-"}</b>
        </div>
      </div>
      {reach != null && (
        <div className="reach-row">
          <div className="reach"><span style={{ width: `${reach * 100}%` }} /></div>
          <span>{Math.round(reach * 100)}%</span>
        </div>
      )}
      <div className="trade-facts">
        {closeAt != null && <span><small>Closes at</small>{fmtNum(closeAt, 3)} <i>{sell ? "ask" : "bid"}</i></span>}
        {toTarget != null && (
          <span><small>To target</small>{toTarget <= 0 ? <b className="tone-up">reached</b> : `$${fmtNum(toTarget, 2)}`}</span>
        )}
        {toStop != null && (
          <span><small>To stop</small><b className={toStop <= 1 ? "tone-down" : ""}>{toStop <= 0 ? "reached" : `$${fmtNum(toStop, 2)}`}</b></span>
        )}
        <span><small>Per $1</small>{money(perDollar)}</span>
        {tick && <span><small>Spread cost</small>{money((tick.ask - tick.bid) * perDollar)}</span>}
      </div>
      <div className="trade-foot">
        <span>
          {t.source_name && <b className={`who who-${t.source ?? "manual"}`} title={placedTitle(t.source, t.magic)}>{t.source_name}</b>}
          {t.time_utc > 0 && <>{t.source_name ? " · " : ""}{fmtTime(t.time_utc, false)} · {ago(t.time_utc)}</>}
          {" · "}{t.sl > 0 ? `Stop ${fmtNum(t.sl, 3)}` : "No stop"}
          {t.swap !== 0 && <> · Swap {signed(t.swap)}</>}
        </span>
        <button
          type="button"
          className={`close${confirm ? " confirm" : ""}`}
          disabled={!canClose || busy}
          title={canClose ? undefined : "Unlock the list to close orders"}
          onClick={close}
        >
          {busy ? "…" : confirm ? "Confirm?" : t.kind === "order" ? "Cancel" : "Close"}
        </button>
      </div>
    </li>
  );
}

function Band({ kind, title, enabled, onToggle, toggleTitle, value, onValue, armed, price, entry, dollars, count, empty }: {
  kind: "tp" | "sl";
  title: string;
  enabled: boolean;
  onToggle: () => void;
  toggleTitle: string;
  value: string;
  onValue: (value: string) => void;
  armed: boolean;
  price: number | null;
  entry?: number;
  dollars: number | null;
  count: number;
  empty: string;
}) {
  const dist = price != null && entry != null ? price - entry : null;
  const way = dist == null ? "" : dist > 0 ? "Up" : "Down";
  const moved = dist == null ? "" : `$${Math.abs(dist).toLocaleString(undefined, { minimumFractionDigits: 3, maximumFractionDigits: 3 })}`;
  const result = dollars == null ? "" : count > 1 ? `${signed(dollars)} if all ${count} hit` : `${signed(dollars)} if hit`;
  return (
    <div className={`band ${kind}${enabled ? "" : " off"}`}>
      <div className="band-set">
        <span className="field-head">
          <small>{title}</small>
          <button type="button" className={`switch mini${enabled ? " on" : ""}`} aria-pressed={enabled} disabled={!armed} title={toggleTitle} onClick={onToggle}><i /></button>
        </span>
        <div className="input"><em>$</em><input value={value} inputMode="decimal" placeholder="1" disabled={!armed || !enabled} onChange={(e) => onValue(e.target.value)} /></div>
      </div>
      <div className="band-info">
        {dist == null ? (
          <>
            <b className="dim">{entry == null ? "-" : "Off"}</b>
            {entry != null && <span>{empty}</span>}
          </>
        ) : (
          <>
            <b>{fmtNum(price, 3)}</b>
            <span>{way} {moved}</span>
            <span>{result}</span>
          </>
        )}
      </div>
    </div>
  );
}

function OrderTicket({ tick, book, onPlaced }: { tick: Tick | null; book: AccountBook; onPlaced: () => void }) {
  const [side, setSide] = useState<"buy" | "sell">("sell");
  const [lots, setLots] = useState("0.01");
  const [profit, setProfit] = useState("1");
  const [loss, setLoss] = useState("1");
  const [useProfit, setUseProfit] = useState(true);
  const [useLoss, setUseLoss] = useState(true);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const [armed, setArmed] = useState(false);
  const [pick, setPick] = useState<number | "any">(1);
  const [anyCount, setAnyCount] = useState("5");

  const volume = Number(lots);
  const target = Number(profit);
  const stop = Number(loss);
  const count = pick === "any" ? Math.floor(Number(anyCount)) : pick;
  const countOk = Number.isFinite(count) && count >= 1 && count <= MAX_ORDERS;
  const profitOk = !useProfit || (Number.isFinite(target) && target > 0);
  const lossOk = !useLoss || (Number.isFinite(stop) && stop > 0);
  const ready = Number.isFinite(volume) && volume > 0 && profitOk && lossOk && countOk;
  const profitAmount = useProfit ? target : null;
  const lossAmount = useLoss ? stop : null;
  const plan = armed && ready ? quoteOrder(side, volume, profitAmount, lossAmount, tick, book) : null;

  const toggleLoss = () => {
    setUseLoss((on) => {
      if (!on) setLoss(profit);
      return !on;
    });
  };

  const place = async () => {
    if (!armed || !ready || !plan || busy) return;
    const want = count;
    const sendVolume = plan.volume;
    setPick(1);
    setBusy(true);
    setNote(null);
    let filled: OrderPlan[] = [];
    let error: string | null = null;
    try {
      const done = await api.placeOrders(side, sendVolume, profitAmount, lossAmount, want);
      filled = done.filled;
      error = done.error;
    } catch (err) {
      error = (err as Error).message;
    }
    setBusy(false);
    if (filled.length) onPlaced();
    const last = filled[filled.length - 1];
    const each = last ? `${label(last.side)} ${last.volume.toFixed(2)}` : label(side);
    const levels = (p: OrderPlan) => [
      p.tp ? `target ${fmtNum(p.tp, 3)} (${signed(p.profit)})` : "",
      p.sl ? `stop ${fmtNum(p.sl, 3)} (${signed(p.loss)})` : "",
    ].filter(Boolean).join(", ");
    if (filled.length === 1 && !error) {
      setFailed(false);
      setNote(`${each} filled at ${fmtNum(last.price, 3)}. ${levels(last) || "No target or stop."}`);
    } else if (!error && last) {
      setFailed(false);
      const total = filled.reduce((s, p) => s + p.profit, 0);
      const risk = filled.reduce((s, p) => s + p.loss, 0);
      const outcome = [
        useProfit ? `${signed(total)} if every target is hit` : "",
        useLoss ? `${signed(risk)} if every stop is hit` : "",
      ].filter(Boolean).join(". ");
      setNote(`${filled.length} × ${each} filled, from ${fmtNum(filled[0].price, 3)} to ${fmtNum(last.price, 3)}. ${outcome}`);
    } else {
      setFailed(true);
      setNote(filled.length ? `${filled.length} of ${want} filled, then stopped: ${error}` : error);
    }
  };

  return (
    <form className={`ticket ${side}${armed ? "" : " locked"}`} onSubmit={(e) => { e.preventDefault(); place(); }}>
      <div className="card-head">
        <span className="card-title">New order</span>
        <div className="seg-side">
          <button type="button" className={side === "sell" ? "on" : ""} data-side="sell" disabled={!armed} onClick={() => setSide("sell")}>Sell</button>
          <button type="button" className={side === "buy" ? "on" : ""} data-side="buy" disabled={!armed} onClick={() => setSide("buy")}>Buy</button>
        </div>
        <Switch on={armed} onToggle={() => setArmed((v) => !v)} what="new orders" />
      </div>
      <div className="setup">
        <label>
          <small>Lots</small>
          <div className="input"><input value={lots} inputMode="decimal" disabled={!armed} onChange={(e) => setLots(e.target.value)} /><em>lot</em></div>
        </label>
        <div className="count-pick">
          <small>Orders</small>
          <div className="count-opts" role="radiogroup" aria-label="How many orders">
            {[1, 2, 3, 4, 5].map((n) => (
              <button key={n} type="button" role="radio" aria-checked={pick === n} className={pick === n ? "on" : ""} disabled={!armed} onClick={() => setPick(n)}>{n}</button>
            ))}
            <div className={`any${pick === "any" ? " on" : ""}`}>
              <button type="button" role="radio" aria-checked={pick === "any"} disabled={!armed} onClick={() => setPick("any")}>Any</button>
              {pick === "any" && (
                <input
                  value={anyCount}
                  inputMode="numeric"
                  aria-label="Number of orders"
                  disabled={!armed}
                  autoFocus
                  onChange={(e) => setAnyCount(e.target.value.replace(/\D/g, ""))}
                />
              )}
            </div>
          </div>
        </div>
      </div>
      <div className="summary">
        <Band
          kind="tp"
          title="Take profit"
          enabled={useProfit}
          onToggle={() => setUseProfit((v) => !v)}
          toggleTitle={useProfit ? "Turn the profit target off" : "Turn the profit target on"}
          value={profit}
          onValue={setProfit}
          armed={armed}
          price={!plan ? null : plan.tp || null}
          entry={plan?.price}
          dollars={plan?.tp ? plan.profit * count : null}
          count={count}
          empty="No take profit on this order."
        />
        <Band
          kind="sl"
          title="Stop loss"
          enabled={useLoss}
          onToggle={toggleLoss}
          toggleTitle={useLoss ? "Turn the stop off" : "Turn the stop on. It starts at the profit amount."}
          value={loss}
          onValue={setLoss}
          armed={armed}
          price={!plan ? null : plan.sl || null}
          entry={plan?.price}
          dollars={plan?.sl ? plan.loss * count : null}
          count={count}
          empty="No stop loss on this order."
        />
        <div className="basis">
          <span><small>Entry now</small>{" "}{plan ? fmtNum(plan.price, 3) : "-"}</span>
          <span><small>Spread cost</small>{" "}{tick && plan ? money((tick.ask - tick.bid) * plan.volume * perLotValue(book) * count) : "-"}</span>
        </div>
      </div>
      <button type="submit" className="go" disabled={!armed || !ready || !plan || busy}>
        {!armed
          ? "Locked"
          : busy
            ? "Sending…"
            : !countOk
              ? `Choose 1 to ${MAX_ORDERS} orders`
              : `${label(side)} ${count > 1 ? `${count} × ` : ""}${plan ? plan.volume.toFixed(2) : lots}${plan && plan.tp ? ` · ${signed(plan.profit * count)}` : ""}${plan && plan.sl ? ` / ${signed(plan.loss * count)}` : ""}`}
      </button>
      <div className={`note${failed ? " bad" : ""}`}>
        {note ?? (!armed ? "Turn the switch on to place orders." : !tick ? "Waiting for a price from MetaTrader 5." : plan ? "Fills at the market price. A target or stop that is on is set from the fill." : "Enter lots, and turn on the profit target, the stop, or both.")}
      </div>
    </form>
  );
}

function AccountStats({ acct }: { acct: AccountSummary }) {
  const cur = acct.currency;
  const risk = marginTone(acct.margin_level);
  const level = risk === "tone-down" ? "sell" : risk === "tone-warn" ? "cost" : "good";
  const below = (acct.equity ?? 0) - (acct.balance ?? 0);
  return (
    <>
      <div className={`stat ${below < 0 ? "sell" : "price"}`}><small>Equity</small><b>{cash(acct.equity, cur)}</b></div>
      <div className={`stat ${level}`}><small>Free margin</small><b>{cash(acct.margin_free, cur)}</b></div>
      <div className={`stat ${acct.margin_level == null ? "dim" : level}`}>
        <small>Margin level</small>
        <b>{acct.margin_level != null ? `${fmtNum(acct.margin_level, 0)}%` : "-"}</b>
      </div>
      <div className="stat dim"><small>Used margin</small><b>{cash(acct.margin_used, cur)}</b></div>
    </>
  );
}

function BookStats({ positions, tick, perLot, acct }: { positions: AccountTrade[]; tick: Tick | null; perLot: number; acct: AccountSummary | null }) {
  const sells = positions.filter((t) => t.side.startsWith("sell"));
  const buys = positions.filter((t) => t.side.startsWith("buy"));
  const lots = (list: AccountTrade[]) => list.reduce((s, t) => s + t.volume, 0);
  const net = lots(buys) - lots(sells);
  const perDollar = Math.abs(net) * perLot;
  const total = lots(positions);
  const spread = tick ? tick.ask - tick.bid : null;
  const targets = positions.filter((t) => t.potential != null);
  const allHit = targets.reduce((s, t) => s + (t.potential ?? 0), 0);
  const stopped = positions.filter((t) => t.sl > 0 && t.risk != null);
  const allStopped = stopped.reduce((s, t) => s + (t.risk ?? 0), 0);
  const unstopped = positions.length - stopped.length;
  const flat = Math.abs(net) < 1e-9;
  return (
    <div className="book-stats">
      {acct?.connected && <AccountStats acct={acct} />}
      <div className={`stat ${sells.length ? "sell" : "dim"}`}><small>Sells</small><b>{sells.length} · {lots(sells).toFixed(2)} lot</b></div>
      <div className={`stat ${buys.length ? "buy" : "dim"}`}><small>Buys</small><b>{buys.length} · {lots(buys).toFixed(2)} lot</b></div>
      <div className={`stat ${flat ? "dim" : net > 0 ? "buy" : "sell"}`}>
        <small>Net</small>
        <b>{flat ? "Flat" : `${Math.abs(net).toFixed(2)} lot ${net > 0 ? "long" : "short"}`}</b>
      </div>
      <div className={`stat ${flat ? "dim" : "good"}`}>
        <small>Per $1 {flat ? "move" : net > 0 ? "up" : "down"}</small>
        <b>{flat ? money(0) : `+${money(perDollar)}`}</b>
      </div>
      <div className="stat cost">
        <small>Spread</small>
        <b>{spread != null ? `$${fmtNum(spread, 3)}` : "-"}</b>
      </div>
      <div className="stat cost">
        <small>Spread total</small>
        <b>{spread != null ? `-${money(spread * total * perLot)}` : "-"}</b>
      </div>
      {tick && (
        <div className="stat price wide">
          <small>Bid / Ask</small>
          <b><span className="bid">{fixed(tick.bid)}</span> <i>/</i> <span className="ask">{fixed(tick.ask)}</span></b>
        </div>
      )}
      {targets.length > 0 && (
        <div className="stat good half"><small>All targets hit</small><b>{signed(allHit)}</b></div>
      )}
      {positions.length > 0 && (
        <div className={`stat ${stopped.length ? (allStopped < 0 ? "sell" : "good") : "cost"} half`}>
          <small>All stops hit</small>
          <b>
            {stopped.length ? signed(allStopped) : "No stops set"}
            {stopped.length > 0 && unstopped > 0 && <span className="stat-extra"> · {unstopped} with no stop</span>}
          </b>
        </div>
      )}
    </div>
  );
}

function positionNet(t: AccountTrade) {
  return (t.profit ?? 0) + t.swap;
}

function CloseBatch({ trades, kind, floating, canClose, busy, begin, end, onDone }: {
  trades: AccountTrade[];
  kind: "losers" | "winners" | "all";
  floating: number;
  canClose: boolean;
  busy: boolean;
  begin: () => boolean;
  end: () => void;
  onDone: (message: string, failed: boolean) => void;
}) {
  const [confirm, setConfirm] = useState(false);
  const [progress, setProgress] = useState<string | null>(null);
  const armedAt = useRef(0);
  const running = !!progress;

  useEffect(() => {
    if (!confirm) return;
    const id = setTimeout(() => setConfirm(false), 3000);
    return () => clearTimeout(id);
  }, [confirm]);

  useEffect(() => {
    if (!canClose || (busy && !running)) setConfirm(false);
  }, [canClose, busy, running]);

  const run = async () => {
    if (!canClose || busy || running || !trades.length) return;
    if (!confirm) {
      armedAt.current = performance.now();
      setConfirm(true);
      return;
    }
    if (performance.now() - armedAt.current < CONFIRM_GUARD_MS) return;
    if (!begin()) return;
    setConfirm(false);
    const batch = trades.slice();
    setProgress("Closing…");
    let closed = 0;
    let error: string | null = null;
    try {
      const done = await api.closeOrders(batch.map((t) => t.ticket));
      closed = done.closed.length;
      error = done.error;
    } catch (err) {
      error = (err as Error).message;
    } finally {
      setProgress(null);
      end();
    }
    const word = kind === "losers" ? "losing" : "winning";
    if (kind === "all") {
      onDone(error ? `Closed ${closed} of ${batch.length}. ${error}` : `Closed all ${closed}.`, error != null);
    } else {
      const noun = batch.length === 1 ? "position" : "positions";
      onDone(
        error ? `Closed ${closed} of ${batch.length} ${word} ${noun}. ${error}` : `Closed ${closed} ${word} ${closed === 1 ? "position" : "positions"}.`,
        error != null,
      );
    }
  };

  const n = trades.length;
  const word = kind === "losers" ? "losing" : kind === "winners" ? "winning" : "";
  const noun = n === 1 ? "position" : "positions";
  const idle = kind === "all" ? `Close all ${n}` : kind === "losers" ? `Close losers ${n}` : `Close winners ${n}`;
  const title = !canClose
    ? "Unlock the list to close orders"
    : n === 0
      ? (kind === "all" ? "Nothing to close" : `No ${word} positions`)
      : `Close ${kind === "all" ? `all ${n}` : `${n} ${word} ${noun}`} at ${signed(floating)}`;
  return (
    <button
      type="button"
      className={`close-all${kind === "winners" ? " win" : ""}${confirm ? " confirm" : ""}`}
      disabled={!canClose || !n || busy || running}
      title={confirm ? `Click again to ${title.charAt(0).toLowerCase()}${title.slice(1)}` : title}
      onClick={run}
    >
      {progress ? progress.replace(" of ", "/") : confirm ? "Confirm?" : idle}
    </button>
  );
}

export default function OrdersPanel({ book, tick, acct, selected, onSelect, onPlaced }: { book: AccountBook | null; tick: Tick | null; acct: AccountSummary | null; selected: number | null; onSelect: (ticket: number) => void; onPlaced: () => void }) {
  const [canClose, setCanClose] = useState(false);
  const [notice, setNotice] = useState<{ text: string; bad: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const closing = useRef(false);

  useEffect(() => {
    if (!notice) return;
    const id = setTimeout(() => setNotice(null), 6000);
    return () => clearTimeout(id);
  }, [notice]);

  if (!book) return <div className="empty">Reading orders from MetaTrader 5…</div>;
  if (!book.connected) return <div className="empty">MetaTrader 5 is not connected, so orders cannot be read.</div>;
  const { orders } = book;
  const positions = book.positions.map((t) => {
    const profit = positionProfit(t, tick, book);
    return profit === t.profit ? t : { ...t, profit };
  });
  const floating = positions.reduce((sum, p) => sum + (p.profit ?? 0) + p.swap, 0);
  const equity = acct?.connected ? liveAccount(acct, book, tick).equity ?? null : null;
  const floatPct = ofEquity(floating, equity);
  const showSymbol = [...positions, ...orders].some((t) => t.symbol !== book.symbol);
  const onClosed = (text: string, bad: boolean) => {
    setNotice({ text, bad });
    onPlaced();
  };
  const losers = positions.filter((t) => positionNet(t) < 0);
  const winners = positions.filter((t) => positionNet(t) > 0);
  const batchSum = (list: AccountTrade[]) => list.reduce((sum, t) => sum + positionNet(t), 0);
  const beginClose = () => {
    if (closing.current) return false;
    closing.current = true;
    setBusy(true);
    return true;
  };
  const endClose = () => {
    closing.current = false;
    setBusy(false);
  };
  const perLot = perLotValue(book);
  const row = (t: AccountTrade, key: string) => (
    <Row key={key} t={t} tick={t.symbol === book.symbol ? tick : null} perLot={perLot} equity={equity} showSymbol={showSymbol} on={t.ticket === selected} onSelect={() => onSelect(t.ticket)} canClose={canClose && !busy} onClosed={onClosed} />
  );
  return (
    <div className="orders">
      <OrderTicket tick={tick} book={book} onPlaced={onPlaced} />
      <div className={`book-head${canClose ? "" : " locked"}`}>
        <div>
          <span className="count">{positions.length} open{orders.length > 0 && <> · {orders.length} waiting</>}</span>
          {positions.length > 0 && <span className={`float num num-money ${floating >= 0 ? "tone-up" : "tone-down"}`}>{signed(floating)}{floatPct && <small className="pl-pct" title="Share of your equity right now">{floatPct}</small>}</span>}
        </div>
        <div className="book-actions">
          <Switch on={canClose} onToggle={() => setCanClose((v) => !v)} what="closing" />
        </div>
        <div className="close-row">
          <CloseBatch kind="losers" trades={losers} floating={batchSum(losers)} canClose={canClose} busy={busy} begin={beginClose} end={endClose} onDone={onClosed} />
          <CloseBatch kind="winners" trades={winners} floating={batchSum(winners)} canClose={canClose} busy={busy} begin={beginClose} end={endClose} onDone={onClosed} />
          <CloseBatch kind="all" trades={[...positions, ...orders]} floating={floating} canClose={canClose} busy={busy} begin={beginClose} end={endClose} onDone={onClosed} />
        </div>
      </div>
      {(positions.length > 0 || acct?.connected) && <BookStats positions={positions.filter((t) => t.symbol === book.symbol)} tick={tick} perLot={perLot} acct={acct} />}
      {notice && <div className={`book-note${notice.bad ? " bad" : ""}`}>{notice.text}</div>}
      <ul className="trades">
        {positions.length === 0 && orders.length === 0 && <li className="empty">No open orders on this account.</li>}
        {positions.map((t) => row(t, `p${t.ticket}`))}
        {orders.map((t) => row(t, `o${t.ticket}`))}
      </ul>
    </div>
  );
}
