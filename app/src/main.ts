/**
 * Starts the interface: asks about the device, picks the screen named in the address (`#overview`, `#apps`, `#apps/<app>`,
 * `#activity`, `#devices`, `#speedtest`, `#settings`), reloads it when stored history changes and
 * passes live readings on.
 */
import { call, connect, onLive, type Device, type Live } from "./api";
import * as activity from "./activity";
import * as apps from "./apps";
import * as devices from "./devices";
import { byId, report } from "./dom";
import * as overview from "./overview";
import * as settings from "./settings";
import * as speedtest from "./speedtest";

const SCREENS: Record<string, { load: () => Promise<() => void> }> = {
  overview,
  apps,
  activity,
  devices,
  speedtest,
  settings,
};
const MAC_ONLY = ["devices", "speedtest"];

let screen = "overview";
let shownRevision = -1;
let latestRevision = 0;
let loads = 0;

/** Reloads the screen's history when it changed (or always with `force`) and the window is on screen. */
async function refresh(force = false): Promise<void> {
  if (document.visibilityState !== "visible" || (!force && shownRevision === latestRevision)) return;
  const revision = latestRevision;
  const load = ++loads;
  try {
    const render = await SCREENS[screen].load();
    // A newer load has started; its result replaces this one.
    if (load !== loads) return;
    render();
    report("history", null);
    shownRevision = revision;
  } catch (error) {
    if (load === loads) report("history", String(error));
  }
}

/** Marks a phone, whose look differs. */
async function checkDevice(): Promise<void> {
  try {
    const device = await call<Device>("device");
    document.body.classList.toggle("phone", device.phone);
    report("device", null);
  } catch (error) {
    report("device", String(error));
  }
}

/** Shows the screen the address names. */
function route(): void {
  const [name, ...rest] = location.hash.slice(1).split("/");
  const before = screen;
  const known = name in SCREENS && !(document.body.classList.contains("phone") && MAC_ONLY.includes(name));
  screen = known ? name : "overview";
  let app: string | null = null;
  try {
    app = rest.length > 0 && rest[0] !== "" ? decodeURIComponent(rest.join("/")) : null;
  } catch {
    app = null;
  }
  apps.open(screen === "apps" ? app : null);
  for (const key of Object.keys(SCREENS)) byId(`page-${key}`).hidden = key !== screen;
  for (const link of byId("nav").querySelectorAll("a")) {
    if (link.hash === `#${screen}`) link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
  // Picking an app beside the list must not move the list; a new screen or view starts at its top.
  if (screen !== before || matchMedia("(max-width: 720px)").matches) window.scrollTo(0, 0);
  refresh(true);
}

function showLive(live: Live): void {
  overview.live(live).catch((error) => report("history", String(error)));
  apps.live(live);
  report("sampling", live.problem);
  latestRevision = live.revision;
  refresh();
}

async function start(): Promise<void> {
  await connect();
  await checkDevice();
  const reload = () => refresh(true);
  apps.init(reload);
  activity.init(reload);
  devices.init(reload);
  speedtest.init(reload);
  settings.init(reload);
  window.addEventListener("hashchange", route);
  document.addEventListener("visibilitychange", () => refresh());
  route();
  try {
    await onLive(showLive);
  } catch (error) {
    report("sampling", `Live speed is unavailable: ${String(error)}`);
  }
}

start();
