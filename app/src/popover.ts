/**
 * The menu bar popover: an arrow that points at the menu bar item, a header with the version and
 * the buttons that open the dashboard or quit, a
 * costly-connection notice, live speed with the busiest apps, today's and the month's totals with
 * what was downloaded and uploaded, the top apps of a period and the speed limit switch. It tells
 * the Rust side its height, which sizes the window.
 */
import { act, call, onPopoverShown, type Chart, type Live, type Popover } from "./api";
import { seriesChart } from "./charts";
import { byId, choiceGroup, element, report, setRows, setText } from "./dom";
import { appIcon } from "./pictures";

const ACTIVE_APPS = 3;
const CHART_HEIGHT = 100;
const PERIOD_KEY = "popoverPeriod";
const PERIODS = ["today", "week", "month"];
/** The clear space beside the panel in its window, and half the arrow's width, in points, as in the styles. */
const MARGIN = 24;
const ARROW_HALF = 15;
/**
 * The popover's closed look; opening plays from it and closing plays back to it. It only shrinks
 * towards the arrow's tip, at the window's top edge, so the arrow is never cut off. The Rust side
 * waits 150 ms before it hides the window.
 */
const CLOSED: Keyframe[] = [{ opacity: 0, transform: "scale(0.95)" }, { opacity: 1, transform: "none" }];
const OPEN_MS = 160;
const CLOSE_MS = 110;

/** Each active app's live speed, for the tooltips of the top apps. */
let rates = new Map<string, string>();

const stored = localStorage.getItem(PERIOD_KEY) ?? "";
let period = PERIODS.includes(stored) ? stored : "today";

function appRow(app: string, amount: string): HTMLElement {
  const row = document.createElement("li");
  row.append(appIcon(app), element("span", "name", app), element("span", "amount", amount));
  return row;
}

function render(popover: Popover): void {
  byId("pop-costly").hidden = popover.costly === null;
  if (popover.costly) {
    setText("pop-costly-detail", popover.costly.detail);
    byId("pop-costly-apps").replaceChildren(...popover.costly.apps.map((app) => appRow(app.app, app.total_text)));
  }
  setText("pop-today", popover.today.total_text);
  setText("pop-today-down", popover.today.rx_text);
  setText("pop-today-up", popover.today.tx_text);
  setText("pop-month", popover.month.total_text);
  setText("pop-month-down", popover.month.rx_text);
  setText("pop-month-up", popover.month.tx_text);
  const limit = popover.month_limit;
  byId("pop-month-progress").hidden = limit === null;
  byId("pop-month-limit").hidden = limit === null;
  if (limit) {
    const bar = byId("pop-month-bar");
    bar.style.width = `${Math.min(1, limit.fraction) * 100}%`;
    bar.classList.toggle("full", limit.fraction >= 1);
    setText("pop-month-limit", `of ${limit.limit_text} limit`);
  }

  const largest = Math.max(1, ...popover.apps.map((app) => app.total));
  setRows(
    "pop-apps",
    "pop-apps-empty",
    popover.apps.map((app) => {
      const bar = element("span", "bar");
      const fill = element("span", "fill");
      fill.style.width = `${(app.total / largest) * 100}%`;
      const downloaded = document.createElement("span");
      downloaded.style.width = `${(app.rx / Math.max(1, app.total)) * 100}%`;
      fill.append(downloaded, element("span", "uploaded"));
      bar.append(fill);
      const usage = element("span", "usage");
      usage.append(element("span", "name", app.app), element("span", "amount", app.total_text), bar);
      const row = document.createElement("li");
      row.dataset.app = app.app;
      row.dataset.used = `Used: ↓ ${app.rx_text}  ↑ ${app.tx_text}`;
      row.append(appIcon(app.app), usage);
      return row;
    }),
  );
  showSpeeds();
  byId<HTMLInputElement>("pop-throttle").checked = popover.throttle_on;
  setText("pop-throttle-text", popover.throttle_text);
}

/** Puts each top app's live speed, and what it downloaded and uploaded in the period, in its row's tooltip. */
function showSpeeds(): void {
  for (const row of byId("pop-apps").querySelectorAll<HTMLElement>("li")) {
    const text = `Now: ${rates.get(row.dataset.app ?? "") ?? "idle"}\n${row.dataset.used}`;
    if (row.title !== text) row.title = text;
  }
}

/** Fetches the stored history; the returned function shows it. */
export async function load(): Promise<() => void> {
  const popover = await call<Popover>("popover", { period });
  return () => render(popover);
}

/** Shows a live reading: current speed, the last minute on a chart with time and speed axes, and the busiest apps. */
export async function live(reading: Live): Promise<void> {
  setText("pop-down", reading.down_text);
  setText("pop-up", reading.up_text);
  rates = new Map(reading.apps.map((app) => [app.app, `↓ ${app.down_text}  ↑ ${app.up_text}`]));
  showSpeeds();
  setRows(
    "pop-active",
    "pop-active-empty",
    reading.apps.slice(0, ACTIVE_APPS).map((app) => appRow(app.app, `↓ ${app.down_text}  ↑ ${app.up_text}`)),
  );
  report("sampling", reading.problem);
  if (document.visibilityState !== "visible") return;
  seriesChart(byId("pop-chart"), "Live speed over the last minute", await call<Chart>("recent_chart"), "lines", {
    live: true,
    height: CHART_HEIGHT,
    compact: true,
  });
}

/** Wires the period switch, the speed limit switch, the buttons, the Escape key, the arrow's place and the open and close animation; `reload` refetches the history. */
export function init(reload: () => void): void {
  choiceGroup("pop-period", period, (value) => {
    period = value;
    localStorage.setItem(PERIOD_KEY, value);
    reload();
  });
  const throttle = byId<HTMLInputElement>("pop-throttle");
  throttle.addEventListener("change", async () => {
    throttle.disabled = true;
    await act("set_throttle", { on: throttle.checked });
    throttle.disabled = false;
    reload();
  });
  byId("pop-open").addEventListener("click", () => act("open_dashboard", { section: null }));
  byId("pop-settings").addEventListener("click", () => act("open_dashboard", { section: "settings" }));
  byId("pop-quit").addEventListener("click", () => act("quit", {}));
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") act("hide_popover", {});
  });
  let fade: Animation | undefined;
  let turn = 0;
  onPopoverShown(async (shown) => {
    const mine = ++turn;
    if (shown) {
      const arrow = await call<number>("popover_arrow");
      // The popover was closed again while the answer was on its way.
      if (mine !== turn) return;
      byId("pop-arrow").style.left = `${MARGIN + arrow - ARROW_HALF}px`;
      document.body.style.transformOrigin = `${MARGIN + arrow}px 0`;
    }
    fade?.cancel();
    const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
    fade = document.body.animate(CLOSED, {
      duration: still ? 0 : shown ? OPEN_MS : CLOSE_MS,
      easing: "ease-out",
      direction: shown ? "normal" : "reverse",
      fill: shown ? "none" : "forwards",
    });
  }).catch((error) => report("action", String(error)));
  new ResizeObserver(([entry]) => {
    call("popover_height", { height: entry.borderBoxSize[0].blockSize }).catch(() => {});
  }).observe(byId("page-popover"));
}
