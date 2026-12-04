/** The Speed Test screen: the latest result, a history chart, past results and the button that runs a test. */
import { act, call, type SpeedTests } from "./api";
import { seriesChart } from "./charts";
import { byId, changed, element, setText, wideDesktop } from "./dom";

let reloadScreen = (): void => {};
let running = false;

function render(tests: SpeedTests): void {
  const busy = running || tests.running;
  byId<HTMLButtonElement>("speedtest-run").disabled = busy;
  setText("speedtest-run-text", busy ? "Testing… about 20 seconds" : "Run Speed Test");
  setText("speed-down", tests.download.value);
  setText("speed-down-caption", tests.download.caption);
  setText("speed-up", tests.upload.value);
  setText("speed-up-caption", tests.upload.caption);
  setText("speed-latency", tests.latency_text);
  setText("speed-rpm", tests.responsiveness_text);

  byId("speed-legend").hidden = tests.chart === null;
  byId("speed-chart").hidden = tests.chart === null;
  byId("speed-hint").hidden = tests.chart_hint === null;
  setText("speed-hint", tests.chart_hint ?? "");
  if (tests.chart) {
    seriesChart(byId("speed-chart"), "Download and upload speed of each test", tests.chart, "points", {
      height: wideDesktop() ? 220 : 200,
    });
  }

  byId("speed-results-card").hidden = tests.results.length === 0;
  const body = byId("speed-results");
  if (!changed(body, tests.results)) return;
  body.replaceChildren(
    ...tests.results.map((result) => {
      const row = document.createElement("tr");
      const date = element("th", "", result.date_text);
      date.setAttribute("scope", "row");
      row.append(
        date,
        element("td", "", result.down_text),
        element("td", "", result.up_text),
        element("td", "", result.latency_text),
      );
      return row;
    }),
  );
}

async function run(): Promise<void> {
  running = true;
  reloadScreen();
  await act("run_speed_test", {});
  running = false;
  reloadScreen();
}

/** Fetches the speed tests; the returned function shows them. */
export async function load(): Promise<() => void> {
  const tests = await call<SpeedTests>("speed_tests");
  return () => render(tests);
}

/** Wires the run button; `reload` refetches the screen. */
export function init(reload: () => void): void {
  reloadScreen = reload;
  byId("speedtest-run").addEventListener("click", run);
}
