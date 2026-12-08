/**
 * The interface's link to the Rust side: commands and the `live` event, with the shapes they carry.
 * Outside the app, development builds can run on sample data instead (`?mock=1`).
 */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import { report } from "./dom";

export interface Tick {
  value: number;
  label: string;
}

export interface Point {
  slot: number;
  label: string;
  down: number;
  up: number;
  down_text: string;
  up_text: string;
  total_text: string | null;
}

export interface Chart {
  slots: number;
  points: Point[];
  x_marks: { slot: number; label: string }[];
  y_ticks: Tick[];
  summary: string;
}

export interface Heatmap {
  rows: { day: string; cells: { level: number; label: string; value_text: string }[] }[];
  hours: string[];
  summary: string;
}

export interface Total {
  rx: number;
  tx: number;
  total_text: string;
  rx_text: string;
  tx_text: string;
}

export interface Insight {
  /** An SF Symbol name. */
  symbol: string;
  title: string;
  detail: string;
  tone: "neutral" | "good" | "warning";
}

export interface Overview {
  today: Total;
  week: Total;
  week_daily_average_text: string;
  month: Total;
  month_limit: LimitUse | null;
  peak: { rate_text: string; hour_text: string } | null;
  daily: Chart;
  top_apps: AppRow[];
  insights: Insight[];
}

/** One app's bytes over a period. */
export interface AppRow {
  app: string;
  rx: number;
  tx: number;
  total: number;
  total_text: string;
  rx_text: string;
  tx_text: string;
}

export interface LimitUse {
  fraction: number;
  percent_text: string;
  limit_text: string;
}

export interface Popover {
  today: Total;
  month: Total;
  month_limit: LimitUse | null;
  costly: { detail: string; apps: { app: string; total_text: string }[] } | null;
  apps: AppRow[];
  throttle_on: boolean;
  throttle_text: string;
}

export interface AppList {
  subtitle: string;
  rows: {
    app: string;
    rx_text: string;
    tx_text: string;
    total_text: string;
    share: number;
    share_text: string;
    over_budget: boolean;
  }[];
}

export interface Budget {
  period: "day" | "month";
  /** The limit in `unit`. */
  limit: number;
  unit: "gb" | "mb";
  progress_text: string;
  fraction: number;
  over: boolean;
}

export interface Detail {
  app: string;
  total_text: string;
  rx_text: string;
  tx_text: string;
  daily: Chart;
  hourly: Chart;
  budget: Budget | null;
}

export interface Activity {
  day: string;
  title: string;
  is_today: boolean;
  previous: string;
  next: string | null;
  usage_subtitle: string;
  hourly: Chart;
  peak_down_text: string | null;
  peak_up_text: string | null;
  peaks: Chart;
  heatmap: Heatmap;
}

export interface Choices {
  menu_bar_style: string;
  speed_in_bits: boolean;
  daily_limit_gb: number;
  monthly_limit_gb: number;
  daily_limit_unit: string;
  monthly_limit_unit: string;
  appearance: string;
  auto_update: boolean;
  scan_devices: boolean;
  throttle_down_mbps: number;
  throttle_up_mbps: number;
}

export interface Settings {
  choices: Choices;
  budgets: { app: string; text: string }[];
  throttle_on: boolean;
  open_at_login: boolean;
}

export interface Devices {
  subtitle: string;
  scanned_text: string | null;
  scanning: boolean;
  blocked: boolean;
  rows: {
    mac: string;
    name: string;
    label: string;
    badge: string | null;
    /** An SF Symbol name. */
    symbol: string;
    online: boolean;
    ip: string;
    first_seen_text: string;
    last_seen_text: string;
  }[];
}

export interface SpeedTests {
  running: boolean;
  download: { value: string; caption: string };
  upload: { value: string; caption: string };
  latency_text: string;
  responsiveness_text: string;
  chart: Chart | null;
  chart_hint: string | null;
  results: { date_text: string; down_text: string; up_text: string; latency_text: string }[];
}

export interface Live {
  down_text: string;
  up_text: string;
  apps: { app: string; down_text: string; up_text: string }[];
  revision: number;
  problem: string | null;
}

export interface Device {
  phone: boolean;
  /** A Windows PC, which lacks the features that need macOS and its pictures. */
  windows: boolean;
}

/** Where the interface gets its data. */
export interface Backend {
  call<T>(command: string, args?: Record<string, unknown>): Promise<T>;
  onLive(handler: (live: Live) => void): Promise<void>;
  /** Calls `handler` with a screen's name when the popover asks the dashboard to show it. */
  onNavigate(handler: (screen: string) => void): Promise<void>;
  /** Calls `handler` when the popover's window is shown (`true`) or about to hide (`false`), and once at the start. */
  onPopoverShown(handler: (shown: boolean) => void): Promise<void>;
}

const app: Backend = {
  call: invoke,
  onLive: async (handler) => {
    await listen<Live>("live", (event) => handler(event.payload));
  },
  onNavigate: async (handler) => {
    await listen<string>("navigate", (event) => handler(event.payload));
  },
  onPopoverShown: async (handler) => {
    await listen<boolean>("popover", (event) => handler(event.payload));
    handler(document.visibilityState === "visible");
  },
};

let backend = app;

/** Picks the backend. Sample data is only reachable outside the app, in a non-production build, with `?mock=1`. */
export async function connect(): Promise<void> {
  if (
    import.meta.env.MODE !== "production" &&
    !("__TAURI_INTERNALS__" in window) &&
    new URLSearchParams(location.search).get("mock") === "1"
  ) {
    backend = (await import("./mock")).mock;
  }
}

/** Runs a command on the Rust side. */
export function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  return backend.call<T>(command, args);
}

/** Subscribes to live readings. */
export function onLive(handler: (live: Live) => void): Promise<void> {
  return backend.onLive(handler);
}

/** Subscribes to the popover's requests for a screen. */
export function onNavigate(handler: (screen: string) => void): Promise<void> {
  return backend.onNavigate(handler);
}

/** Subscribes to the popover's window being shown and starting to close. */
export function onPopoverShown(handler: (shown: boolean) => void): Promise<void> {
  return backend.onPopoverShown(handler);
}

/** Runs a command that changes something and shows its error, if any, in the alert banner. */
export async function act(command: string, args: Record<string, unknown>): Promise<void> {
  try {
    await call(command, args);
    report("action", null);
  } catch (error) {
    report("action", String(error));
  }
}
