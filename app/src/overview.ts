/** The Overview screen: period totals, today's peak, live speed, the last 30 days, insights and today's top apps. */
import { call, type Chart, type Live, type Overview } from "./api";
import { seriesChart } from "./charts";
import { byId, element, setRows, setText, wideDesktop } from "./dom";
import { appIcon, symbol } from "./pictures";

const ACTIVE_APPS = 5;
const TONES = {
  neutral: { mark: "•", label: "" },
  good: { mark: "✓", label: "Good news: " },
  warning: { mark: "!", label: "Warning: " },
};

function split(total: Overview["today"]): string {
  return wideDesktop()
    ? `↓ ${total.rx_text}  ↑ ${total.tx_text}`
    : `↓ ${total.rx_text} down, ↑ ${total.tx_text} up`;
}

/** The month tile's caption in the wide desktop layout: progress against the monthly limit. */
function showMonthLimit(limit: Overview["month_limit"]): void {
  byId("month-progress").hidden = limit === null;
  if (!limit) return setText("month-detail", "Set a monthly limit in Settings");
  setText("month-detail", `${limit.percent_text} of your ${limit.limit_text} limit`);
  const bar = byId("month-bar");
  bar.style.width = `${Math.min(1, limit.fraction) * 100}%`;
  bar.classList.toggle("full", limit.fraction >= 1);
}

function render(overview: Overview): void {
  setText("today-total", overview.today.total_text);
  setText("today-detail", split(overview.today));
  setText("week-total", overview.week.total_text);
  setText("week-detail", `About ${overview.week_daily_average_text} a day`);
  setText("month-total", overview.month.total_text);
  if (wideDesktop()) showMonthLimit(overview.month_limit);
  else setText("month-detail", split(overview.month));
  setText("peak-total", overview.peak?.rate_text ?? "–");
  setText("peak-detail", overview.peak ? `Download, at ${overview.peak.hour_text}` : "No traffic yet");
  seriesChart(byId("daily-chart"), "Data used per day over the last 30 days", overview.daily, "bars", { height: 220 });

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
      row.append(
        appIcon(app.app, "mac-only"),
        element("span", "name", app.app),
        bar,
        element("span", "amount", app.total_text),
      );
      return row;
    }),
  );

  setRows(
    "insights",
    "insights-empty",
    overview.insights.map((insight) => {
      const tone = TONES[insight.tone] ?? TONES.neutral;
      const row = document.createElement("li");
      const mark = element("span", `tone not-mac ${insight.tone}`, tone.mark);
      mark.setAttribute("aria-hidden", "true");
      const body = document.createElement("div");
      const title = element("p", "insight-title");
      title.append(element("span", "visually-hidden", tone.label), insight.title);
      body.append(title, element("p", "secondary", insight.detail));
      row.append(
        symbol(insight.tone === "warning" ? "exclamationmark.triangle.fill" : insight.symbol, `mac-only ${insight.tone}`),
        mark,
        body,
      );
      return row;
    }),
  );
}

/** Fetches the stored history; the returned function shows it. */
export async function load(): Promise<() => void> {
  const overview = await call<Overview>("overview");
  return () => render(overview);
}

/** Shows a live reading: current speed, the speed chart and the busiest apps. */
export async function live(reading: Live): Promise<void> {
  setText("live-down", reading.down_text);
  setText("live-up", reading.up_text);
  setRows(
    "active",
    "active-empty",
    reading.apps.slice(0, ACTIVE_APPS).map((app) => {
      const row = document.createElement("li");
      row.append(
        appIcon(app.app, "mac-only"),
        element("span", "name", app.app),
        element("span", "amount", `↓ ${app.down_text}  ↑ ${app.up_text}`),
      );
      return row;
    }),
  );
  if (byId("page-overview").hidden || document.visibilityState !== "visible") return;
  const chart = await call<Chart>("live_chart");
  seriesChart(byId("live-chart"), "Live speed over the last 5 minutes", chart, "lines", {
    live: true,
    height: wideDesktop() ? 170 : 200,
  });
}
