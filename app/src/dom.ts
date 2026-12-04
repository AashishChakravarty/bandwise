/** Small DOM helpers shared by the screens, and the problem banner. */

/** The element with this id; the page's markup is fixed, so a missing one is a programming error. */
export function byId<T extends HTMLElement = HTMLElement>(id: string): T {
  const found = document.getElementById(id);
  if (!found) throw new Error(`Missing element #${id}`);
  return found as T;
}

/** True in the wide desktop layout, which follows the native Mac app's sizes. */
export function wideDesktop(): boolean {
  return !document.body.classList.contains("phone") && matchMedia("(min-width: 721px)").matches;
}

/** A new element with a class and text. */
export function element(tag: string, className = "", text = ""): HTMLElement {
  const made = document.createElement(tag);
  if (className) made.className = className;
  made.textContent = text;
  return made;
}

export function setText(id: string, text: string): void {
  const target = byId(id);
  if (target.textContent !== text) target.textContent = text;
}

/** Replaces a list's rows and shows its empty-state line only when there are none. */
export function setRows(listId: string, emptyId: string, rows: HTMLElement[]): void {
  byId(listId).replaceChildren(...rows);
  byId(emptyId).hidden = rows.length > 0;
}

const shown = new WeakMap<Element, string>();

/** True when `data` differs from what this element last showed; lets a refresh skip rebuilding it. */
export function changed(target: Element, data: unknown): boolean {
  const key = JSON.stringify(data);
  if (shown.get(target) === key) return false;
  shown.set(target, key);
  return true;
}

/** Marks the pressed button of a group and calls `choose` when another is pressed. */
export function choiceGroup(groupId: string, initial: string, choose: (value: string) => void): void {
  const buttons = [...byId(groupId).querySelectorAll("button")];
  const mark = (value: string) =>
    buttons.forEach((button) => button.setAttribute("aria-pressed", String(button.value === value)));
  mark(initial);
  for (const button of buttons) {
    button.addEventListener("click", () => {
      mark(button.value);
      choose(button.value);
    });
  }
}

const problems: Record<string, string | null> = {};

/** Shows or clears one source's problem in the alert banner, and in the popover's footer. */
export function report(source: "device" | "history" | "sampling" | "action", problem: string | null): void {
  problems[source] = problem;
  const text = Object.values(problems).filter(Boolean).join(" ");
  const banner = byId("problem");
  if (banner.textContent !== text) banner.textContent = text;
  banner.hidden = text === "";
  setText("pop-problem-text", text);
  byId("pop-problem").hidden = text === "";
}
