/**
 * Starts the interface: asks about the device, picks the screen named in the address (`#overview`, `#apps`, `#apps/<app>`,
 * `#activity`, `#devices`, `#speedtest`, `#settings`), reloads it when stored history changes and
 * passes live readings on. In the menu bar popover's window (`?popover=1`) it shows the popover alone.
 */
import { call, connect, onLive, onNavigate, type Device, type Live } from "./api";
import * as activity from "./activity";
import * as apps from "./apps";
import * as devices from "./devices";
import { byId, report, setText } from "./dom";
import * as overview from "./overview";
import { drawSymbols } from "./pictures";
import * as popover from "./popover";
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
const macOnlyHidden = () => ["phone", "windows"].some((kind) => document.body.classList.contains(kind));
const POPOVER = new URLSearchParams(location.search).get("popover") === "1";
/** Usage is saved every two seconds; an open popover reads its history again no more often than this. */
const POPOVER_REFRESH_MS = 30_000;

let screen = "overview";
let shownRevision = -1;
let latestRevision = 0;
let loads = 0;
let loadedAt = 0;

/** Reloads the screen's history when it changed (or always with `force`) and the window is on screen. */
async function refresh(force = false): Promise<void> {
  if (document.visibilityState !== "visible" || (!force && shownRevision === latestRevision)) return;
  const revision = latestRevision;
  const load = ++loads;
  try {
    const render = await (POPOVER ? popover : SCREENS[screen]).load();
    // A newer load has started; its result replaces this one.
    if (load !== loads) return;
    render();
    report("history", null);
    shownRevision = revision;
    loadedAt = Date.now();
  } catch (error) {
    if (load === loads) report("history", String(error));
  }
}

/** Marks a phone or a Windows PC, whose looks differ. */
async function checkDevice(): Promise<void> {
  try {
    const device = await call<Device>("device");
    document.body.classList.toggle("phone", device.phone);
    document.body.classList.toggle("windows", device.windows);
    report("device", null);
  } catch (error) {
    report("device", String(error));
  }
}

/** Shows the screen the address names. */
function route(): void {
  const [name, ...rest] = location.hash.slice(1).split("/");
  const before = screen;
  const known = name in SCREENS && !(macOnlyHidden() && MAC_ONLY.includes(name));
  screen = known ? name : "overview";
  let app: string | null = null;
  try {
    app = rest.length > 0 && rest[0] !== "" ? decodeURIComponent(rest.join("/")) : null;
  } catch {
    app = null;
  }
  apps.open(screen === "apps" ? app : null);
  // `#settings/update` is where the menu's "Check for Updates" leads: it runs the check on arrival.
  if (screen === "settings" && rest[0] === "update") {
    history.replaceState(null, "", "#settings");
    settings.checkForUpdate();
  }
  for (const key of Object.keys(SCREENS)) byId(`page-${key}`).hidden = key !== screen;
  setText("window-title", screen === "settings" ? "Settings" : "Bandwise");
  for (const link of byId("nav").querySelectorAll("a")) {
    if (link.hash === `#${screen}`) link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
  // Picking an app beside the list must not move the list; a new screen or view starts at its top.
  if (screen !== before || matchMedia("(max-width: 720px)").matches) window.scrollTo(0, 0);
  refresh(true);
}

function showLive(live: Live): void {
  latestRevision = live.revision;
  if (POPOVER) {
    popover.live(live).catch((error) => report("history", String(error)));
    if (Date.now() - loadedAt >= POPOVER_REFRESH_MS) refresh();
    return;
  }
  overview.live(live).catch((error) => report("history", String(error)));
  apps.live(live);
  report("sampling", live.problem);
  refresh();
}

/** Starts the popover's window: no navigation, and its history is read again each time it opens. */
async function startPopover(): Promise<void> {
  document.body.classList.add("popover");
  byId("page-popover").hidden = false;
  popover.init(() => refresh(true));
  document.addEventListener("visibilitychange", () => refresh(true));
  // The first load happens while the window is still hidden, so it opens at its real height.
  (await popover.load())();
  await onLive(showLive);
}

async function start(): Promise<void> {
  await connect();
  drawSymbols();
  call<string>("version").then(
    (version) => document.querySelectorAll(".version").forEach((target) => (target.textContent = version)),
    () => {},
  );
  if (POPOVER) return startPopover();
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
  await onNavigate((name) => (location.hash = name));
  try {
    await onLive(showLive);
  } catch (error) {
    report("sampling", `Live speed is unavailable: ${String(error)}`);
  }
}

start();
