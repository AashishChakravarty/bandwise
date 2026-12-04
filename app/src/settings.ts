/** The Settings screen: menu bar style, speed unit, usage alert limits and the list of app budgets. */
import { act, call, type Choices, type Settings } from "./api";
import { byId, changed, element, setRows } from "./dom";

const MAX_LIMIT_GB = 1_000_000;

let reloadScreen = (): void => {};

const style = () => byId<HTMLSelectElement>("menu-style");
const unit = () => byId<HTMLSelectElement>("speed-unit");
const daily = () => byId<HTMLInputElement>("daily-limit");
const monthly = () => byId<HTMLInputElement>("monthly-limit");

function render(settings: Settings): void {
  if (changed(byId("settings-form"), settings.choices)) {
    const set = (control: HTMLInputElement | HTMLSelectElement, value: string) => {
      if (document.activeElement !== control) control.value = value;
    };
    set(style(), settings.choices.menu_bar_style);
    set(unit(), settings.choices.speed_in_bits ? "bits" : "bytes");
    set(daily(), String(settings.choices.daily_limit_gb));
    set(monthly(), String(settings.choices.monthly_limit_gb));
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

function limit(input: HTMLInputElement): number | null {
  const value = Number(input.value);
  return input.value.trim() !== "" && value >= 0 && value <= MAX_LIMIT_GB ? value : null;
}

async function save(): Promise<void> {
  const [dailyLimit, monthlyLimit] = [limit(daily()), limit(monthly())];
  byId("limits-hint").hidden = dailyLimit !== null && monthlyLimit !== null;
  if (dailyLimit === null || monthlyLimit === null) return;
  const choices: Choices = {
    menu_bar_style: style().value,
    speed_in_bits: unit().value === "bits",
    daily_limit_gb: dailyLimit,
    monthly_limit_gb: monthlyLimit,
  };
  await act("set_settings", { choices });
  reloadScreen();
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
  form.addEventListener("change", save);
  form.addEventListener("submit", (event) => event.preventDefault());
}
