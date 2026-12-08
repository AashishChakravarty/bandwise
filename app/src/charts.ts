/**
 * SVG charts drawn from data the Rust side prepared: stacked bars, two-line charts and the weekly
 * heatmap. Each chart is one focusable image with a spoken name, a tooltip for the value under the
 * pointer or chosen with the arrow keys, and a visually hidden text alternative.
 */
import type { Chart, Heatmap, Point } from "./api";
import { element, wideDesktop } from "./dom";

const SVG = "http://www.w3.org/2000/svg";
const LABEL_CHAR_WIDTH = 6.4;
const WIDE_LABEL_CHAR_WIDTH = 5.6;
const COMPACT_LABEL_CHAR_WIDTH = 4.6;
const HEAT_ROW_HEIGHT = 26;
const WIDE_HEAT_ROW_HEIGHT = 33;

/** How a download and upload series is drawn. */
export type Style = "bars" | "lines" | "points";

interface View {
  plot: HTMLElement;
  tip: HTMLElement;
  alt: HTMLElement;
  key: string;
  width: number;
  /** The selected value's index, counting row by row in the heatmap. */
  index: number | null;
  count: number;
  /** Cells per row for the up and down keys; 0 when the chart is a single row. */
  columns: number;
  draw: (width: number) => void;
  locate: (x: number, y: number) => number | null;
  mark: (index: number | null) => void;
}

const views = new WeakMap<Element, View>();

const resizes = new ResizeObserver((entries) => {
  for (const entry of entries) {
    const view = views.get(entry.target);
    if (view && view.plot.clientWidth !== view.width) redraw(view);
  }
});

function svg(tag: string, className: string, attributes: Record<string, string | number>): SVGElement {
  const made = document.createElementNS(SVG, tag);
  if (className) made.setAttribute("class", className);
  for (const [name, value] of Object.entries(attributes)) made.setAttribute(name, String(value));
  return made;
}

function label(text: string, x: number, y: number, anchor: string): SVGElement {
  const made = svg("text", "axis", { x, y, "text-anchor": anchor });
  made.textContent = text;
  return made;
}

function canvas(view: View, width: number, height: number): SVGElement {
  const root = svg("svg", "", { width, height, viewBox: `0 0 ${width} ${height}`, "aria-hidden": "true" });
  view.plot.replaceChildren(root);
  return root;
}

function redraw(view: View): void {
  view.width = view.plot.clientWidth;
  if (view.width === 0) return;
  view.draw(view.width);
  view.mark(view.index);
}

/** The chart parts inside `host`, made and wired for pointer and keyboard on first use. */
function viewOf(host: HTMLElement): View {
  const existing = views.get(host);
  if (existing) return existing;
  const plot = element("div", "plot");
  plot.tabIndex = 0;
  plot.setAttribute("role", "img");
  const tip = element("div", "tooltip");
  tip.setAttribute("role", "status");
  tip.hidden = true;
  const alt = element("div", "visually-hidden");
  host.replaceChildren(plot, tip, alt);
  const view: View = {
    plot,
    tip,
    alt,
    key: "",
    width: 0,
    index: null,
    count: 0,
    columns: 0,
    draw: () => {},
    locate: () => null,
    mark: () => {},
  };
  const select = (index: number | null) => {
    view.index = index;
    view.mark(index);
  };
  const point = (event: PointerEvent) => {
    const box = plot.getBoundingClientRect();
    select(view.locate(event.clientX - box.left, event.clientY - box.top));
  };
  plot.addEventListener("pointermove", point);
  plot.addEventListener("pointerdown", point);
  // A tapped value stays up until the next tap elsewhere; a mouse clears it on the way out.
  plot.addEventListener("pointerleave", (event) => {
    if (event.pointerType === "mouse") select(null);
  });
  plot.addEventListener("blur", () => select(null));
  plot.addEventListener("keydown", (event) => {
    if (event.key === "Escape") return select(null);
    const steps: Record<string, number> = {
      ArrowLeft: -1,
      ArrowRight: 1,
      ArrowUp: -view.columns,
      ArrowDown: view.columns,
    };
    const step = steps[event.key];
    if (!step || view.count === 0) return;
    event.preventDefault();
    const next = view.index === null ? (step > 0 ? 0 : view.count - 1) : view.index + step;
    if (next >= 0 && next < view.count) select(next);
  });
  views.set(host, view);
  views.set(plot, view);
  resizes.observe(plot);
  return view;
}

/** Shows new data in `host` unless it already shows exactly that. */
function show(
  host: HTMLElement,
  name: string,
  data: { summary: string },
  alternative: HTMLElement,
  setup: (view: View) => void,
): void {
  const view = viewOf(host);
  const key = JSON.stringify(data);
  if (key === view.key) return;
  view.key = key;
  view.plot.setAttribute("aria-label", `${name}. ${data.summary} Arrow keys read the values.`);
  view.alt.replaceChildren(alternative);
  setup(view);
  if (view.index !== null && view.index >= view.count) view.index = null;
  redraw(view);
}

function table(caption: string, head: string[], rows: string[][]): HTMLElement {
  const made = element("table");
  made.append(element("caption", "", caption));
  const header = element("tr");
  header.append(...head.map((text) => Object.assign(element("th", "", text), { scope: "col" })));
  made.append(header);
  for (const cells of rows) {
    const row = element("tr");
    row.append(
      ...cells.map((text, column) =>
        column === 0 ? Object.assign(element("th", "", text), { scope: "row" }) : element("td", "", text),
      ),
    );
    made.append(row);
  }
  return made;
}

function tipRows(tip: HTMLElement, title: string, rows: [swatch: string, label: string, value: string][]): void {
  tip.replaceChildren(element("span", "tip-title", title));
  for (const [swatch, text, value] of rows) {
    const name = element("span", "tip-label");
    if (swatch) name.append(element("i", `swatch ${swatch}`));
    name.append(text);
    tip.append(name, element("span", "tip-value", value));
  }
  tip.hidden = false;
}

/** Places the tooltip centred on `x` inside the chart, with its top at `y`. */
function placeTip(view: View, x: number, y: number): void {
  const left = Math.max(0, Math.min(x - view.tip.offsetWidth / 2, view.width - view.tip.offsetWidth));
  view.tip.style.left = `${left}px`;
  view.tip.style.top = `${y}px`;
}

/**
 * Draws a download and upload series: stacked bars, two lines over a filled area, or two lines with
 * a point marker per value (round for download, square for upload). `live` charts change every few
 * seconds, so their text alternative is the summary alone instead of a table. A `compact` chart, for
 * the menu bar popover, has the Mac look with smaller axis text; its value axis is a narrow column
 * of plain numbers under the top value, which alone carries the unit, and its first and last time
 * labels sit at the plot's edges.
 */
export function seriesChart(
  host: HTMLElement,
  name: string,
  chart: Chart,
  style: Style,
  options: { height?: number; live?: boolean; compact?: boolean } = {},
): void {
  const height = options.height ?? 200;
  const alternative = options.live
    ? element("p", "", chart.summary)
    : table(
        name,
        ["Time", "Download", "Upload", ...(style === "bars" ? ["Total"] : [])],
        chart.points.map((point) => [
          point.label,
          point.down_text,
          point.up_text,
          ...(point.total_text === null ? [] : [point.total_text]),
        ]),
      );
  show(host, name, chart, alternative, (view) => {
    view.count = chart.points.length;
    view.columns = 0;
    view.draw = (width) => {
      // The wide desktop layout has smaller axis text and starts a label at its slot's left edge, as the native Mac charts do.
      const compact = options.compact ?? false;
      const wide = compact || wideDesktop();
      const charWidth = compact ? COMPACT_LABEL_CHAR_WIDTH : wide ? WIDE_LABEL_CHAR_WIDTH : LABEL_CHAR_WIDTH;
      const ticks = chart.y_ticks;
      const top = ticks[ticks.length - 1]?.value || 1;
      // Every tick is a number and the same unit, so the number alone is the text before the space.
      const number = (text: string) => text.split(" ")[0];
      const left = compact
        ? Math.max(...ticks.slice(0, -1).map((tick) => number(tick.label).length), 1) * charWidth + 6
        : Math.max(...ticks.map((tick) => tick.label.length), 1) * charWidth + 10;
      const [right, above, below] = [8, 10, 22];
      const plotWidth = Math.max(1, width - left - right);
      const plotHeight = height - above - below;
      const slotWidth = plotWidth / chart.slots;
      const x = (slot: number) => left + (slot + 0.5) * slotWidth;
      const y = (value: number) => above + plotHeight * (1 - Math.min(value, top) / top);
      const root = canvas(view, width, height);

      ticks.forEach((tick, index) => {
        const line = y(tick.value);
        root.append(
          svg("line", "grid", { x1: left, x2: width - right, y1: line, y2: line }),
          !compact
            ? label(tick.label, left - 6, line + 4, "end")
            : index === ticks.length - 1
              ? label(tick.label, 0, line - 3, "start")
              : label(number(tick.label), left - 4, line + 3, "end"),
        );
      });
      const widest = Math.max(...chart.x_marks.map((mark) => mark.label.length), 1) * charWidth + (wide ? 8 : 12);
      let every = 1;
      while ((chart.x_marks.length / every) * widest > plotWidth) every *= 2;
      chart.x_marks.forEach((mark, index) => {
        if (index % every !== 0) return;
        if (compact) {
          const last = mark.slot === chart.slots - 1;
          const at = mark.slot === 0 ? left : last ? width - right : x(mark.slot);
          root.append(label(mark.label, at, height - 6, mark.slot === 0 ? "start" : last ? "end" : "middle"));
          return;
        }
        const start = x(mark.slot) - (style === "bars" ? slotWidth / 2 - 2 : 0);
        // A label that would run past the right edge is left out rather than cut off.
        if (wide && start + mark.label.length * charWidth > width) return;
        root.append(
          wide ? label(mark.label, start, height - 6, "start") : label(mark.label, x(mark.slot), height - 6, "middle"),
        );
      });

      const cursor =
        style === "bars"
          ? svg("rect", "band", { y: above, width: slotWidth, height: plotHeight })
          : svg("line", "rule", { y1: above, y2: above + plotHeight });
      root.append(cursor);
      if (style === "bars") drawBars(root, chart.points, x, y, Math.max(1, Math.min(slotWidth * 0.72, wide ? 64 : 28)));
      else drawLines(root, chart.points, x, y, style === "points");

      view.locate = (pointerX) => {
        let nearest: number | null = null;
        chart.points.forEach((point, index) => {
          if (nearest === null || Math.abs(x(point.slot) - pointerX) < Math.abs(x(chart.points[nearest].slot) - pointerX))
            nearest = index;
        });
        return nearest;
      };
      view.mark = (index) => {
        const point = index === null ? undefined : chart.points[index];
        cursor.setAttribute("visibility", point ? "visible" : "hidden");
        view.tip.hidden = true;
        if (!point) return;
        const centre = x(point.slot);
        if (style === "bars") cursor.setAttribute("x", String(centre - slotWidth / 2));
        else {
          cursor.setAttribute("x1", String(centre));
          cursor.setAttribute("x2", String(centre));
        }
        tipRows(view.tip, point.label, [
          [style === "points" ? "down round" : "down", "Download", point.down_text],
          ["up", "Upload", point.up_text],
          ...(point.total_text === null ? [] : [["", "Total", point.total_text] as [string, string, string]]),
        ]);
        placeTip(view, centre, 0);
      };
    };
  });
}

function drawBars(
  root: SVGElement,
  points: Point[],
  x: (slot: number) => number,
  y: (value: number) => number,
  width: number,
): void {
  for (const point of points) {
    const [base, down, total] = [y(0), y(point.down), y(point.down + point.up)];
    const bar = { x: x(point.slot) - width / 2, width };
    if (point.down > 0) root.append(svg("rect", "s-down", { ...bar, y: down, height: base - down }));
    if (point.up > 0) root.append(svg("rect", "s-up", { ...bar, y: total, height: down - total }));
  }
}

function drawLines(
  root: SVGElement,
  points: Point[],
  x: (slot: number) => number,
  y: (value: number) => number,
  markers: boolean,
): void {
  if (points.length === 0) return;
  const path = (value: (point: Point) => number) =>
    points.map((point, index) => `${index ? "L" : "M"}${x(point.slot).toFixed(1)},${y(value(point)).toFixed(1)}`).join("");
  const down = path((point) => point.down);
  if (!markers) {
    const [first, last] = [x(points[0].slot), x(points[points.length - 1].slot)];
    root.append(svg("path", "a-down", { d: `${down}L${last.toFixed(1)},${y(0)}L${first.toFixed(1)},${y(0)}Z` }));
  }
  root.append(svg("path", "l-down", { d: down }), svg("path", "l-up", { d: path((point) => point.up) }));
  if (!markers) return;
  for (const point of points) {
    root.append(
      svg("circle", "s-down", { cx: x(point.slot), cy: y(point.down), r: 3.5 }),
      svg("rect", "s-up", { x: x(point.slot) - 3, y: y(point.up) - 3, width: 6, height: 6 }),
    );
  }
}

/** Draws usage by weekday and hour as a grid of cells shaded in five steps. */
export function heatmapChart(host: HTMLElement, name: string, data: Heatmap): void {
  const cells = data.rows.flatMap((row) => row.cells);
  const alternative = table(
    name,
    ["Day", ...data.hours],
    data.rows.map((row) => [row.day, ...row.cells.map((cell) => cell.value_text)]),
  );
  show(host, name, data, alternative, (view) => {
    const columns = data.hours.length;
    view.count = cells.length;
    view.columns = columns;
    view.draw = (width) => {
      const [left, gap, below] = [36, 3, 22];
      const rowHeight = wideDesktop() ? WIDE_HEAT_ROW_HEIGHT : HEAT_ROW_HEIGHT;
      const cellWidth = Math.max(1, (width - left) / columns);
      const height = data.rows.length * rowHeight + below;
      const root = canvas(view, width, height);
      const corner = (index: number) => ({
        x: left + (index % columns) * cellWidth + gap / 2,
        y: Math.floor(index / columns) * rowHeight + gap / 2,
      });
      const size = { width: Math.max(1, cellWidth - gap), height: rowHeight - gap, rx: 3 };

      data.rows.forEach((row, index) =>
        root.append(label(row.day, left - 8, index * rowHeight + rowHeight / 2 + 4, "end")),
      );
      const every = cellWidth * 3 < 46 ? 6 : 3;
      data.hours.forEach((hour, index) => {
        if (index % every === 0) root.append(label(hour, left + (index + 0.5) * cellWidth, height - 6, "middle"));
      });
      cells.forEach((cell, index) => root.append(svg("rect", `h${cell.level}`, { ...corner(index), ...size })));
      const focus = svg("rect", "cell-focus", size);
      root.append(focus);

      view.locate = (x, y) => {
        const column = Math.floor((x - left) / cellWidth);
        const row = Math.floor(y / rowHeight);
        const inside = column >= 0 && column < columns && row >= 0 && row < data.rows.length;
        return inside ? row * columns + column : null;
      };
      view.mark = (index) => {
        const cell = index === null ? undefined : cells[index];
        focus.setAttribute("visibility", cell ? "visible" : "hidden");
        view.tip.hidden = true;
        if (!cell || index === null) return;
        const at = corner(index);
        focus.setAttribute("x", String(at.x));
        focus.setAttribute("y", String(at.y));
        tipRows(view.tip, cell.label, [["", "Used", cell.value_text]]);
        const above = at.y - view.tip.offsetHeight - 6;
        placeTip(view, at.x + size.width / 2, above < 0 ? at.y + rowHeight + 2 : above);
      };
    };
  });
}
