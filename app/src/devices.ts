/** The Devices screen: everything seen on the local network, a scan button and a name editor per device. */
import { act, call, type Devices } from "./api";
import { byId, changed, element, setText } from "./dom";
import { symbol } from "./pictures";

let reloadScreen = (): void => {};
let scanning = false;
/** The hardware address of the device being renamed, and the name typed so far. */
let editing: string | null = null;
let draft = "";
let retried = false;

function button(text: string, press: () => void): HTMLElement {
  const made = element("button", "", text);
  made.setAttribute("type", "button");
  made.addEventListener("click", press);
  return made;
}

async function save(mac: string): Promise<void> {
  editing = null;
  await act("rename_device", { mac, label: draft });
  reloadScreen();
}

function row(device: Devices["rows"][number], redraw: () => void): HTMLElement {
  const made = document.createElement("li");
  made.className = "device-row";

  const title = element("span", "device-name");
  const state = element("span", "rate");
  state.append(
    element("i", device.online ? "dot online" : "dot"),
    device.online ? "Online" : "Offline",
    element("span", "narrow-only", ` · ${device.ip}`),
  );
  const actions = element("span", "buttons");

  if (editing === device.mac) {
    const input = document.createElement("input");
    input.type = "text";
    input.maxLength = 60;
    input.value = draft;
    input.setAttribute("aria-label", `Name for ${device.name}`);
    input.addEventListener("input", () => (draft = input.value));
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter") save(device.mac);
      if (event.key === "Escape") {
        editing = null;
        redraw();
      }
    });
    title.append(input);
    actions.append(
      button("Save", () => save(device.mac)),
      button("Cancel", () => {
        editing = null;
        redraw();
      }),
    );
    queueMicrotask(() => input.focus());
  } else {
    const name = element("span", "app-name");
    name.append(element("span", "", device.name));
    if (device.badge) name.append(element("span", "badge", device.badge));
    title.append(name);
    const rename = button("Rename", () => {
      editing = device.mac;
      draft = device.label;
      redraw();
    });
    rename.className = "plain";
    rename.setAttribute("aria-label", `Rename ${device.name}`);
    actions.append(rename);
  }
  title.append(state);

  const identity = element("span", "device-title");
  identity.append(symbol(device.symbol, "mac-only"), title, actions);
  made.append(
    identity,
    element("span", "wide-only", device.ip),
    element("span", "mono wide-only", device.mac),
    element("span", "wide-only", device.first_seen_text),
    element("span", "", device.last_seen_text),
  );
  return made;
}

function render(devices: Devices): void {
  setText("devices-subtitle", devices.subtitle);
  setText("devices-scanned", devices.scanned_text ?? "");
  const busy = scanning || devices.scanning;
  const scan = byId<HTMLButtonElement>("devices-scan");
  scan.disabled = busy;
  setText("devices-scan-text", busy ? "Scanning…" : "Scan Now");
  byId("devices-blocked").hidden = !devices.blocked;
  byId("devices-empty").hidden = devices.rows.length > 0;
  const host = byId("devices-list");
  if (!changed(host, [devices.rows, editing])) return;
  host.replaceChildren(...devices.rows.map((device) => row(device, () => render(devices))));
}

async function scan(): Promise<void> {
  scanning = true;
  reloadScreen();
  await act("scan_devices", {});
  scanning = false;
  reloadScreen();
}

/** Fetches the device list; the returned function shows it. */
export async function load(): Promise<() => void> {
  const devices = await call<Devices>("devices");
  // Access may have been granted in System Settings since the last scan, so one more is tried per visit.
  if (devices.blocked && !devices.scanning && !scanning && !retried) {
    retried = true;
    scan();
  }
  return () => render(devices);
}

/** Wires the scan and settings buttons; `reload` refetches the screen. */
export function init(reload: () => void): void {
  reloadScreen = reload;
  byId("devices-scan").addEventListener("click", scan);
  byId("devices-open-settings").addEventListener("click", () => act("open_local_network_settings", {}));
  window.addEventListener("hashchange", () => (retried = false));
}
