/**
 * Fixed sample data for checking the interface in a plain browser (`?mock=1`). Development only:
 * `api.ts` loads this module only outside production builds, so it is not part of the app. Its numbers
 * and their formatting are stand-ins for what the Rust side sends.
 */
import type {
  Activity,
  AppList,
  Backend,
  Chart,
  Detail,
  Devices,
  Heatmap,
  Live,
  Overview,
  Point,
  Popover,
  Settings,
  SpeedTests,
  Tick,
} from "./api";

const MB = 1 << 20;
const GB = 1 << 30;
const TODAY = Date.UTC(2026, 11, 4);
const DAY_MS = 86_400_000;
const NOW_HOUR = 14;
const QUERY = new URLSearchParams(location.search);

/** A repeatable number from 0 to 1 for each seed. */
function noise(seed: number): number {
  const wave = Math.sin(seed * 12.9898) * 43758.5453;
  return wave - Math.floor(wave);
}

function scaled(value: number, units: string[], base: number): string {
  let unit = 0;
  while (value >= base && unit < units.length - 1) {
    value /= base;
    unit += 1;
  }
  return `${unit === 0 || value >= 100 ? value.toFixed(0) : value.toFixed(1)} ${units[unit]}`;
}

const bytes = (value: number) => scaled(value, ["B", "KB", "MB", "GB"], 1024);
const rate = (value: number) => scaled(value * 8, ["bps", "Kbps", "Mbps", "Gbps"], 1000);

function ticks(highest: number, units: string[], base: number, perUnit: number): Tick[] {
  let unit = 0;
  let value = Math.max(highest * perUnit, 1);
  while (value >= base && unit < units.length - 1) {
    value /= base;
    unit += 1;
  }
  const step = [0.25, 0.5, 1, 2, 2.5, 5, 10, 20, 25, 50, 100, 200, 250].find((size) => size * 4 >= value) ?? 500;
  return [0, 1, 2, 3, 4].map((count) => ({
    value: (count * step * base ** unit) / perUnit,
    label: count === 0 ? "0" : `${count * step} ${units[unit]}`,
  }));
}

function usagePoint(slot: number, label: string, down: number, up: number): Point {
  return { slot, label, down, up, down_text: bytes(down), up_text: bytes(up), total_text: bytes(down + up) };
}

function usageChart(points: Point[], x_marks: Chart["x_marks"], span: string): Chart {
  const highest = Math.max(...points.map((point) => point.down + point.up));
  const total = points.reduce((sum, point) => sum + point.down + point.up, 0);
  return {
    slots: points.length,
    points,
    x_marks,
    y_ticks: ticks(highest, ["B", "KB", "MB", "GB"], 1024, 1),
    summary: `${bytes(total)} ${span}.`,
  };
}

function dayText(daysAgo: number, options: Intl.DateTimeFormatOptions): string {
  return new Date(TODAY - daysAgo * DAY_MS).toLocaleDateString("en-GB", { ...options, timeZone: "UTC" });
}

function hourText(hour: number): string {
  return `${hour % 12 || 12} ${hour % 24 < 12 ? "AM" : "PM"}`;
}

function daily(scale: number): Chart {
  const points = Array.from({ length: 30 }, (_, slot) => {
    const share = slot === 29 ? 0.4 : 0.6 + noise(slot + scale) * 0.8;
    return usagePoint(
      slot,
      dayText(29 - slot, { weekday: "short", day: "numeric", month: "short" }),
      Math.round(3.2 * GB * scale * share),
      Math.round(0.9 * GB * scale * share * (0.5 + noise(slot * 7))),
    );
  });
  const marks = [0, 5, 10, 15, 20, 25].map((slot) => ({
    slot,
    label: dayText(29 - slot, { day: "numeric", month: "short" }),
  }));
  return usageChart(points, marks, "in the last 30 days");
}

const hourMarks = [0, 3, 6, 9, 12, 15, 18, 21].map((slot) => ({ slot, label: hourText(slot) }));

function hourly(scale: number, lastHour: number): Chart {
  const points = Array.from({ length: 24 }, (_, hour) => {
    const busy = hour > lastHour ? 0 : (hour < 6 ? 0.08 : 0.5) + noise(hour + scale * 3) * 0.6;
    return usagePoint(
      hour,
      `${hourText(hour)} – ${hourText(hour + 1)}`,
      Math.round(260 * MB * scale * busy),
      Math.round(60 * MB * scale * busy * noise(hour * 5)),
    );
  });
  return usageChart(points, hourMarks, "on Friday, 4 December");
}

function ratePoint(slot: number, label: string, down: number, up: number): Point {
  return { slot, label, down, up, down_text: rate(down), up_text: rate(up), total_text: null };
}

function rateChart(slots: number, points: Point[], x_marks: Chart["x_marks"], summary: string): Chart {
  const highest = Math.max(1, ...points.map((point) => Math.max(point.down, point.up)));
  return { slots, points, x_marks, y_ticks: ticks(highest, ["bps", "Kbps", "Mbps", "Gbps"], 1000, 8), summary };
}

function liveChart(): Chart {
  const points = Array.from({ length: 150 }, (_, slot) => {
    const second = slot * 2;
    const clock = `2:${String(51 + Math.floor(second / 60)).padStart(2, "0")}:${String(second % 60).padStart(2, "0")} PM`;
    const swell = 0.35 + 0.65 * Math.abs(Math.sin(slot / 21));
    return ratePoint(
      slot,
      clock,
      Math.round(3_400_000 * swell * (0.7 + noise(slot) * 0.6)),
      Math.round(180_000 * (0.5 + noise(slot + 400))),
    );
  });
  const marks = [1, 2, 3, 4].map((minute) => ({ slot: minute * 30, label: `2:${51 + minute} PM` }));
  return rateChart(150, points, marks, "Now download 8.3 Mbps, upload 1.6 Mbps.");
}

/** The last minute of the live chart, as the menu bar popover shows it. */
function recentChart(): Chart {
  const live = liveChart();
  const points = live.points.slice(-30).map((point, slot) => ({ ...point, slot }));
  const peak = Math.max(...points.map((point) => Math.max(point.down, point.up)));
  const marks = [
    { slot: 0, label: "1 min ago" },
    { slot: 14, label: "30 s ago" },
    { slot: 29, label: "now" },
  ];
  const chart = rateChart(30, points, marks, live.summary);
  chart.y_ticks = [...chart.y_ticks.filter((tick) => tick.value < peak * 0.85), { value: peak, label: rate(peak) }];
  return chart;
}

function peaks(): Chart {
  const points = Array.from({ length: NOW_HOUR }, (_, hour) =>
    ratePoint(
      hour,
      hourText(hour),
      Math.round(1_600_000 * (hour < 6 ? 0.1 : 0.3 + noise(hour + 60))),
      Math.round(550_000 * (hour < 6 ? 0.1 : 0.2 + noise(hour + 90))),
    ),
  );
  return rateChart(24, points, hourMarks, "Peak download 12.7 Mbps, peak upload 4.4 Mbps.");
}

function heatmap(): Heatmap {
  const days = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
  return {
    hours: Array.from({ length: 24 }, (_, hour) => hourText(hour)),
    rows: days.map((day, row) => ({
      day,
      cells: Array.from({ length: 24 }, (_, hour) => {
        const quiet = row === 2 && hour < 5;
        const used = quiet ? 0 : (hour < 7 ? 0.1 : hour > 18 ? 0.75 : 0.4) * (0.4 + noise(row * 24 + hour)) * GB;
        return {
          level: used === 0 ? 0 : Math.min(5, Math.floor((used / (1.05 * GB)) * 5) + 1),
          label: `${day} ${hourText(hour)}`,
          value_text: bytes(used),
        };
      }),
    })),
    summary: "Busiest hour of the week is Sun 9 PM: 1.0 GB.",
  };
}

const APPS: [name: string, down: number, up: number, live: [number, number] | null][] = [
  ["Google Chrome", 8.9 * GB, 459 * MB, [2_400_000, 90_000]],
  ["Dropbox", 1.5 * GB, 4.7 * GB, [12_000, 650_000]],
  ["zoom.us", 3.3 * GB, 1.5 * GB, [312_500, 425_000]],
  ["Safari", 4.2 * GB, 173 * MB, null],
  ["Music", 2.8 * GB, 29 * MB, null],
  ["Slack", 1.9 * GB, 395 * MB, [4_000, 1_500]],
  ["com.apple.WebKit.Networking", 1.3 * GB, 13.5 * MB, null],
  ["Mail", 778 * MB, 234 * MB, null],
];

function appList(args: Record<string, unknown>): AppList {
  const apps = args.costly_only ? APPS.slice(1, 4) : APPS;
  const total = apps.reduce((sum, [, down, up]) => sum + down + up, 0);
  return {
    subtitle: `${apps.length} apps used ${bytes(total)}${args.costly_only ? " on costly connections" : ""} (7 days)`,
    rows: apps.map(([app, down, up]) => ({
      app,
      rx_text: bytes(down),
      tx_text: bytes(up),
      total_text: bytes(down + up),
      share: (down + up) / total,
      share_text: `${Math.round(((down + up) / total) * 100)}%`,
      over_budget: app === "Dropbox",
    })),
  };
}

function detail(name: unknown): Detail {
  const [app, down, up] = APPS.find(([candidate]) => candidate === name) ?? APPS[0];
  const scale = (down + up) / (30 * GB);
  return {
    app,
    total_text: `${bytes(down + up)} (7 days)`,
    rx_text: bytes(down),
    tx_text: bytes(up),
    daily: daily(scale),
    hourly: hourly(scale, NOW_HOUR - 1),
    budget:
      app === "Dropbox"
        ? { period: "day", limit: 512, unit: "mb", progress_text: "553 MB of 512 MB today", fraction: 1, over: true }
        : app === "Google Chrome"
          ? { period: "month", limit: 40, unit: "gb", progress_text: "14.2 GB of 40.0 GB this month", fraction: 0.355, over: false }
          : null,
  };
}

function activity(): Activity {
  return {
    day: "2026-12-04",
    title: "Today",
    is_today: true,
    previous: "2026-12-03",
    next: null,
    usage_subtitle: "1.7 GB on Friday, 4 December",
    hourly: hourly(1, NOW_HOUR - 1),
    peak_down_text: "12.7 Mbps",
    peak_up_text: "4.4 Mbps",
    peaks: peaks(),
    heatmap: heatmap(),
  };
}

const overview: Overview = {
  today: { rx: 1.6 * GB, tx: 592 * MB, total_text: "2.1 GB", rx_text: "1.6 GB", tx_text: "592 MB" },
  week: { rx: 26 * GB, tx: 6.3 * GB, total_text: "32.3 GB", rx_text: "26.0 GB", tx_text: "6.3 GB" },
  week_daily_average_text: "4.6 GB",
  month: { rx: 13 * GB, tx: 3.4 * GB, total_text: "16.4 GB", rx_text: "13.0 GB", tx_text: "3.4 GB" },
  month_limit: { fraction: 0.082, percent_text: "8%", limit_text: "200 GB" },
  peak: { rate_text: "12.7 Mbps", hour_text: "9 AM" },
  daily: daily(1),
  top_apps: (
    [
      ["Google Chrome", 721, 0.05],
      ["Dropbox", 553, 0.76],
      ["zoom.us", 246, 0.31],
      ["Safari", 229, 0.04],
      ["Music", 159, 0.01],
      ["Slack", 134, 0.17],
    ] as [string, number, number][]
  ).map(([app, megabytes, uploaded]) => ({
    app,
    rx: megabytes * MB * (1 - uploaded),
    tx: megabytes * MB * uploaded,
    total: megabytes * MB,
    total_text: `${megabytes} MB`,
    rx_text: bytes(megabytes * MB * (1 - uploaded)),
    tx_text: bytes(megabytes * MB * uploaded),
  })),
  insights: [
    { symbol: "calendar", title: "On pace for about 140 GB this month", detail: "16.4 GB used so far, of your 200 GB limit", tone: "good" },
    { symbol: "equal.circle", title: "Usage steady week on week", detail: "34.5 GB in the last 7 days, 31.8 GB the week before", tone: "neutral" },
    { symbol: "arrow.up.circle", title: "Dropbox uploaded 4.7 GB this week", detail: "More than it downloaded; backup and sync apps often do this.", tone: "warning" },
    { symbol: "clock", title: "Busiest time: 9 PM – 10 PM", detail: "10% of the last 7 days' data", tone: "neutral" },
  ],
};

const popover: Popover = {
  today: overview.today,
  month: overview.month,
  month_limit: overview.month_limit,
  // `&costly=1` shows the costly-connection notice.
  costly:
    QUERY.get("costly") === "1"
      ? {
          detail: "Personal Hotspot or cellular · 412 MB used on costly connections today",
          apps: [
            { app: "zoom.us", total_text: "246 MB" },
            { app: "Google Chrome", total_text: "121 MB" },
            { app: "Slack", total_text: "45.0 MB" },
          ],
        }
      : null,
  apps: overview.top_apps,
  throttle_on: false,
  throttle_text: "↓ 10 Mbps  ↑ 5 Mbps",
};

// `&windows=1` shows the app as on a Windows PC: no pictures from macOS and no Mac-only features.
const WINDOWS = QUERY.get("windows") === "1";

/** Pictures come from a `pictures.json` file beside the page, which the snapshot script writes. */
let pictures: Promise<Record<string, string>> | undefined;

async function picture(args: Record<string, unknown>): Promise<ArrayBuffer> {
  if (WINDOWS) throw new Error("Pictures come from macOS.");
  pictures ??= fetch("pictures.json").then((response) => (response.ok ? response.json() : {}));
  const png = (await pictures)[`${args.kind}/${args.name}`];
  if (png === undefined) throw new Error(`No picture of ${args.name}`);
  return Uint8Array.from(atob(png), (character) => character.charCodeAt(0)).buffer;
}

// `&blocked=1` shows the Devices screen without Local Network access.
const BLOCKED = QUERY.get("blocked") === "1";
const DEVICES: [
  name: string,
  badge: string | null,
  symbol: string,
  online: boolean,
  host: number,
  first: string,
  last: string,
][] = [
  ["Wi-Fi router", "Router", "wifi.router", true, 1, "12 Sep 2026", "Now"],
  ["Asha's MacBook Air", "This Mac", "laptopcomputer", true, 4, "12 Sep 2026", "Now"],
  ["Living room TV", null, "tv", true, 12, "14 Sep 2026", "Now"],
  ["iPhone", null, "iphone", true, 7, "12 Sep 2026", "Now"],
  ["Unknown device", null, "questionmark.circle", false, 23, "3 Dec 2026", "2 hours ago"],
  ["Galaxy Tab S9", null, "ipad", false, 15, "2 Oct 2026", "yesterday"],
  ["Printer", null, "questionmark.circle", false, 30, "20 Sep 2026", "6 days ago"],
];

const devices: Devices = {
  subtitle: BLOCKED ? "0 online now, 0 seen on this network" : "4 online now, 7 seen on this network",
  scanned_text: "Scanned 2 minutes ago",
  scanning: false,
  blocked: BLOCKED,
  rows: BLOCKED
    ? []
    : DEVICES.map(([name, badge, symbol, online, host, first_seen_text, last_seen_text]) => ({
        mac: `02:00:5e:10:00:${host.toString(16).padStart(2, "0")}`,
        name,
        label: "",
        badge,
        symbol,
        online,
        ip: `192.168.1.${host}`,
        first_seen_text,
        last_seen_text,
      })),
};

/** `&tests=1` shows the Speed Test screen with a history; without it, the screen before the first test. */
function speedTests(): SpeedTests {
  if (QUERY.get("tests") !== "1") {
    return {
      running: false,
      download: { value: "–", caption: "No tests in the last 30 days" },
      upload: { value: "–", caption: "No tests in the last 30 days" },
      latency_text: "–",
      responsiveness_text: "–",
      chart: null,
      chart_hint: "Run a test to start the history.",
      results: [],
    };
  }
  const mbps = (value: number) => `${value.toFixed(value >= 100 ? 0 : 1)} Mbps`;
  const runs = Array.from({ length: 12 }, (_, slot) => ({
    date: `${dayText((11 - slot) * 2, { day: "numeric", month: "short", year: "numeric" })}, 9:${String(10 + slot * 3)} PM`,
    mark: dayText((11 - slot) * 2, { day: "numeric", month: "short" }),
    down: 78 + noise(slot + 5) * 30,
    up: 24 + noise(slot + 50) * 14,
    latency: `${Math.round(14 + noise(slot + 90) * 12)} ms`,
  }));
  const points = runs.map((run, slot) => ({
    slot,
    label: `${run.date}, latency ${run.latency}`,
    down: (run.down * 1e6) / 8,
    up: (run.up * 1e6) / 8,
    down_text: mbps(run.down),
    up_text: mbps(run.up),
    total_text: null,
  }));
  const latest = runs[runs.length - 1];
  return {
    running: false,
    download: { value: mbps(latest.down), caption: "30-day average 93.4 Mbps" },
    upload: { value: mbps(latest.up), caption: "30-day average 30.8 Mbps" },
    latency_text: latest.latency,
    responsiveness_text: "1140 RPM",
    chart: rateChart(
      runs.length,
      points,
      runs.flatMap((run, slot) => (slot % 2 === 0 ? [{ slot, label: run.mark }] : [])),
      `12 tests. Latest: download ${mbps(latest.down)}, upload ${mbps(latest.up)}.`,
    ),
    chart_hint: null,
    results: [...runs].reverse().map((run) => ({
      date_text: run.date,
      down_text: mbps(run.down),
      up_text: mbps(run.up),
      latency_text: run.latency,
    })),
  };
}

const settings: Settings = {
  choices: {
    menu_bar_style: "stacked",
    speed_in_bits: true,
    daily_limit_gb: 0,
    monthly_limit_gb: 200,
    daily_limit_unit: "gb",
    monthly_limit_unit: "gb",
    appearance: "system",
    auto_update: true,
    scan_devices: true,
    throttle_down_mbps: 10,
    throttle_up_mbps: 5,
  },
  budgets: [
    { app: "Dropbox", text: "512 MB per day" },
    { app: "Google Chrome", text: "40.0 GB per month" },
  ],
  throttle_on: false,
  open_at_login: true,
};

const live: Live = {
  down_text: "8.3 Mbps",
  up_text: "1.6 Mbps",
  apps: APPS.flatMap(([app, , , now]) => (now ? [{ app, down_text: rate(now[0]), up_text: rate(now[1]) }] : [])),
  revision: 1,
  problem: null,
};

const ANSWERS: Record<string, (args: Record<string, unknown>) => unknown> = {
  overview: () => overview,
  popover: () => popover,
  popover_height: () => null,
  popover_arrow: () => 180,
  version: () => "1.0.0",
  hide_popover: () => null,
  open_dashboard: () => null,
  quit: () => null,
  check_update: () => null,
  install_update: () => null,
  picture,
  live_chart: liveChart,
  recent_chart: recentChart,
  // `&phone=1` shows the phone's wording.
  device: () => ({ phone: QUERY.get("phone") === "1", windows: WINDOWS }),
  apps: appList,
  app_detail: (args) => detail(args.app),
  activity,
  devices: () => devices,
  scan_devices: () => null,
  open_local_network_settings: () => null,
  rename_device: () => null,
  speed_tests: speedTests,
  run_speed_test: () => null,
  settings: () => settings,
  set_throttle: () => null,
  set_open_at_login: () => null,
  set_budget: () => null,
  remove_budget: () => null,
  set_settings: () => null,
};

/** A backend that answers every command with the sample data and sends one live reading. */
export const mock: Backend = {
  call: async <T>(command: string, args: Record<string, unknown> = {}) => {
    const answer = ANSWERS[command];
    if (!answer) throw new Error(`Unknown command ${command}`);
    return answer(args) as T;
  },
  onLive: async (handler) => handler(live),
  onNavigate: async () => {},
  onPopoverShown: async () => {},
};
