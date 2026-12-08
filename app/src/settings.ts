/**
 * The Settings screen: menu bar style, speed unit, usage alert limits in GB or MB, the speed limit,
 * device scanning, the light or dark look, opening at login, updates and the list of app budgets.
 */
import { act, call, type Choices, type Settings } from "./api";
import { byId, changed, element, setRows } from "./dom";

const MAX_LIMIT_GB = 1_000_000;
const MAX_THROTTLE_MBPS = 10_000;
const MB_PER_GB = 1024;

let reloadScreen = (): void => {};

const input = (id: string) => byId<HTMLInputElement>(id);
const style = () => byId<HTMLSelectElement>("menu-style");
const unit = () => byId<HTMLSelectElement>("speed-unit");
const limitUnit = (id: string) => byId<HTMLSelectElement>(`${id}-unit`);
const appearance = () => byId<HTMLSelectElement>("appearance");
/** How many of a limit's chosen unit make a gigabyte, the unit limits are kept in. */
const perGigabyte = (id: string) => (limitUnit(id).value === "mb" ? MB_PER_GB : 1);

function render(settings: Settings): void {
  // The switches follow the app's real state, so one whose change failed or was cancelled goes back.
  input("throttle-on").checked = settings.throttle_on;
  input("open-at-login").checked = settings.open_at_login;
  input("scan-devices").checked = settings.choices.scan_devices;
  input("auto-update").checked = settings.choices.auto_update;
  input("throttle-down").disabled = settings.throttle_on;
  input("throttle-up").disabled = settings.throttle_on;
  if (changed(byId("settings-form"), settings.choices)) {
    const set = (control: HTMLInputElement | HTMLSelectElement, value: string) => {
      if (document.activeElement !== control) control.value = value;
    };
    set(style(), settings.choices.menu_bar_style);
    set(unit(), settings.choices.speed_in_bits ? "bits" : "bytes");
    set(limitUnit("daily-limit"), settings.choices.daily_limit_unit);
    set(limitUnit("monthly-limit"), settings.choices.monthly_limit_unit);
    set(appearance(), settings.choices.appearance);
    set(input("daily-limit"), String(settings.choices.daily_limit_gb * perGigabyte("daily-limit")));
    set(input("monthly-limit"), String(settings.choices.monthly_limit_gb * perGigabyte("monthly-limit")));
    set(input("throttle-down"), String(settings.choices.throttle_down_mbps));
    set(input("throttle-up"), String(settings.choices.throttle_up_mbps));
  }
  if (!changed(byId("budgets"), settings.budgets)) return;
  setRows(
    "budgets",
    "budgets-empty",
    settings.budgets.map((budget) => {
      const row = document.createElement("li");
      const name = element("div", "name", budget.app);
      const remove = element("button", "", "Remove");
      remove.setAttribute("aria-label", `Remove the budget for ${budget.app}`);
      remove.addEventListener("click", async () => {
        await act("remove_budget", { app: budget.app });
        reloadScreen();
      });
      row.append(name, element("span", "amount", budget.text), remove);
      return row;
    }),
  );
}

/** The limit typed in the field `id`, in gigabytes, or nothing when it is out of range. */
function limit(id: string): number | null {
  const gigabytes = Number(input(id).value) / perGigabyte(id);
  return input(id).value.trim() !== "" && gigabytes >= 0 && gigabytes <= MAX_LIMIT_GB ? gigabytes : null;
}

function cap(field: HTMLInputElement): number | null {
  const value = Number(field.value);
  return Number.isInteger(value) && value >= 1 && value <= MAX_THROTTLE_MBPS ? value : null;
}

async function save(): Promise<void> {
  const [dailyLimit, monthlyLimit] = [limit("daily-limit"), limit("monthly-limit")];
  const [down, up] = [cap(input("throttle-down")), cap(input("throttle-up"))];
  byId("limits-hint").hidden = dailyLimit !== null && monthlyLimit !== null;
  byId("throttle-hint").hidden = down !== null && up !== null;
  if (dailyLimit === null || monthlyLimit === null || down === null || up === null) return;
  const choices: Choices = {
    menu_bar_style: style().value,
    speed_in_bits: unit().value === "bits",
    daily_limit_gb: dailyLimit,
    monthly_limit_gb: monthlyLimit,
    daily_limit_unit: limitUnit("daily-limit").value,
    monthly_limit_unit: limitUnit("monthly-limit").value,
    appearance: appearance().value,
    auto_update: input("auto-update").checked,
    scan_devices: input("scan-devices").checked,
    throttle_down_mbps: down,
    throttle_up_mbps: up,
  };
  await act("set_settings", { choices });
}

/** Runs the command behind a switch; the switch is off limits until the answer is in. */
async function flip(control: HTMLInputElement, command: string, args: Record<string, unknown>): Promise<void> {
  control.disabled = true;
  await act(command, args);
  control.disabled = false;
}

async function change(event: Event): Promise<void> {
  const control = event.target as HTMLInputElement;
  if (control.id === "throttle-on") await flip(control, "set_throttle", { on: control.checked });
  else if (control.id === "open-at-login") await flip(control, "set_open_at_login", { enabled: control.checked });
  else await save();
  reloadScreen();
}

/** Asks for a newer version. Once one is found, the next press installs it and restarts the app. */
async function checkUpdate(button: HTMLButtonElement): Promise<void> {
  const status = byId("update-status");
  const show = (text: string, detail = "") => {
    status.textContent = ` · ${text}`;
    status.title = detail;
  };
  button.disabled = true;
  try {
    if (button.dataset.version) {
      show("Installing…");
      await call("install_update");
    } else {
      show("Checking…");
      const version = await call<string | null>("check_update");
      show(version ? `${version} is available` : "Up to date");
      if (version) {
        button.dataset.version = version;
        button.textContent = "Install and restart";
      }
    }
  } catch (error) {
    show(button.dataset.version ? "Could not install" : "Could not check", String(error));
  }
  button.disabled = false;
}

/** Starts a check for a newer version, as pressing the button does. */
export function checkForUpdate(): void {
  const button = byId<HTMLButtonElement>("check-update");
  if (!button.dataset.version && !button.disabled) button.click();
}

/** Fetches the settings; the returned function shows them. */
export async function load(): Promise<() => void> {
  const settings = await call<Settings>("settings");
  return () => render(settings);
}

/** Saves on every change; `reload` refetches the screen. */
export function init(reload: () => void): void {
  reloadScreen = reload;
  const form = byId("settings-form");
  form.addEventListener("change", change);
  form.addEventListener("submit", (event) => event.preventDefault());
  const check = byId<HTMLButtonElement>("check-update");
  check.addEventListener("click", () => checkUpdate(check));
}
