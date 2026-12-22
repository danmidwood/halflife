// Turning the server's numbers into something readable.
//
// Formatting only. Nothing here decides what a value is, just how it looks:
// how many decimals, which unit the substance is displayed in, how long ago
// something was.

import type { Unit } from "./api";

/** What the big number on the header is showing. Tapping it cycles. */
export type View = "concentration" | "amount" | "effect";

export const VIEWS: View[] = ["concentration", "amount", "effect"];

export function nextView(view: View): View {
  return VIEWS[(VIEWS.indexOf(view) + 1) % VIEWS.length];
}

/** Every amount is stored in milligrams; a substance chooses how it reads. */
export function fromMg(mg: number, unit: Unit): number {
  if (unit === "ug") return mg * 1000;
  if (unit === "g") return mg / 1000;
  return mg;
}

export function toMg(value: number, unit: Unit): number {
  if (unit === "ug") return value / 1000;
  if (unit === "g") return value * 1000;
  return value;
}

/** Enough decimals to see a change, few enough to read at a glance. */
export function decimals(view: View): number {
  if (view === "effect") return 0;
  if (view === "amount") return 2;
  return 1;
}

export function unitLabel(view: View, substanceUnit: Unit): string {
  if (view === "effect") return "%";
  if (view === "amount") return substanceUnit;
  return "ng/mL";
}

export function caption(view: View): string {
  return view === "effect" ? "Receptor occupancy" : "In bloodstream";
}

/** The headline number, or a dash when there is nothing to show: the
 *  concentration and the effect both need a body weight. */
export function headline(value: number | null, view: View, unit: Unit): string {
  if (value === null || !Number.isFinite(value)) return "—";
  const shown = view === "amount" ? fromMg(value, unit) : value;
  return shown.toLocaleString(undefined, {
    minimumFractionDigits: decimals(view),
    maximumFractionDigits: decimals(view),
  });
}

/** "just now", "41m", "3h 07m": the shape NicTak used on its stats tile. */
export function since(iso: string | null, now: Date = new Date()): string {
  if (!iso) return "—";
  const minutes = Math.floor((now.getTime() - new Date(iso).getTime()) / 60000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  return `${hours}h ${String(minutes % 60).padStart(2, "0")}m`;
}

/** "just now", "41m ago": how old what's on screen is, for when it isn't
 *  being refreshed. */
export function ago(iso: string | null, now: Date = new Date()): string {
  const passed = since(iso, now);
  return passed === "just now" || passed === "—" ? passed : `${passed} ago`;
}

/** A dose's own time, for the recent list: "09:57" today, "Mon 09:57"
 *  this week, "21 Dec 09:57" before that. */
export function doseTime(iso: string, now: Date = new Date()): string {
  const at = new Date(iso);
  const time = at.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  const days = Math.floor((startOfDay(now).getTime() - startOfDay(at).getTime()) / 86400000);
  if (days === 0) return time;
  if (days === 1) return `Yesterday ${time}`;
  if (days < 7) return `${at.toLocaleDateString(undefined, { weekday: "short" })} ${time}`;
  return `${at.toLocaleDateString(undefined, { day: "numeric", month: "short" })} ${time}`;
}

export function startOfDay(date: Date): Date {
  const start = new Date(date);
  start.setHours(0, 0, 0, 0);
  return start;
}

/** A dose's size, as the dose sheet and the log button show it. */
export function amountLabel(mg: number, unit: Unit): string {
  const value = fromMg(mg, unit);
  const text = value.toLocaleString(undefined, { maximumFractionDigits: value < 1 ? 3 : 2 });
  return `${text} ${unit}`;
}

/** "22 Dec, 14:33": a weight's moment, where the day is the point of it
 *  and "today" would hide what you need to see. */
export function dateTime(iso: string): string {
  const at = new Date(iso);
  const day = at.toLocaleDateString(undefined, { day: "numeric", month: "short" });
  return `${day}, ${at.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}`;
}

/** "45 min", "1 h 30 min", "8 h": a release time as someone would say it. */
export function duration(minutes: number): string {
  if (minutes < 60) return `${Math.round(minutes)} min`;
  const hours = Math.floor(minutes / 60);
  const rest = Math.round(minutes % 60);
  return rest === 0 ? `${hours} h` : `${hours} h ${rest} min`;
}

/** The substance's colour, see-through: the chart's fills and ticks. */
export function alpha(hex: string, fraction: number): string {
  const value = parseInt(hex.slice(1), 16);
  return `rgb(${(value >> 16) & 0xff} ${(value >> 8) & 0xff} ${value & 0xff} / ${fraction})`;
}

/** Lighter or darker than the substance's own colour, for the log
 *  button's gradient. `amount` is a fraction: positive lightens. */
export function shade(hex: string, amount: number): string {
  const value = parseInt(hex.slice(1), 16);
  const channel = (shift: number) => {
    const part = (value >> shift) & 0xff;
    const moved = amount >= 0 ? part + (255 - part) * amount : part * (1 + amount);
    return Math.round(Math.min(255, Math.max(0, moved)));
  };
  return `rgb(${channel(16)} ${channel(8)} ${channel(0)})`;
}
