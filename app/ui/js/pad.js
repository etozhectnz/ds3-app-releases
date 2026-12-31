// Drawings: the controller, the marks of its buttons and a stick with its
// dead zone.

import { s } from "./dom.js";
import { t } from "./i18n.js";
import { BUTTONS, PRESSURE, buttonName } from "./labels.js";

const BODY =
  "M150 92C118 92 96 104 84 134C62 188 38 264 34 320C31 362 50 388 82 386C112 384 130 354 152 322" +
  "C164 305 176 300 196 300H444C464 300 476 305 488 322C510 354 528 384 558 386C590 388 609 362 606 320" +
  "C602 264 578 188 556 134C544 104 522 92 490 92C470 92 456 98 442 104H198C184 98 170 92 150 92Z";

const at = (x, y) => `translate(${x} ${y})`;
const FACE = {
  triangle: "M0-10L10 7H-10Z",
  circle: "M-9 0a9 9 0 1 0 18 0a9 9 0 1 0-18 0",
  cross: "M-8-8L8 8M8-8L-8 8",
  square: "M-8-8H8V8H-8Z",
};
const ARROW = "M0-7L6 4H-6Z";
const TURN = { up: 0, right: 90, down: 180, left: 270 };

function shape(button) {
  const text = (label, x = 0, y = 4) => s("text", { x, y, class: "mark-text" }, label);
  if (FACE[button]) {
    return {
      parts: () => s("circle", { r: 21 }),
      mark: s("path", { d: FACE[button], class: `mark ${button}` }),
    };
  }
  if (button in TURN) {
    const turn = `rotate(${TURN[button]})`;
    return {
      parts: () => s("path", { d: "M-13-46H13V-18L0-5L-13-18Z", transform: turn, "stroke-linejoin": "round" }),
      mark: s("path", { d: ARROW, class: "mark arrow", transform: `${turn} translate(0 -31)` }),
    };
  }
  switch (button) {
    case "l1":
    case "r1":
      return { parts: () => s("rect", { x: -44, y: -14, width: 88, height: 34, rx: 10 }), mark: text(button.toUpperCase(), 0, 3) };
    case "l2":
    case "r2":
      return { parts: () => s("path", { d: "M-34 20C-38-6-26-20 0-20S38-6 34 20Z" }), mark: text(button.toUpperCase()) };
    case "select":
      return { parts: () => s("rect", { x: -14, y: -7, width: 28, height: 14, rx: 3 }), mark: text("Select", 0, -14) };
    case "start":
      return { parts: () => s("path", { d: "M-12-9L14 0L-12 9Z", "stroke-linejoin": "round" }), mark: text("Start", 0, -14) };
    case "ps":
      return { parts: () => s("circle", { r: 16 }), mark: text("PS") };
    default:
      return { parts: () => s("circle", { r: 32 }), mark: text(button.toUpperCase()) };
  }
}

const PLACES = {
  l2: [156, 42], r2: [484, 42], l1: [156, 78], r1: [484, 78],
  up: [148, 188], right: [148, 188], down: [148, 188], left: [148, 188],
  triangle: [492, 146], circle: [534, 188], cross: [492, 230], square: [450, 188],
  select: [278, 188], start: [362, 188], ps: [320, 222],
  l3: [238, 280], r3: [402, 280],
};

/** Centres of the labels that remapped buttons get, next to the button. */
const LABELS = {
  l2: [84, 38], r2: [556, 38], l1: [84, 81], r1: [556, 81],
  up: [148, 130], right: [220, 188], down: [148, 246], left: [76, 188],
  triangle: [492, 114], circle: [580, 188], cross: [492, 262], square: [406, 188],
  select: [270, 210], start: [370, 210], ps: [320, 250],
  l3: [238, 336], r3: [402, 336],
};

/** The whole controller. `onpick` is called with a clicked button. */
export function gamepad(onpick) {
  const hot = {};
  const groups = {};
  const node = (button) => {
    const { parts, mark } = shape(button);
    hot[button] = parts();
    hot[button].classList.add("hot", button);
    const base = parts();
    base.classList.add("key");
    const group = s("g", { transform: at(...PLACES[button]) }, base, hot[button], mark);
    if (onpick) {
      group.classList.add("pick");
      group.append(s("title", {}, buttonName(button)));
      group.addEventListener("click", () => onpick(button));
    }
    groups[button] = group;
    return group;
  };
  const well = (x, kind) => s("circle", { cx: x, cy: 280, r: kind === "body" ? 50 : 49, class: kind });
  const leds = [0, 1, 2, 3].map((led) =>
    s("rect", { x: 281 + led * 21, y: 126, width: 14, height: 6, rx: 2, class: "led" }),
  );

  const svg = s(
    "svg",
    { viewBox: "16 14 608 382", class: "gamepad", role: "img", "aria-label": "DualShock 3" },
    ["l2", "r2", "l1", "r1"].map(node),
    // The outline of the wells lies below the body, their fill above it.
    well(238, "body"),
    well(402, "body"),
    s("path", { d: BODY, class: "body" }),
    well(238, "patch"),
    well(402, "patch"),
    s("circle", { cx: 238, cy: 280, r: 42, class: "well" }),
    s("circle", { cx: 402, cy: 280, r: 42, class: "well" }),
    s("circle", { cx: 148, cy: 188, r: 60, class: "dish" }),
    s("circle", { cx: 492, cy: 188, r: 74, class: "dish" }),
    leds,
    BUTTONS.filter((button) => !/^[lr][12]$/.test(button)).map(node),
  );

  const labels = {};
  return {
    svg,
    /** Shows the new meaning of a remapped button; without `text` removes it. */
    setLabel(button, text) {
      labels[button]?.remove();
      groups[button].classList.toggle("remapped", Boolean(text));
      if (!text) return;
      const width = 14 + 7.2 * text.length;
      labels[button] = s(
        "g",
        { transform: at(...LABELS[button]), class: "remap" },
        s("rect", { x: -width / 2, y: -9, width, height: 18, rx: 6 }),
        s("text", { y: 4 }, text),
      );
      svg.append(labels[button]);
    },
    setLeds(on) {
      leds.forEach((led, i) => led.classList.toggle("on", on[i]));
    },
    /** `route` names the buttons to light instead of a held one: those the game
     * gets from it. */
    live(controller, route = (button) => [button]) {
      svg.classList.toggle("off", !controller);
      const shown = {};
      for (const [button, value] of Object.entries(strengths(controller))) {
        // A light press must be seen too, but a full one stands out.
        if (value === 0 && !isPressed(controller, button)) continue;
        for (const target of route(button)) shown[target] = Math.max(shown[target] ?? 0, value);
      }
      for (const button of BUTTONS) {
        const pressed = button in shown;
        hot[button].style.opacity = pressed ? 0.55 + 0.45 * shown[button] : 0;
        groups[button].classList.toggle("lit", pressed);
      }
      const sticks = controller?.sticks ?? [128, 128, 128, 128];
      ["l3", "r3"].forEach((button, i) => {
        const move = (raw) => ((raw - 128) / 128) * 13;
        const [x, y] = PLACES[button];
        groups[button].setAttribute(
          "transform",
          at(x + move(sticks[i * 2]), y + move(sticks[i * 2 + 1])),
        );
      });
    },
  };
}

export const isPressed = (controller, button) =>
  Boolean(controller && controller.buttons & (1 << BUTTONS.indexOf(button)));

/** Strength of every button from 0 to 1; without a sensor it is 0 or 1. */
export function strengths(controller) {
  return Object.fromEntries(
    BUTTONS.map((button) => {
      if (!controller) return [button, 0];
      const sensor = PRESSURE.indexOf(button);
      const pressed = isPressed(controller, button);
      return [button, sensor < 0 ? Number(pressed) : controller.pressure[sensor] / 255];
    }),
  );
}

/** A small mark for lists. */
export function glyph(button) {
  const box = (...children) =>
    s("svg", { viewBox: "-16 -16 32 32", class: "glyph", "aria-hidden": "true" }, children);
  if (FACE[button]) {
    return box(s("circle", { r: 14, class: "key" }), s("path", { d: FACE[button], class: `mark ${button}`, transform: "scale(.72)" }));
  }
  if (button in TURN) {
    return box(
      s("rect", { x: -14, y: -14, width: 28, height: 28, rx: 7, class: "key" }),
      s("path", { d: ARROW, class: "mark arrow", transform: `rotate(${TURN[button]})` }),
    );
  }
  const short = { select: "SEL", start: "ST", ps: "PS" }[button] ?? button.toUpperCase();
  return box(
    s("rect", { x: -14, y: -11, width: 28, height: 22, rx: 6, class: "key" }),
    s("text", { y: 3.5, class: "mark-text small" }, short),
  );
}

/** Half of the square a stick can move in, so that its corners fit too. */
const REACH = 44;

/** A stick seen from above: the ignored part, the stick and what games get. */
export function stickView(label) {
  const zone = s("path", { class: "zone" });
  const raw = s("circle", { r: 5, class: "raw" });
  const out = s("circle", { r: 9, class: "out" });
  const svg = s(
    "svg",
    { viewBox: "-60 -60 120 120", class: "stick", role: "img", "aria-label": label },
    s("rect", { x: -REACH, y: -REACH, width: 2 * REACH, height: 2 * REACH, rx: 6, class: "ring" }),
    s("circle", { r: REACH, class: "cross-line" }),
    zone,
    s("path", { d: `M${-REACH} 0H${REACH}M0 ${-REACH}V${REACH}`, class: "cross-line" }),
    out,
    raw,
  );
  const place = (dot, x, y) => {
    const limit = (value) => Math.max(-1, Math.min(1, value)) * REACH;
    dot.setAttribute("cx", limit(x));
    dot.setAttribute("cy", limit(y));
  };
  return {
    svg,
    setZone({ up, down, left, right }, shape = "cross") {
      const [u, d, l, r] = [up, down, left, right].map((map) => (map.deadzone / 100) * REACH);
      const paths = {
        square: `M${-l} ${-u}H${r}V${d}H${-l}Z`,
        round: `M0 ${-u}A${r} ${u} 0 0 1 ${r} 0A${r} ${d} 0 0 1 0 ${d}A${l} ${d} 0 0 1 ${-l} 0A${l} ${u} 0 0 1 0 ${-u}Z`,
        cross: `M${-l} ${-REACH}H${r}V${REACH}H${-l}ZM${-REACH} ${-u}H${REACH}V${d}H${-REACH}Z`,
        direct: "",
      };
      zone.setAttribute("d", paths[shape]);
    },
    /** `sticks` holds raw bytes, `sent` what games get, from -1 to 1. */
    live([rawX, rawY], [x, y]) {
      place(raw, (rawX - 128) / 128, (rawY - 128) / 128);
      place(out, x, -y);
    },
  };
}

/** What a control gives (from 0 to 1) for how far it is moved, by its settings in
 * percent. The same formula as `Response` in ds3-core. */
export function response({ deadzone, max_zone, smoothness, end_smoothness }) {
  const start = deadzone / 100;
  const range = Math.max(0.01, max_zone / 100 - start);
  const power = (percent) => 1 + (2 * percent) / 100;
  return (press) => {
    const travel = Math.min(1, Math.max(0, (press - start) / range));
    return 1 - (1 - travel ** power(smoothness)) ** power(end_smoothness);
  };
}

/** What a game gets (up) for how hard a trigger is pressed (right). `set`
 * returns it as a function. */
export function triggerCurve(label) {
  const SIZE = 100;
  const line = s("path", { class: "curve" });
  const dot = s("circle", { r: 4, class: "raw" });
  let output;
  const svg = s(
    "svg",
    { viewBox: `-4 -4 ${SIZE + 8} ${SIZE + 8}`, class: "trigger-curve", role: "img", "aria-label": t("press.chart", { name: label }) },
    s("rect", { width: SIZE, height: SIZE, rx: 6, class: "ring" }),
    s("path", { d: `M0 ${SIZE}L${SIZE} 0`, class: "cross-line" }),
    line,
    dot,
  );
  return {
    svg,
    live(press) {
      dot.setAttribute("cx", press * SIZE);
      dot.setAttribute("cy", (1 - output(press)) * SIZE);
    },
    /** `values` holds the settings of one trigger by the names in a profile,
     * `source` the button that drives it. */
    set(values, source) {
      const button = response(source);
      const trigger = response({
        deadzone: values.trigger_deadzone,
        max_zone: values.trigger_max_zone,
        smoothness: values.trigger_smoothness,
        end_smoothness: values.trigger_end_smoothness,
      });
      const low = values.trigger_anti_deadzone / 100;
      output = (press) => {
        const value = trigger(button(press));
        return value > 0 ? low + (1 - low) * value : 0;
      };
      const points = Array.from({ length: 101 }, (_, x) => {
        const point = (y) => `${x} ${((1 - y) * SIZE).toFixed(2)}`;
        const starts = output(x / 100) === 0 && output((x + 1) / 100) > 0;
        return starts ? `${point(0)}L${point(low)}` : point(output(x / 100));
      });
      line.setAttribute("d", `M${points.join("L")}`);
      return output;
    },
  };
}
