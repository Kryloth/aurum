import { type IChartApiBase, type IPrimitivePaneRenderer, type IPrimitivePaneView, type ISeriesPrimitive, type Logical, type SeriesAttachedParameter, type Time } from "lightweight-charts";
import { logicalOf } from "./waves";

// Weekday cash hours in each city's local time. Sydney is the Pacific session, Tokyo the Asian session.
// Sydney shares a label row with London, and Tokyo with New York: those pairs do not overlap.
const SESSIONS = [
  { tz: "Australia/Sydney", name: "Sydney", startH: 8, endH: 17, rgb: "45, 212, 191", row: 0 },
  { tz: "Asia/Tokyo", name: "Tokyo", startH: 9, endH: 18, rgb: "251, 146, 60", row: 1 },
  { tz: "Europe/London", name: "London", startH: 8, endH: 17, rgb: "200, 16, 46", row: 0 },
  { tz: "America/New_York", name: "New York", startH: 8, endH: 17, rgb: "59, 130, 246", row: 1 },
];
const SESSION_FILL = 0.12;
const SESSION_STRIPE = 0.2;

function zoneParts(timeZone: string, utcMs: number) {
  const parts = Object.fromEntries(new Intl.DateTimeFormat("en-US", {
    timeZone, hourCycle: "h23", weekday: "short",
    year: "numeric", month: "2-digit", day: "2-digit",
    hour: "2-digit", minute: "2-digit", second: "2-digit",
  }).formatToParts(new Date(utcMs)).map((p) => [p.type, p.value]));
  return parts;
}

function zoneOffsetMs(timeZone: string, utcMs: number) {
  const p = zoneParts(timeZone, utcMs);
  const asUtc = Date.UTC(+p.year, +p.month - 1, +p.day, +p.hour % 24, +p.minute, +p.second);
  return asUtc - utcMs;
}

function zonedUtc(timeZone: string, y: number, m: number, d: number, hour: number) {
  const guess = Date.UTC(y, m - 1, d, hour, 0, 0);
  const utc = guess - zoneOffsetMs(timeZone, guess);
  return Math.floor((utc - (zoneOffsetMs(timeZone, utc) - zoneOffsetMs(timeZone, guess))) / 1000);
}

type SessionBand = { start: number; end: number; name: string; rgb: string; row: number };

let sessionCacheKey = "";
let sessionCache: SessionBand[] = [];

function sessionBands(from: number, to: number): SessionBand[] {
  const key = `${Math.floor(from / 3600)}:${Math.floor(to / 3600)}`;
  if (key === sessionCacheKey) return sessionCache;
  const seen = new Set<string>();
  const bands: SessionBand[] = [];
  const day0 = Math.floor(from / 86400) * 86400 - 86400;
  const day1 = Math.floor(to / 86400) * 86400 + 86400;
  for (let day = day0; day <= day1; day += 86400) {
    for (const spec of SESSIONS) {
      const p = zoneParts(spec.tz, (day + 12 * 3600) * 1000);
      const id = `${spec.name}:${p.year}-${p.month}-${p.day}`;
      if (seen.has(id) || p.weekday === "Sat" || p.weekday === "Sun") continue;
      seen.add(id);
      const start = zonedUtc(spec.tz, +p.year, +p.month, +p.day, spec.startH);
      const end = zonedUtc(spec.tz, +p.year, +p.month, +p.day, spec.endH);
      if (end <= from || start >= to) continue;
      bands.push({ start, end, name: spec.name, rgb: spec.rgb, row: spec.row });
    }
  }
  sessionCacheKey = key;
  sessionCache = bands;
  return bands;
}

type SessionSpan = { band: SessionBand; left: number; right: number };

// Split the visible sessions into slices that each have one constant set of open markets.
function sessionSlices(spans: SessionSpan[]): { left: number; right: number; bands: SessionBand[] }[] {
  const xs = [...new Set(spans.flatMap((s) => [s.left, s.right]))].sort((a, b) => a - b);
  const slices: { left: number; right: number; bands: SessionBand[] }[] = [];
  for (let i = 0; i < xs.length - 1; i++) {
    const left = xs[i];
    const right = xs[i + 1];
    if (right <= left) continue;
    const mid = (left + right) / 2;
    const bands = spans.filter((s) => s.left <= mid && mid < s.right).map((s) => s.band).sort((a, b) => a.row - b.row);
    if (!bands.length) continue;
    const prev = slices.at(-1);
    if (prev && prev.right === left && prev.bands.length === bands.length && prev.bands.every((b, j) => b.name === bands[j].name)) {
      prev.right = right;
    } else {
      slices.push({ left, right, bands });
    }
  }
  return slices;
}

const stripeTiles = new Map<string, HTMLCanvasElement>();

function stripeTile(colors: string[], hr: number): HTMLCanvasElement | null {
  const w = Math.max(4, Math.round(6 * hr));
  const key = `${w}:${colors.join("|")}`;
  const cached = stripeTiles.get(key);
  if (cached) return cached;
  const n = colors.length;
  const tile = document.createElement("canvas");
  tile.width = w * n;
  tile.height = w * n;
  const tc = tile.getContext("2d");
  if (!tc) return null;
  for (let i = 0; i < n; i++) {
    tc.fillStyle = `rgba(${colors[i]}, ${SESSION_STRIPE})`;
    for (const k of [-n, 0, n]) {
      const o = (k + i) * w;
      tc.beginPath();
      tc.moveTo(o, n * w);
      tc.lineTo(o + w, n * w);
      tc.lineTo(o + w + n * w, 0);
      tc.lineTo(o + n * w, 0);
      tc.closePath();
      tc.fill();
    }
  }
  stripeTiles.set(key, tile);
  return tile;
}

// Weekday cash-market hours, behind the candles.
export class SessionShade implements ISeriesPrimitive<Time> {
  private chart: IChartApiBase<Time> | null = null;
  private requestUpdate: (() => void) | null = null;
  private times: number[] = [];
  private step = 60;
  private readonly paneViewsList: readonly IPrimitivePaneView[];

  private layout(): { band: SessionBand; left: number; right: number }[] {
    const chart = this.chart;
    const times = this.times;
    if (!chart || times.length < 2) return [];
    const range = chart.timeScale().getVisibleRange();
    if (!range) return [];
    const out: { band: SessionBand; left: number; right: number }[] = [];
    for (const band of sessionBands(range.from as number, range.to as number)) {
      const x1 = chart.timeScale().logicalToCoordinate(logicalOf(times, band.start, this.step) as Logical);
      const x2 = chart.timeScale().logicalToCoordinate(logicalOf(times, band.end, this.step) as Logical);
      if (x1 === null || x2 === null) continue;
      out.push({ band, left: Math.min(x1, x2), right: Math.max(x1, x2) });
    }
    return out;
  }

  constructor() {
    const shade: IPrimitivePaneRenderer = {
      draw: (target) => {
        const spans = this.layout();
        if (!spans.length) return;
        target.useBitmapCoordinateSpace(({ context: ctx, bitmapSize, horizontalPixelRatio: hr }) => {
          const fill = (l: number, r: number, style: string | CanvasPattern) => {
            const a = Math.max(0, Math.round(l * hr));
            const b = Math.min(bitmapSize.width, Math.round(r * hr));
            if (b <= a) return;
            ctx.fillStyle = style;
            ctx.fillRect(a, 0, b - a, bitmapSize.height);
          };
          for (const slice of sessionSlices(spans)) {
            if (slice.bands.length === 1) {
              fill(slice.left, slice.right, `rgba(${slice.bands[0].rgb}, ${SESSION_FILL})`);
              continue;
            }
            const tile = stripeTile(slice.bands.map((b) => b.rgb), hr);
            if (!tile) continue;
            const pattern = ctx.createPattern(tile, "repeat");
            if (!pattern) continue;
            pattern.setTransform(new DOMMatrix().translateSelf(Math.round(slice.left * hr), 0));
            fill(slice.left, slice.right, pattern);
          }
        });
      },
    };
    const names: IPrimitivePaneRenderer = {
      draw: (target) => {
        const spans = this.layout();
        if (!spans.length) return;
        target.useMediaCoordinateSpace(({ context: ctx, mediaSize }) => {
          ctx.font = "600 10px system-ui, sans-serif";
          ctx.textBaseline = "middle";
          ctx.textAlign = "center";
          ctx.lineWidth = 1;
          for (const s of spans) {
            const l = Math.max(0, s.left);
            const r = Math.min(mediaSize.width, s.right);
            if (r - l < 4) continue;
            const y = Math.round(10 + s.band.row * 14) + 0.5;
            const text = s.band.name.toUpperCase();
            const tw = ctx.measureText(text).width;
            const mid = (l + r) / 2;
            const line = `rgba(${s.band.rgb}, 0.75)`;
            ctx.strokeStyle = line;
            ctx.beginPath();
            if (r - l > tw + 24) {
              ctx.moveTo(l, y);
              ctx.lineTo(mid - tw / 2 - 6, y);
              ctx.moveTo(mid + tw / 2 + 6, y);
              ctx.lineTo(r, y);
              ctx.stroke();
              ctx.fillStyle = `rgba(${s.band.rgb}, 1)`;
              ctx.fillText(text, mid, y);
            } else {
              ctx.moveTo(l, y);
              ctx.lineTo(r, y);
              ctx.stroke();
            }
            for (const [x, edge] of [[s.left, l], [s.right, r]] as const) {
              if (x !== edge) continue;
              ctx.beginPath();
              ctx.moveTo(Math.round(x) + 0.5, y - 4);
              ctx.lineTo(Math.round(x) + 0.5, y + 4);
              ctx.stroke();
            }
          }
        });
      },
    };
    this.paneViewsList = [
      { zOrder: () => "bottom", renderer: () => shade },
      { zOrder: () => "top", renderer: () => names },
    ];
  }

  attached(param: SeriesAttachedParameter<Time>): void {
    this.chart = param.chart;
    this.requestUpdate = param.requestUpdate;
  }

  detached(): void {
    this.chart = null;
    this.requestUpdate = null;
  }

  setTimes(times: number[], step: number): void {
    this.times = times;
    this.step = step;
    this.requestUpdate?.();
  }

  paneViews(): readonly IPrimitivePaneView[] {
    return this.paneViewsList;
  }
}
