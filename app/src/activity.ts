/** The Activity screen: a day's usage and peak speed by hour, and the weekly pattern. */
import { call, type Activity } from "./api";
import { heatmapChart, seriesChart } from "./charts";
import { byId, setText } from "./dom";

let day: string | null = null;
let shown: Activity | null = null;

function render(activity: Activity): void {
  shown = activity;
  setText("day-title", activity.title);
  byId<HTMLButtonElement>("day-next").disabled = activity.next === null;
  byId<HTMLButtonElement>("day-today").disabled = activity.is_today;
  setText("hourly-subtitle", activity.usage_subtitle);
  seriesChart(byId("hourly-chart"), `Usage by hour, ${activity.title}`, activity.hourly, "bars", { height: 220 });
  setText("peak-down", activity.peak_down_text ?? "");
  setText("peak-up", activity.peak_up_text ?? "");
  const noPeaks = activity.peaks.points.length === 0;
  byId("peaks-chart").hidden = noPeaks;
  byId("peaks-empty").hidden = !noPeaks;
  seriesChart(byId("peaks-chart"), `Peak speed by hour, ${activity.title}`, activity.peaks, "points", { height: 180 });
  heatmapChart(byId("heatmap"), "Data used by weekday and hour over the last 4 weeks", activity.heatmap);
}

/** Fetches the chosen day; the returned function shows it. */
export async function load(): Promise<() => void> {
  const activity = await call<Activity>("activity", { day });
  return () => render(activity);
}

/** Wires the day stepper; `reload` refetches the screen. */
export function init(reload: () => void): void {
  const step = (target: () => string | null | undefined) => () => {
    const next = target();
    if (next === undefined) return;
    day = next;
    reload();
  };
  byId("day-previous").addEventListener("click", step(() => shown?.previous));
  byId("day-next").addEventListener("click", step(() => shown?.next ?? undefined));
  byId("day-today").addEventListener("click", step(() => null));
}
