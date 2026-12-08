/**
 * Pictures the Mac app gets from macOS: SF Symbols, drawn in the text colour through a mask, and app
 * icons. Elsewhere the commands fail: a symbol is then drawn from its look-alike in `public/icons`
 * (Fluent UI System Icons, named after the SF Symbols they stand in for) and an app gets the
 * terminal symbol.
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

/** The address of a symbol's picture: macOS's own, or the look-alike that ships with the app. */
function symbolUrl(name: string): Promise<string> {
  // A full address: the styles use some symbols from a stylesheet, where a relative one would not resolve.
  return picture("symbol", name).catch(() => new URL(`icons/${name}.svg`, document.baseURI).href);
}

function mask(target: HTMLElement, name: string): void {
  symbolUrl(name).then((url) => {
    target.style.setProperty("-webkit-mask-image", `url("${url}")`);
    target.style.setProperty("mask-image", `url("${url}")`);
  });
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
    symbolUrl(name).then((url) =>
      document.documentElement.style.setProperty(`--symbol-${name.replace(/\./g, "-")}`, `url("${url}")`),
    );
  }
}
