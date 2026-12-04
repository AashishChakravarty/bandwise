/**
 * Pictures the Mac app gets from macOS: SF Symbols, drawn in the text colour through a mask, and app
 * icons. Elsewhere the commands fail and the elements stay empty; the styles hide them there.
 */
import { call } from "./api";

const urls = new Map<string, Promise<string>>();

/** The address of a picture's PNG data; each picture is fetched once. */
function picture(kind: "symbol" | "app", name: string): Promise<string> {
  const key = `${kind}/${name}`;
  let url = urls.get(key);
  if (!url) {
    url = call<ArrayBuffer>("picture", { kind, name }).then((png) =>
      URL.createObjectURL(new Blob([png], { type: "image/png" })),
    );
    urls.set(key, url);
  }
  return url;
}

function mask(target: HTMLElement, name: string): void {
  picture("symbol", name).then(
    (url) => {
      target.style.setProperty("-webkit-mask-image", `url("${url}")`);
      target.style.setProperty("mask-image", `url("${url}")`);
    },
    () => {},
  );
}

/** A new SF Symbol element. */
export function symbol(name: string, className = ""): HTMLElement {
  const made = document.createElement("i");
  made.className = `symbol ${className}`.trim();
  made.setAttribute("aria-hidden", "true");
  mask(made, name);
  return made;
}

/** A new element showing an app's icon, or the terminal symbol for an app without one. */
export function appIcon(app: string, className = ""): HTMLElement {
  const made = document.createElement("span");
  made.className = `app-icon ${className}`.trim();
  made.setAttribute("aria-hidden", "true");
  picture("app", app).then(
    (url) => {
      const image = document.createElement("img");
      image.className = made.className;
      image.alt = "";
      image.src = url;
      made.replaceWith(image);
    },
    () => {
      made.classList.add("symbol");
      mask(made, "terminal");
    },
  );
  return made;
}

/** Fills the symbols written in the page's markup, and the ones the styles draw. */
export function drawSymbols(): void {
  for (const target of document.querySelectorAll<HTMLElement>("[data-symbol]")) {
    target.setAttribute("aria-hidden", "true");
    mask(target, target.dataset.symbol ?? "");
  }
  for (const name of ["chevron.down", "chevron.up.chevron.down"]) {
    picture("symbol", name).then(
      (url) => document.documentElement.style.setProperty(`--symbol-${name.replace(/\./g, "-")}`, `url("${url}")`),
      () => {},
    );
  }
}
