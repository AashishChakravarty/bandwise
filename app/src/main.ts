/**
 * The Overview screen: stored totals, today's top apps and insights from the `overview` command,
 * and live speed with the active apps from the `live` event.
 */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

interface Total {
  rx: number;
  tx: number;
  total_text: string;
  rx_text: string;
  tx_text: string;
}

interface Insight {
  title: string;
  detail: string;
  tone: "neutral" | "good" | "warning";
}

interface Overview {
  today: Total;
  week: Total;
  week_daily_average_text: string;
  month: Total;
  top_apps: { app: string; total: number; total_text: string }[];
  insights: Insight[];
}

interface Live {
  down_text: string;
  up_text: string;
  apps: { app: string; down_text: string; up_text: string }[];
  revision: number;
  problem: string | null;
}

const TONES = {
  neutral: { mark: "•", label: "" },
  good: { mark: "✓", label: "Good news: " },
  warning: { mark: "!", label: "Warning: " },
};

const problems: { history: string | null; sampling: string | null } = { history: null, sampling: null };
let shownRevision = -1;
let latestRevision = 0;

function byId(id: string): HTMLElement {
  const found = document.getElementById(id);
  if (!found) throw new Error(`Missing element #${id}`);
  return found;
}

function element(tag: string, className: string, text = ""): HTMLElement {
  const made = document.createElement(tag);
  made.className = className;
  made.textContent = text;
  return made;
}

function setText(id: string, text: string): void {
  byId(id).textContent = text;
}

/** Replaces a list's rows and shows its empty-state line only when there are none. */
function setRows(listId: string, emptyId: string, rows: HTMLElement[]): void {
  byId(listId).replaceChildren(...rows);
  byId(emptyId).hidden = rows.length > 0;
}

function showProblems(): void {
  const text = [problems.history, problems.sampling].filter(Boolean).join(" ");
  const banner = byId("problem");
  if (banner.textContent !== text) banner.textContent = text;
  banner.hidden = text === "";
}

function split(total: Total): string {
  return `↓ ${total.rx_text} down, ↑ ${total.tx_text} up`;
}

function renderOverview(overview: Overview): void {
  setText("today-total", overview.today.total_text);
  setText("today-detail", split(overview.today));
  setText("week-total", overview.week.total_text);
  setText("week-detail", `About ${overview.week_daily_average_text} a day`);
  setText("month-total", overview.month.total_text);
  setText("month-detail", split(overview.month));

  const largest = Math.max(1, ...overview.top_apps.map((app) => app.total));
  setRows(
    "top-apps",
    "top-empty",
    overview.top_apps.map((app) => {
      const row = document.createElement("li");
      const bar = element("span", "bar");
      bar.setAttribute("aria-hidden", "true");
      const fill = document.createElement("span");
      fill.style.width = `${(app.total / largest) * 100}%`;
      bar.append(fill);
      row.append(element("span", "name", app.app), bar, element("span", "amount", app.total_text));
      return row;
    }),
  );

  setRows(
    "insights",
    "insights-empty",
    overview.insights.map((insight) => {
      const tone = TONES[insight.tone] ?? TONES.neutral;
      const row = document.createElement("li");
      const mark = element("span", `tone ${insight.tone}`, tone.mark);
      mark.setAttribute("aria-hidden", "true");
      const body = document.createElement("div");
      const title = element("p", "insight-title");
      title.append(element("span", "visually-hidden", tone.label), insight.title);
      body.append(title, element("p", "secondary", insight.detail));
      row.append(mark, body);
      return row;
    }),
  );
}

function renderLive(live: Live): void {
  setText("live-down", live.down_text);
  setText("live-up", live.up_text);
  setRows(
    "active",
    "active-empty",
    live.apps.map((app) => {
      const row = document.createElement("li");
      row.append(
        element("span", "name", app.app),
        element("span", "amount", `↓ ${app.down_text}  ↑ ${app.up_text}`),
      );
      return row;
    }),
  );
  problems.sampling = live.problem;
  showProblems();
  latestRevision = live.revision;
  refreshOverview();
}

/** Reloads stored history when it has changed and the window is on screen. */
async function refreshOverview(): Promise<void> {
  if (document.visibilityState !== "visible" || shownRevision === latestRevision) return;
  const revision = latestRevision;
  try {
    renderOverview(await invoke<Overview>("overview"));
    problems.history = null;
    shownRevision = revision;
  } catch (error) {
    problems.history = String(error);
  }
  showProblems();
}

async function start(): Promise<void> {
  document.addEventListener("visibilitychange", refreshOverview);
  await refreshOverview();
  try {
    await listen<Live>("live", (event) => renderLive(event.payload));
  } catch (error) {
    problems.sampling = `Live speed is unavailable: ${String(error)}`;
    showProblems();
  }
}

start();
