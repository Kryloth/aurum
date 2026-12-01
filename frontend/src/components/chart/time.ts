import { TickMarkType, type Time } from "lightweight-charts";

export function lowerBound(arr: number[], v: number): number {
  let lo = 0;
  let hi = arr.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (arr[mid] < v) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

const pad = (n: number) => n.toString().padStart(2, "0");

// lightweight-charts renders UTC; show local time to match the news panels.
export function tickMark(time: Time, type: TickMarkType): string {
  const d = new Date((time as number) * 1000);
  switch (type) {
    case TickMarkType.Year:
      return String(d.getFullYear());
    case TickMarkType.Month:
      return d.toLocaleString(undefined, { month: "short" });
    case TickMarkType.DayOfMonth:
      return String(d.getDate());
    default:
      return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  }
}

export const crosshairTime = (time: Time) =>
  new Date((time as number) * 1000).toLocaleString(undefined, {
    weekday: "short", month: "short", day: "2-digit", hour: "2-digit", minute: "2-digit", hour12: false,
  });
