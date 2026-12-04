/**
 * The Apps screen: every app's usage for a period in a sortable list, and the selected app's detail
 * with its history and data-budget editor. On narrow windows the detail is its own view.
 */
import { act, call, type AppList, type Detail, type Live } from "./api";
import { seriesChart } from "./charts";
import { byId, changed, choiceGroup, element, setText, wideDesktop } from "./dom";
import { appIcon, symbol } from "./pictures";

const MIN_BUDGET_GB = 0.01;
const MAX_BUDGET_GB = 1_000_000;

let period = "week";
let sort = "total";
let costlyOnly = false;
/** The app named in the address; without one the first app of the list is shown. */
let selected: string | null = null;
let shownApp: string | null = null;
let rates = new Map<string, string>();
let reloadScreen = (): void => {};

const limitInput = () => byId<HTMLInputElement>("budget-limit");
const periodInputs = () => [...byId("budget-form").querySelectorAll<HTMLInputElement>("input[type=radio]")];

function showRate(target: Element, app: string): void {
  const text = rates.get(app) ?? "Idle";
  if (target.textContent !== text) target.textContent = text;
  target.classList.toggle("idle", !rates.has(app));
}

function renderList(list: AppList, current: string | null): void {
  setText("apps-subtitle", list.subtitle);
  byId("apps-empty").hidden = list.rows.length > 0;
  const host = byId("apps-list");
  if (!changed(host, [list.rows, current])) return;
  const focused = document.activeElement?.closest<HTMLElement>("#apps-list a")?.dataset.app;
  host.replaceChildren(
    ...list.rows.map((row) => {
      const link = document.createElement("a");
      link.className = "app-row";
      link.href = `#apps/${encodeURIComponent(row.app)}`;
      link.dataset.app = row.app;
      link.setAttribute("role", "listitem");
      if (row.app === current) link.setAttribute("aria-current", "true");

      const name = element("span", "app-name");
      name.append(element("span", "", row.app));
      if (row.over_budget) {
        const mark = element("span", "over");
        mark.append(element("span", "not-mac", "⚠"), symbol("exclamationmark.triangle.fill", "warning mac-only"));
        mark.setAttribute("role", "img");
        mark.setAttribute("aria-label", "Over its data budget");
        mark.title = "Over its data budget";
        name.append(mark);
      }
      const rate = element("span", "rate");
      showRate(rate, row.app);
      const title = document.createElement("span");
      title.append(name, rate);

      const share = element("span", "share");
      const bar = element("span", "bar");
      bar.setAttribute("aria-hidden", "true");
      const fill = document.createElement("span");
      fill.style.width = `${row.share * 100}%`;
      bar.append(fill);
      share.append(bar, element("span", "percent", row.share_text));

      link.append(
        appIcon(row.app, "mac-only"),
        title,
        element("span", "number wide-only", row.rx_text),
        element("span", "number wide-only", row.tx_text),
        element("span", "number total", row.total_text),
        share,
      );
      return link;
    }),
  );
  if (focused !== undefined) {
    [...host.querySelectorAll<HTMLElement>("a")].find((link) => link.dataset.app === focused)?.focus();
  }
}

function budgetLimit(): number | null {
  const value = Number(limitInput().value);
  return limitInput().value.trim() !== "" && value >= MIN_BUDGET_GB && value <= MAX_BUDGET_GB ? value : null;
}

function checkBudget(): void {
  const valid = budgetLimit() !== null;
  byId<HTMLButtonElement>("budget-save").disabled = !valid;
  byId("budget-hint").hidden = valid;
}

function renderDetail(detail: Detail | null): void {
  byId("app-detail").hidden = detail === null;
  shownApp = detail?.app ?? null;
  if (!detail) return;
  if (changed(byId("detail-icon"), detail.app)) byId("detail-icon").replaceChildren(appIcon(detail.app));
  setText("detail-name", detail.app);
  setText("detail-total", detail.total_text);
  setText("detail-down", detail.rx_text);
  setText("detail-up", detail.tx_text);
  seriesChart(byId("app-daily-chart"), `${detail.app}, data used per day over the last 30 days`, detail.daily, "bars", {
    height: wideDesktop() ? 160 : 170,
  });
  seriesChart(byId("app-hourly-chart"), `${detail.app}, data used today by hour`, detail.hourly, "bars", {
    height: wideDesktop() ? 140 : 150,
  });

  const budget = detail.budget;
  // A phone has no alerts yet; there an app over its budget is only marked.
  const about = document.body.classList.contains("phone")
    ? `${detail.app} is marked as over once it passes it`
    : `A notification when ${detail.app} passes it`;
  setText("budget-about", about);
  byId("budget-progress").hidden = budget === null;
  if (budget) {
    setText("budget-used", budget.progress_text);
    byId("budget-over").hidden = !budget.over;
    const bar = byId("budget-bar");
    bar.style.width = `${budget.fraction * 100}%`;
    bar.classList.toggle("full", budget.over);
  }
  setText("budget-save", budget ? "Update" : "Set Budget");
  byId("budget-remove").hidden = budget === null;
  // The draft is only reset for another app or a changed budget, so a refresh never undoes typing.
  if (!changed(byId("budget-form"), [detail.app, budget?.period, budget?.limit_gb])) return;
  for (const input of periodInputs()) input.checked = input.value === (budget?.period ?? "day");
  limitInput().value = String(budget ? Math.round(budget.limit_gb * 100) / 100 : 1);
  checkBudget();
}

/** Fetches the list and the selected app's detail; the returned function shows them. */
export async function load(): Promise<() => void> {
  const list = await call<AppList>("apps", { period, sort, costly_only: costlyOnly });
  const current = selected ?? list.rows[0]?.app ?? null;
  const detail = current === null ? null : await call<Detail>("app_detail", { app: current, period });
  return () => {
    renderList(list, current);
    renderDetail(detail);
  };
}

/** Takes the app named in the address, or none. */
export function open(app: string | null): void {
  selected = app;
  byId("page-apps").classList.toggle("has-selection", app !== null);
}

/** Shows each app's live rate, or that it is idle. */
export function live(reading: Live): void {
  rates = new Map(reading.apps.map((app) => [app.app, `↓ ${app.down_text}  ↑ ${app.up_text}`]));
  for (const link of byId("apps-list").querySelectorAll<HTMLElement>("a")) {
    const rate = link.querySelector(".rate");
    if (rate) showRate(rate, link.dataset.app ?? "");
  }
}

/** Wires the connection and period switches, the sort buttons and the budget editor; `reload` refetches the screen. */
export function init(reload: () => void): void {
  reloadScreen = reload;
  choiceGroup("apps-period", period, (value) => {
    period = value;
    reload();
  });
  choiceGroup("apps-connections", "all", (value) => {
    costlyOnly = value === "costly";
    reload();
  });
  choiceGroup("apps-sort", sort, (value) => {
    sort = value;
    reload();
  });
  limitInput().addEventListener("input", checkBudget);
  byId("budget-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const limit = budgetLimit();
    const chosen = periodInputs().find((input) => input.checked)?.value;
    if (limit === null || shownApp === null) return;
    await act("set_budget", { app: shownApp, period: chosen, limit_gb: limit });
    reloadScreen();
  });
  byId("budget-remove").addEventListener("click", async () => {
    if (shownApp === null) return;
    await act("remove_budget", { app: shownApp });
    reloadScreen();
  });
}
