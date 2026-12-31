// Pages. Each returns { element, live }: `live` receives every new picture of
// the controller and only touches what moves.

import { h, openMenu, select, slider, toast, toggle } from "./dom.js";
import { languages, percent, t } from "./i18n.js";
import {
  DIRECTIONS, GROUPS, LED_EFFECTS, LED_SPEEDS, NONE, OUTPUTS, PAD_BUTTONS, PRESSURE, axisName, axisOptions,
  batteryText, buttonName, buttonOptions, isRemapped, padButtonName, shortMap, standardMap, gameButtons, targetOptions, targetToValue, triggerNames, valueToTarget,
} from "./labels.js";
import { gamepad, glyph, isPressed, response, stickView, strengths, triggerCurve } from "./pad.js";
import { surface } from "./surface.js";
import { THEMES, currentTheme, setTheme } from "./theme.js";

const card = (title, ...children) =>
  h("section", { class: "card" }, title && h("h2", {}, title), children);

/** One of several big buttons, of which one is chosen. */
const choice = (chosen, title, text, onclick, ...extra) =>
  h("button", { role: "radio", "aria-checked": String(chosen), onclick }, extra, h("strong", {}, title), h("span", {}, text));

/** A line of settings: a name with a short explanation and its control. */
const setting = (title, text, control, reset) =>
  h("div", { class: "row setting" }, h("span", { class: "name" }, title, reset, h("small", {}, text)), control);

/** A line under the settings that explains the setting under the mouse or in
 * focus, so that the settings themselves take one line each. */
function explainer(usual) {
  const element = h("p", { class: "tip" }, usual);
  const explain = (target, text) => {
    const show = () => (element.textContent = text);
    target.addEventListener("pointerenter", show);
    target.addEventListener("focusin", show);
    const hide = () => (element.textContent = usual);
    target.addEventListener("pointerleave", hide);
    target.addEventListener("focusout", hide);
    return target;
  };
  return {
    element,
    explain,
    /** A setting in one line. */
    line: (title, text, control, reset) =>
      explain(h("div", { class: "row line" }, h("span", { class: "name" }, title), control, reset), t("common.sentences", { title, text })),
  };
}

/** What reaches a trigger: its own settings after those of the button. Without
 * a `side` nothing is changed. */
const triggerValues = (draft, side) =>
  Object.fromEntries(TRIGGER_SETTINGS.map(([key]) => [key, side ? draft[key][side] : key === "trigger_max_zone" ? 100 : 0]));

/** The curve with two bars: what comes in and what the game gets. */
function pressView(label, title) {
  const curve = triggerCurve(label);
  const meter = (name, kind) => {
    const line = bar(kind);
    const number = h("b");
    return { parts: [h("span", {}, name), number, line], line, number };
  };
  const real = meter(title, "real");
  const result = meter(t("press.game"));
  let output;
  return {
    element: h("div", { class: "press-view" }, curve.svg, h("div", { class: "preview" }, real.parts, result.parts)),
    set(values, source) {
      output = curve.set(values, source);
    },
    /** `word` stands instead of the number when the game gets no strength. */
    live(press, word) {
      const value = word ? 0 : output(press);
      real.line.set(press);
      real.number.textContent = percent(press);
      result.line.set(value);
      result.number.textContent = word ?? percent(value);
      curve.live(press);
    },
  };
}

/** Buttons that bring back single parts of the standard profile. `paths` look like
 * "buttons.l2.analog". A button keeps its place while there is nothing to reset. */
function resetter({ draft, usual, changed, rerender }) {
  const updates = [];
  const walk = (root, keys) => keys.reduce((value, key) => value?.[key], root);
  const same = (path) => {
    const keys = path.split(".");
    return JSON.stringify(walk(draft, keys) ?? null) === JSON.stringify(walk(usual, keys) ?? null);
  };
  const make = (kind, label, paths, content) => {
    const button = h("button", {
      class: `reset ${kind}`,
      title: t("reset.hint"),
      "aria-label": t("reset.label", { name: label }),
      onclick: () => {
        for (const path of paths) {
          const keys = path.split(".");
          const last = keys.pop();
          walk(draft, keys)[last] = structuredClone(walk(usual, [...keys, last]) ?? null);
        }
        changed();
        rerender();
      },
    }, content);
    const update = () => button.classList.toggle("off", paths.every(same));
    updates.push(update);
    update();
    return button;
  };
  return {
    /** For one line. */
    one: (label, ...paths) => make("one", label, paths, "↺"),
    /** The title of a card with a button for all of it. */
    title: (text, ...paths) => [text, make("all", text, paths, t("reset.all"))],
    same,
    changed: () => {
      changed();
      for (const update of updates) update();
    },
  };
}

/** A thin bar; `set` takes a value from 0 to 1. */
function bar(kind = "") {
  const fill = h("i");
  const element = h("span", { class: `bar ${kind}` }, fill);
  element.set = (value) => (fill.style.transform = `scaleX(${value})`);
  element.set(0);
  return element;
}

export function gamepadScreen({ app, live, active }) {
  const pad = gamepad();
  const status = h("p", { class: "status" });
  const notice = h("div", { class: "notice", hidden: true });
  const output = active.output;

  const bars = PRESSURE.map((button) => [button, bar(button)]);
  const chips = PAD_BUTTONS.map((id) => h("span", { class: "chip" }, padButtonName(output, id)));
  const triggers = triggerNames(output).map((name) => [name, bar()]);
  const sticks = [stickView(t("stick.left")), stickView(t("stick.right"))];
  sticks[0].setZone(active.left_stick, active.left_shape);
  sticks[1].setZone(active.right_stick, active.right_shape);
  const tilt = stickView(t("tilt.name"));
  tilt.setZone({ up: { deadzone: 0 }, down: { deadzone: 0 }, left: { deadzone: 0 }, right: { deadzone: 0 } });

  const element = h(
    "div",
    { class: "page" },
    h("header", {}, h("div", {}, h("h1", {}, "DualShock 3"), status)),
    h(
      "div",
      { class: "content" },
      notice,
      h("div", { class: "stage" }, pad.svg),
      h(
        "div",
        { class: "grid three" },
        card(
          t("output.seen", { pad: OUTPUTS[output].pad }),
          h("div", { class: "chips" }, chips),
          triggers.map(([name, line]) => h("div", { class: "meter" }, h("span", {}, name), line)),
        ),
        card(
          t("gamepad.sticks"),
          h(
            "div",
            { class: "sticks" },
            [[t("stick.left_short"), sticks[0]], [t("stick.right_short"), sticks[1]], [t("tilt.name"), tilt]].map(([name, view]) =>
              h("figure", {}, view.svg, h("figcaption", {}, name)),
            ),
          ),
        ),
        card(
          t("gamepad.pressure"),
          h(
            "div",
            { class: "meters" },
            bars.map(([button, line]) => h("div", { class: "meter" }, glyph(button), line)),
          ),
        ),
      ),
    ),
  );

  let noticeText;
  let shown = null;
  const paintLeds = () => pad.setLeds(shown ? ledsOn(active.leds, shown.battery) : [false, false, false, false]);
  const update = (picture) => {
    const controller = picture?.controller ?? null;
    pad.live(controller);
    shown = controller;
    paintLeds();
    status.textContent = controller
      ? [app.demo ? t("gamepad.demo") : t("gamepad.connected"), batteryText(controller.battery), t("gamepad.profile", { name: active.name })].join(" · ")
      : picture?.starting ? t("pad.starting") : t("pad.disconnected");

    const text = noticeFor(picture);
    if (text !== noticeText) {
      noticeText = text;
      notice.hidden = !text;
      notice.replaceChildren(...(text ? [h("strong", {}, text[0]), h("p", {}, text[1])] : []));
    }

    const strength = strengths(controller);
    for (const [button, line] of bars) line.set(strength[button]);
    chips.forEach((chip, i) => chip.classList.toggle("on", Boolean((picture?.pad_buttons ?? 0) & (1 << i))));
    triggers.forEach(([, line], i) => line.set(picture?.triggers[i] ?? 0));
    const raw = controller?.sticks ?? [128, 128, 128, 128];
    sticks[0].live(raw.slice(0, 2), picture?.left_stick ?? [0, 0]);
    sticks[1].live(raw.slice(2, 4), picture?.right_stick ?? [0, 0]);
    // Shown the way the mapper reads it: X grows with the left grip down.
    const [x, y] = controller?.tilt ?? [0, 0];
    tilt.live([128 - x * 128, 128 - y * 128], [-x, y]);
  };
  update(live);
  animateLeds(element, active.leds, paintLeds);
  return { element, live: update };
}

function noticeFor(picture) {
  if (!picture) return null;
  if (picture.starting) {
    return [
      t("notice.starting"),
      t("notice.starting.text"),
    ];
  }
  if (!picture.controller) {
    return [
      t("notice.connect"),
      t("notice.connect.text"),
    ];
  }
  if (picture.output_error) {
    return [
      t("notice.output"),
      t("notice.output.text", { error: picture.output_error }),
    ];
  }
  return null;
}

/** Repaints an LED animation for as long as `element` is on the page. */
function animateLeds(element, leds, paint) {
  if (!leds.animation) return;
  let shown = false;
  const timer = setInterval(() => {
    if (element.isConnected) shown = true;
    else if (shown) return clearInterval(timer);
    if (!document.hidden) paint();
  }, 50);
}

/** The same rule as `LedState::from_profile` in ds3-driver. */
function ledsOn(leds, battery) {
  if (leds.custom) return leds.custom;
  if (leds.animation) {
    const { effect, speed } = leds.animation;
    const frames = LED_EFFECTS[effect];
    const frame = frames[Math.floor(performance.now() / LED_SPEEDS[speed]) % frames.length];
    return [0, 1, 2, 3].map((led) => Boolean(frame & (1 << led)));
  }
  const lit =
    battery.kind === "level" ? Math.max(1, battery.level - 1) : battery.kind === "unknown" ? 1 : 4;
  return [0, 1, 2, 3].map((led) => led < lit);
}

export function layoutTab(context) {
  const { draft, rerender, standard, find, setFind, openTab } = context;
  const reset = resetter(context);
  const { changed } = reset;
  const paths = (button) => [`buttons.${button}.digital`, `buttons.${button}.analog`];
  const rows = {};
  /** Marks a button that differs from the standard layout. */
  const mark = (button) => {
    const map = draft.buttons[button];
    const remapped = isRemapped(button, map);
    rows[button].classList.toggle("remapped", remapped);
    pad.setLabel(button, remapped && shortMap(draft.output, map));
  };
  const row = (button) => {
    const map = draft.buttons[button];
    const name = buttonName(button);
    const list = select(t("layout.in_game", { name }), map.digital ?? NONE, buttonOptions(draft.output), (value) => {
      map.digital = value || null;
      mark(button);
      changed();
    });
    // The word after the name is added by the style, only in the open list.
    const usual = standardMap(button);
    const standard = [...list.options].find((option) => option.value === (usual.digital ?? NONE));
    standard.classList.add("standard");
    standard.dataset.note = t("layout.default");
    rows[button] = h(
      "div",
      { class: `row key-row ${button}` },
      glyph(button),
      h(
        "span",
        { class: "name" },
        name,
        map.analog &&
          h("span", { class: "goes" }, h(
            "button",
            { class: "link", title: t("layout.open_sensors"), onclick: () => openTab("sensors") },
            axisName(draft.output, map.analog),
          ), reset.one(name, ...paths(button))),
        // A trigger that is still in its place is already named by the link.
        (!map.analog || map.analog !== usual.analog) &&
          h("small", { class: "usual" }, t("layout.usually", { name: shortMap(draft.output, usual) }), !map.analog && reset.one(name, ...paths(button))),
      ),
      list,
    );
    return rows[button];
  };

  const reveal = (button) => {
    rows[button].scrollIntoView({ block: "nearest" });
    rows[button].querySelector("select").focus({ preventScroll: true });
  };
  const pad = gamepad(reveal);
  const floor = surface();
  const usualHint = t("layout.hint");
  const hint = h("p", { class: "hint" }, usualHint);
  /** While remapped buttons are held, tells what the game gets instead. */
  const tell = (held) => {
    const text = held.map((button) => `${buttonName(button)} → ${shortMap(draft.output, draft.buttons[button])}`).join("   ");
    hint.classList.toggle("result", Boolean(text));
    if (hint.textContent !== (text || usualHint)) hint.textContent = text || usualHint;
  };

  const element = h(
    "div",
    { class: "content" },
    h(
      "div",
      { class: "split" },
      h(
        "div",
        { class: "stage" },
        floor.canvas,
        pad.svg,
        hint,
        h(
          "label",
          { class: "inline" },
          toggle(t("layout.find"), find, setFind),
          t("layout.find"),
        ),
      ),
      h(
        "div",
        { class: "side" },
        card(
          t("output.title"),
          h(
            "div",
            { class: "choices", role: "radiogroup", "aria-label": t("output.title") },
            Object.entries(OUTPUTS).map(([id, output]) =>
              choice(draft.output === id, output.pad, t(`output.${id}`), () => {
                draft.output = id;
                changed();
                rerender();
              }),
            ),
          ),
        ),
        card(
          t("layout.standard"),
          h("p", { class: "hint" }, t("layout.standard.hint")),
          h("button", { class: "ghost", onclick: standard }, t("reset.all")),
        ),
      ),
    ),
    h("div", { class: "grid groups" }, GROUPS.map(([title, buttons]) => card(reset.title(t(title), ...buttons.flatMap(paths)), buttons.map(row)))),
  );
  Object.keys(rows).forEach(mark);

  let before = null;
  const paintLeds = () => pad.setLeds(ledsOn(draft.leds, before?.battery ?? { kind: "unknown" }));
  animateLeds(element, draft.leds, paintLeds);
  return {
    element,
    live(picture) {
      const controller = picture?.controller ?? null;
      pad.live(controller, (button) => gameButtons(draft.buttons[button]));
      floor.live(controller);
      for (const [button, line] of Object.entries(rows)) {
        const pressed = isPressed(controller, button);
        line.classList.toggle("pressed", pressed);
        if (find && pressed && before && !isPressed(before, button)) reveal(button);
      }
      tell(Object.keys(rows).filter((button) => isPressed(controller, button) && isRemapped(button, draft.buttons[button])));
      before = controller;
      paintLeds();
    },
  };
}

const SHAPES = ["direct", "round", "square", "cross"];
const OPPOSITE = { up: "down", down: "up", left: "right", right: "left" };
/** Field of the profile, the most it may be and options of the slider. */
const STICK_SETTINGS = [
  ["max_zone", 100, { min: 50 }],
  ["smoothness", 100],
  ["end_smoothness", 100],
  ["anti_deadzone", 99],
];
/** Until the app is closed: whether sliders move both sticks, in which sticks a
 * side moves the opposite one too, and which sticks show their sides. */
let both = false;
const paired = new Set();
const unfolded = new Set();

export function sticksTab(context) {
  const { draft, rerender } = context;
  const reset = resetter(context);
  const { changed } = reset;
  const views = [];
  const sticks = {};
  const names = DIRECTIONS;

  const targets = (key) => (both ? Object.values(sticks) : [sticks[key]]);
  const setZone = (key, moved, value) => {
    for (const stick of targets(key)) {
      for (const name of moved) stick.map[name].deadzone = value;
      stick.draw();
    }
    changed();
  };
  const setRange = (key, field, value) => {
    for (const stick of targets(key)) {
      stick.range[field] = value;
      stick.draw();
    }
    changed();
  };

  const option = (text, checked, onchange) => h("label", { class: "inline" }, toggle(text, checked, onchange), text);
  const stick = (title, key, shapeKey, rangeKey, offset) => {
    const map = draft[key];
    const range = draft[rangeKey];
    const shape = draft[shapeKey];
    const direct = shape === "direct";
    const tip = explainer(direct
      ? t("stick.direct_tip")
      : t("stick.tip"));
    const view = stickView(title);
    const curve = triggerCurve(title);
    const note = h("span", { class: "muted" });
    const zones = {};
    const sliders = {};
    /** The side the stick is moved to: its dead zone is on the picture. */
    let side = "right";
    const zone = slider(`${title}: ${t("setting.deadzone")}`, 0, 99, (value) => setZone(key, names, value), { disabled: direct });
    for (const [field, max, options] of STICK_SETTINGS) {
      sliders[field] = slider(`${title}: ${t(`setting.${field}`)}`, range[field], max, (value) => setRange(key, field, value), { ...options, disabled: direct });
    }
    for (const name of names) {
      zones[name] = slider(`${title}, ${t(`button.${name}`)}: ${t("setting.deadzone")}`, map[name].deadzone, 99, (value) => setZone(key, paired.has(key) ? [name, OPPOSITE[name]] : [name], value), { disabled: direct });
    }
    const drawCurve = () => {
      const { anti_deadzone, ...source } = direct ? { anti_deadzone: 0, max_zone: 100, smoothness: 0, end_smoothness: 0 } : range;
      curve.set({ ...triggerValues(draft), trigger_anti_deadzone: anti_deadzone }, { ...source, deadzone: direct ? 0 : map[side].deadzone });
    };
    const draw = () => {
      view.setZone(map, shape);
      const values = names.map((name) => map[name].deadzone);
      zone.set(Math.max(...values));
      names.forEach((name, i) => zones[name].set(values[i]));
      for (const [field] of STICK_SETTINGS) sliders[field].set(range[field]);
      note.textContent = values.every((value) => value === values[0]) ? t("sides.note") : t("sides.differ");
      drawCurve();
    };
    sticks[key] = { map, range, draw };
    draw();
    views.push((picture) => {
      const raw = picture?.controller?.sticks.slice(offset, offset + 2) ?? [128, 128];
      view.live(raw, picture?.[key] ?? [0, 0]);
      const [x, y] = raw.map((value) => Math.max(-1, Math.min(1, (value - 128) / 127)));
      const press = Math.max(Math.abs(x), Math.abs(y));
      const now = press < 0.05 ? side : Math.abs(x) >= Math.abs(y) ? (x < 0 ? "left" : "right") : y < 0 ? "up" : "down";
      if (now !== side) {
        side = now;
        drawCurve();
      }
      curve.live(press);
    });
    const sides = h(
      "details",
      { class: "sides", open: unfolded.has(key), ontoggle: () => unfolded[sides.open ? "add" : "delete"](key) },
      h("summary", { "aria-label": `${title}: ${t("sides.title")}` }, t("sides.title"), note, h("span", { class: "fold", "data-open": t("sides.open"), "data-close": t("sides.close") })),
      !direct && option(t("sides.paired"), paired.has(key), (on) => paired[on ? "add" : "delete"](key)),
      names.map((name) =>
        h(
          "div",
          { class: "row wide" },
          h("span", { class: "name" }, t(`button.${name}`), reset.one(`${title}, ${t(`button.${name}`)}`, `${key}.${name}`)),
          select(`${title}, ${t(`button.${name}`)}`, targetToValue(map[name].target), targetOptions(draft.output), (value) => {
            map[name].target = valueToTarget(value);
            changed();
          }),
          zones[name],
        ),
      ),
    );
    return card(
      reset.title(title, key, shapeKey, rangeKey),
      h(
        "div",
        { class: "segments", role: "radiogroup", "aria-label": `${title}: ${t("shape.title")}` },
        SHAPES.map((id) =>
          tip.explain(h(
            "button",
            {
              role: "radio",
              "aria-checked": String(shape === id),
              "aria-label": `${title}: ${t(`shape.${id}`)}`,
              onclick: () => {
                if (shape === id) return;
                draft[shapeKey] = id;
                changed();
                rerender();
              },
            },
            t(`shape.${id}`),
          ), t(`shape.${id}.hint`)),
        ),
      ),
      h(
        "div",
        { class: "stick-views" },
        h("figure", {}, view.svg, h("figcaption", {}, h("span", { class: "dot raw" }), t("stick.raw"), " ", h("span", { class: "dot out" }), t("stick.game"))),
        h("figure", {}, curve.svg, h("figcaption", {}, t("stick.curve"))),
      ),
      h(
        "div",
        { class: direct ? "unused" : "" },
        tip.line(t("setting.deadzone"), t("stick.deadzone"), zone, reset.one(`${title}, ${t("setting.deadzone")}`, ...names.map((name) => `${key}.${name}.deadzone`))),
        STICK_SETTINGS.map(([field]) => tip.line(t(`setting.${field}`), t(`stick.${field}`), sliders[field], reset.one(`${title}, ${t(`setting.${field}`)}`, `${rangeKey}.${field}`))),
      ),
      tip.element,
      sides,
    );
  };

  const element = h(
    "div",
    { class: "content" },
    option(t("stick.both"), both, (on) => (both = on)),
    h(
      "div",
      { class: "grid pair tight" },
      stick(t("stick.left"), "left_stick", "left_shape", "left_range", 0),
      stick(t("stick.right"), "right_stick", "right_shape", "right_range", 2),
    ),
  );
  return { element, live: (picture) => views.forEach((view) => view(picture)) };
}

const PRESS_SETTINGS = [
  ["deadzone", 99],
  ["max_zone", 100, { min: 50 }],
  ["smoothness", 100],
  ["end_smoothness", 100],
];
const TRIGGER_SETTINGS = [...PRESS_SETTINGS, ["anti_deadzone", 99]].map(([field, ...rest]) => [`trigger_${field}`, field, ...rest]);
/** Name and explanation of a setting. */
const pressTexts = (field) => [t(`setting.${field}`), t(`press.${field}`, { full: percent(1) })];

export function triggersTab(context) {
  const { draft } = context;
  const reset = resetter(context);
  const { changed } = reset;
  const lives = [];
  const trigger = (side, i) => {
    const name = t(`trigger.${side}`, { name: triggerNames(draft.output)[i] });
    const view = pressView(name, t("press.real"));
    const tip = explainer(t("trigger.tip"));
    let press = 0;
    // The button whose settings the picture shows: the one that wins.
    const sources = Object.values(draft.buttons).filter((map) => map.analog === `${side}_trigger`);
    let source = sources[0] ?? { deadzone: 0, max_zone: 100, smoothness: 0, end_smoothness: 0 };
    // By the draft, not by what is saved: the sliders are seen at work.
    const draw = () => {
      view.set(triggerValues(draft, side), source);
      view.live(press);
    };
    lives.push((strength) => {
      let best = 0;
      let winner = source;
      press = 0;
      for (const [button, value] of Object.entries(strength)) {
        const map = draft.buttons[button];
        if (map.analog !== `${side}_trigger`) continue;
        const result = response(map)(value);
        if (result < best || value === 0 || (result === best && map !== source)) continue;
        best = result;
        press = value;
        winner = map;
      }
      if (winner === source) return view.live(press);
      source = winner;
      draw();
    });
    draw();
    return card(
      reset.title(name, ...TRIGGER_SETTINGS.map(([key]) => `${key}.${side}`)),
      view.element,
      TRIGGER_SETTINGS.map(([key, field, max, options]) => {
        const [title, text] = pressTexts(field);
        return tip.line(title, text, slider(`${name}: ${title}`, draft[key][side], max, (value) => {
          draft[key][side] = value;
          draw();
          changed();
        }, options), reset.one(`${name}, ${title}`, `${key}.${side}`));
      }),
      tip.element,
    );
  };

  return {
    element: h("div", { class: "content" }, h("div", { class: "grid pair tight" }, ["left", "right"].map(trigger))),
    live(picture) {
      const strength = strengths(picture?.controller);
      for (const show of lives) show(strength);
    },
  };
}

/** Where a sensor went before it was switched off, until the app is closed. */
const remembered = new Map();

const SENSOR_GROUPS = [
  ["group.shoulder", ["l2", "r2", "l1", "r1"]],
  ["group.face", ["triangle", "circle", "cross", "square"]],
  ["group.dpad", ["up", "right", "down", "left"]],
];

/** Until the app is closed: the sensor in the panel, whether a press on the
 * controller picks it, and how far the list is scrolled. */
let chosen = "l2";
let follow = true;
let listScroll = 0;

/** All sensors in a list, the settings of the chosen one in a panel beside it. */
export function sensorsTab(context) {
  const { id, draft } = context;
  const recall = (key, fallback) => remembered.get(`${id}:${key}`) ?? fallback;
  const remember = (key, value) => remembered.set(`${id}:${key}`, value);
  const sensors = {};
  let panelLive = () => {};

  /** A pressure sensor or a side of the tilt, seen the same way. */
  const describe = (key, button, tilt) => {
    const map = tilt ? draft.tilt[button] : draft.buttons[button];
    const root = tilt ? `tilt.${button}` : `buttons.${button}`;
    const line = bar(button);
    const mark = h("b");
    line.append(mark);
    return (sensors[key] = {
      key, button, tilt, map, root, line, mark,
      name: tilt ? t(`tilt.${button}`) : buttonName(button),
      short: buttonName(button),
      paths: tilt ? [root] : ["analog", "threshold", ...PRESS_SETTINGS.map(([field]) => field)].map((field) => `${root}.${field}`),
      value: 0,
    });
  };
  const groups = [
    ...SENSOR_GROUPS.map(([title, buttons]) => [t(title), buttons.map((button) => describe(button, button, false))]),
    [t("tilt.title"), DIRECTIONS.map((side) => describe(`tilt-${side}`, side, true))],
  ];

  /** Repaints what the list says about a sensor. */
  const paint = (sensor) => {
    const { map, mark, tilt, row, target } = sensor;
    const { axis = map.analog, button } = (tilt && map.target) || {};
    mark.hidden = tilt || !map.digital || map.threshold === 0;
    mark.style.left = `${map.threshold}%`;
    target.textContent = axis || button ? shortMap(draft.output, { analog: axis, digital: button }) : "—";
    row.classList.toggle("sent", Boolean(axis || button));
    row.classList.toggle("changed", !sensor.paths.every(list.same));
    row.setAttribute("aria-current", String(sensor.key === chosen));
  };
  const paintAll = () => Object.values(sensors).forEach(paint);
  const list = resetter({ ...context, changed: () => (context.changed(), paintAll()), rerender: () => showPanel() });

  const pick = (key) => {
    chosen = key;
    paintAll();
    showPanel();
  };
  for (const sensor of Object.values(sensors)) {
    sensor.target = h("span", { class: "to" });
    sensor.row = h("button", { class: "item", "aria-label": t("sensor.settings", { name: sensor.name }), onclick: () => pick(sensor.key) }, glyph(sensor.button), h("span", { class: "name" }, sensor.short), sensor.line, sensor.target);
  }
  const listCard = h(
    "section",
    { class: "card list", "aria-label": t("tab.sensors"), onscroll: () => (listScroll = listCard.scrollTop) },
    groups.map(([title, items]) => [h("h2", {}, list.title(title, ...items.flatMap((sensor) => sensor.paths))), items.map((sensor) => sensor.row)]),
  );
  const panel = h("section", { class: "card panel" });

  const showPanel = () => {
    const sensor = sensors[chosen];
    const { map, name, tilt, button, root } = sensor;
    const reset = resetter({ ...context, changed: list.changed, rerender: showPanel });
    const { axis = map.analog, button: pressed } = (tilt && map.target) || {};
    const on = Boolean(axis || pressed);
    const side = axis?.endsWith("_trigger") && axis.split("_")[0];
    const tip = explainer(
      side ? t("sensor.trigger_tip", { name: shortMap(draft.output, { analog: axis }) })
        : tilt ? t("sensor.tilt_tip")
        : t("sensor.press_tip"),
    );
    const view = pressView(name, tilt ? t("tilt.name") : t("press.real"));
    const draw = () => {
      view.set(triggerValues(draft, side), { max_zone: 100, smoothness: 0, end_smoothness: 0, ...map });
      panelLive();
    };
    panelLive = () => {
      const word = !on ? t("sensor.off") : pressed ? (response({ max_zone: 100, smoothness: 0, end_smoothness: 0, ...map })(sensor.value) >= 0.5 ? t("sensor.pressed") : t("sensor.released")) : undefined;
      view.live(sensor.value, word);
    };
    const field = (key, title, text, max, options) =>
      tip.line(title, text, slider(`${name}: ${title}`, map[key], max, (value) => {
        map[key] = value;
        draw();
        reset.changed();
      }, options), reset.one(`${name}, ${title}`, `${root}.${key}`));
    const power = toggle(`${name}: ${t("sensor.send_tilt")}`, on, (enabled) => {
      const memory = tilt ? sensor.key : button;
      const place = tilt ? "target" : "analog";
      if (enabled) {
        map[place] = recall(memory, tilt ? { axis: `left_${button}` } : button === "l2" ? "left_trigger" : "right_trigger");
        if (tilt && map.deadzone === 0) map.deadzone = 15;
      } else {
        remember(memory, map[place]);
        map[place] = null;
        if (tilt) map.deadzone = 0;
      }
      reset.changed();
      showPanel();
    });
    const where = !on
      ? h("span", { class: "idle" }, t("sensor.off"))
      : tilt
        ? select(`${name}: ${t("sensor.action")}`, targetToValue(map.target), targetOptions(draft.output).slice(1), (value) => {
            map.target = valueToTarget(value);
            reset.changed();
            showPanel();
          })
        : select(`${name}: ${t("sensor.target")}`, map.analog, axisOptions(draft.output), (value) => {
            map.analog = value;
            reset.changed();
            showPanel();
          });

    const focus = panel.contains(document.activeElement) ? document.activeElement.getAttribute("aria-label") : null;
    panel.replaceChildren(
      h("h2", {}, glyph(button), reset.title(name, ...sensor.paths)),
      h("div", { class: "send" }, h("label", { class: "inline" }, power, tilt ? t("sensor.send_tilt") : t("sensor.send")), where),
      view.element,
      h(
        "div",
        {},
        !tilt && field("threshold", t("sensor.threshold"), map.digital ? t("sensor.threshold.hint") : t("sensor.threshold.none"), 100, { disabled: !map.digital }),
        tilt
          ? field("deadzone", t("setting.deadzone"), t("tilt.deadzone"), 99, { disabled: !on })
          : PRESS_SETTINGS.map(([key, max, options]) => field(key, ...pressTexts(key), max, { ...options, disabled: !on })),
      ),
      tip.element,
      h("label", { class: "inline follow" }, toggle(t("sensor.follow"), follow, (value) => (follow = value)), t("sensor.follow")),
    );
    draw();
    if (focus) panel.querySelector(`[aria-label="${CSS.escape(focus)}"]`)?.focus({ preventScroll: true });
  };
  paintAll();
  showPanel();

  let before = null;
  let placed = false;
  return {
    element: h("div", { class: "content master" }, listCard, panel),
    live(picture) {
      if (!placed) listCard.scrollTop = listScroll;
      placed = true;
      const controller = picture?.controller ?? null;
      const strength = strengths(controller);
      const [x, y] = controller?.tilt ?? [0, 0];
      const tilts = { up: y, down: -y, left: x, right: -x };
      for (const sensor of Object.values(sensors)) {
        sensor.value = sensor.tilt ? Math.min(1, Math.max(0, tilts[sensor.button])) : strength[sensor.button];
        sensor.line.set(sensor.value);
      }
      // Not while a slider is being moved: it would vanish from under the mouse.
      if (follow && before && controller && !panel.querySelector("input[type=range]:active")) {
        const next = PRESSURE.find((button) => button !== chosen && isPressed(controller, button) && !isPressed(before, button));
        if (next) {
          pick(next);
          sensors[next].row.scrollIntoView({ block: "nearest" });
        }
      }
      before = controller;
      panelLive();
    },
  };
}

export function feedbackTab(context) {
  const { draft, rerender, testRumble, live } = context;
  const reset = resetter(context);
  const { changed } = reset;
  const kind = draft.leds === "battery" ? "battery" : Object.keys(draft.leds)[0];
  const custom = kind === "custom";
  const on = draft.rumble.enabled;
  const test = h("button", { class: "ghost", onclick: testRumble }, t("rumble.test"));
  const setRumble = (key, value) => {
    draft.rumble[key] = value;
    changed();
  };
  const mode = (own, title, text, value) =>
    choice(kind === own, title, text, () => {
      if (kind === own) return;
      draft.leds = value;
      changed();
      rerender();
    });
  const lights = () => {
    const on = ledsOn(draft.leds, live()?.controller?.battery ?? { kind: "charged" });
    return h(
      "div",
      { class: "leds" },
      on.map((lit, i) =>
        h(
          "button",
          {
            class: lit ? "on" : "",
            disabled: !custom,
            "aria-pressed": String(lit),
            "aria-label": t("leds.one", { number: i + 1 }),
            onclick: () => {
              draft.leds.custom[i] = !draft.leds.custom[i];
              changed();
              rerender();
            },
          },
          h("i"),
          String(i + 1),
        ),
      ),
    );
  };

  const ledOption = (key, values) =>
    select(t(`leds.${key}`), draft.leds.animation[key], [[null, Object.keys(values).map((id) => [id, t(`leds.${key}.${id}`)])]], (value) => {
      draft.leds.animation[key] = value;
      changed();
    });
  const leds = lights();
  animateLeds(leds, draft.leds, () => {
    const on = ledsOn(draft.leds);
    [...leds.children].forEach((led, i) => led.classList.toggle("on", on[i]));
  });

  const element = h(
    "div",
    { class: "content" },
    h("p", { class: "hint" }, t("rumble.test_hint")),
    h("div", { class: "grid pair" }, card(
      reset.title(t("rumble.title"), "rumble"),
      setting(
        t("rumble.enabled"),
        on ? t("rumble.enabled.on") : t("rumble.enabled.off"),
        toggle(t("rumble.enabled"), on, (value) => {
          setRumble("enabled", value);
          rerender();
        }),
        reset.one(t("rumble.enabled"), "rumble.enabled"),
      ),
      setting(
        t("rumble.left"),
        t("rumble.left.hint", { most: percent(1.5) }),
        slider(t("rumble.left"), draft.rumble.left, 150, (value) => setRumble("left", value), { disabled: !on }),
        reset.one(t("rumble.left"), "rumble.left"),
      ),
      // The controller only switches this motor on and off.
      setting(
        t("rumble.right"),
        t("rumble.right.hint"),
        toggle(t("rumble.right"), draft.rumble.right > 0, (value) => setRumble("right", value ? 100 : 0), !on),
        reset.one(t("rumble.right"), "rumble.right"),
      ),
      test,
    ),
    card(
      reset.title(t("leds.title"), "leds"),
      h(
        "div",
        { class: "choices", role: "radiogroup", "aria-label": t("leds.title") },
        mode("custom", t("leds.custom"), t("leds.custom.hint"), { custom: [true, false, false, false] }),
        mode("battery", t("leds.battery"), t("leds.battery.hint"), "battery"),
        mode("animation", t("leds.animation"), t("leds.animation.hint"), { animation: { effect: "chase", speed: "normal" } }),
      ),
      leds,
      kind === "animation" && [
        setting(t("leds.effect"), t("leds.effect.hint"), ledOption("effect", LED_EFFECTS)),
        setting(t("leds.speed"), t("leds.speed.hint"), ledOption("speed", LED_SPEEDS)),
      ],
    )),
  );
  return {
    element,
    live(picture) {
      test.disabled = !picture?.controller || !on;
    },
  };
}

/** The button in the header of a profile that says when it is switched on. Its
 * window holds the games of this profile. They are kept at once; whether it is
 * applied by itself belongs to the profile and waits to be saved. */
export function whenButton({ id, games, profiles, automatic, setAutomatic, call, invoke }) {
  const button = h("button", { class: "ghost when", "aria-haspopup": "dialog" });
  const mine = () => Object.keys(games()).filter((program) => games()[program] === id);
  let running = [];
  let popup = null;

  const act = async (command, args) => {
    await call(command, args);
    refresh();
  };
  const game = (program, note, action, onclick) =>
    h("div", { class: "row game" }, h("span", { class: "name", title: program }, program, note && h("small", {}, note)), h("button", { class: "ghost", "aria-label": `${action} ${program}`, onclick }, action));
  const fill = () => {
    const taken = games();
    const others = running.filter((program) => taken[program.toLowerCase()] !== id);
    popup.replaceChildren(
      h("h2", {}, t("when.title")),
      h("p", { class: "hint" }, t("when.hint")),
      ...mine().map((program) => game(program, null, t("games.remove"), () => act("remove_game", { program }))),
      ...(others.length > 0 ? [h("p", { class: "muted" }, t("when.running"))] : []),
      ...others.map((program) => {
        const other = profiles()[taken[program.toLowerCase()]];
        return game(program, other && t("when.taken", { name: other.name }), t("when.add"), () => act("set_game", { program, id }));
      }),
      h("button", {
        class: "ghost",
        onclick: async () => {
          try {
            const program = await invoke("pick_program");
            if (program) await act("set_game", { program, id });
          } catch (error) {
            toast(String(error), "error");
          }
        },
      }, t("games.file")),
      h(
        "label",
        { class: "row option" },
        h("span", { class: "name" }, t("when.auto"), h("small", {}, t("when.auto.hint"))),
        toggle(t("when.auto"), automatic(), (on) => {
          setAutomatic(on);
          refresh();
        }),
      ),
    );
  };
  const refresh = () => {
    const [first, ...rest] = mine();
    button.textContent = first
      ? t("when.with_game", { game: first }) + (rest.length > 0 ? ` +${rest.length}` : "")
      : automatic() ? t("when.automatic") : t("when.button");
    if (popup) fill();
  };
  let wasOpen = false;
  // The press itself closes an open window; the click must not reopen it.
  button.addEventListener("pointerdown", () => (wasOpen = popup !== null));
  button.addEventListener("click", async () => {
    if (wasOpen) return (wasOpen = false);
    const { right, bottom } = button.getBoundingClientRect();
    const own = h("div", {
      class: "menu when-popup",
      role: "dialog",
      "aria-label": t("when.title"),
      popover: "auto",
      ontoggle: (event) => {
        if (event.newState !== "closed") return;
        own.remove();
        if (popup === own) popup = null;
      },
    });
    popup = own;
    fill();
    document.body.append(own);
    own.showPopover();
    own.style.left = `${Math.max(8, right - own.offsetWidth)}px`;
    own.style.top = `${bottom + 6}px`;
    try {
      running = await invoke("running_programs");
    } catch (error) {
      toast(String(error), "error");
    }
    if (popup === own) fill();
  });
  refresh();
  return { element: button, refresh };
}

/** Programs with the profiles to use while they run. */
function gamesCard({ app, call, invoke }) {
  const profiles = app.order.map((id) => [String(id), app.profiles[id].name]);
  const { games } = app.settings;
  const add = (program) => call("set_game", { program, id: app.active });
  const attempt = async (action) => {
    try {
      await action();
    } catch (error) {
      toast(String(error), "error");
    }
  };
  const chooseRunning = (event) => {
    const { left, bottom } = event.currentTarget.getBoundingClientRect();
    return attempt(async () => {
      const programs = (await invoke("running_programs")).filter((name) => !(name.toLowerCase() in games));
      if (programs.length === 0) return toast(t("games.none"));
      openMenu(programs.map((name) => [name, () => add(name)]), left, bottom + 4);
    });
  };
  const chooseFile = () =>
    attempt(async () => {
      const program = await invoke("pick_program");
      if (program) await add(program);
    });
  return card(
    t("games.title"),
    h("p", { class: "hint" }, t("games.hint")),
    Object.entries(games).map(([program, id]) =>
      h(
        "div",
        { class: "row game" },
        h("span", { class: "name", title: program }, program),
        select(t("games.profile", { program }), String(id), [[null, profiles]], (next) => call("set_game", { program, id: Number(next) })),
        h("button", { class: "icon", title: t("games.remove"), "aria-label": `${t("games.remove")} ${program}`, onclick: () => call("remove_game", { program }) }, "✕"),
      ),
    ),
    h(
      "div",
      { class: "buttons" },
      h("button", { onclick: chooseRunning }, t("games.running")),
      h("button", { class: "ghost", onclick: chooseFile }, t("games.file")),
    ),
  );
}

/** The outcome of the last search for a new version, in the language of now. */
function updateText({ kind, detail }) {
  if (kind === "available") return t("updates.available", { version: detail });
  if (kind === "failed") return t("updates.failed", { error: t(`updates.error.${detail.kind}`, { code: detail.code }) });
  return t(`updates.${kind}`);
}

/** Offers every language under its own name. */
function languageRow(chosen, setLanguage) {
  const { language, system, languages: all } = languages();
  const { [system]: usual } = Object.fromEntries(all);
  // Whoever ended up in a language they cannot read looks for this word.
  const title = [t("settings.language"), language !== "en" && "Language"].filter(Boolean).join(" · ");
  const list = select(title, chosen ?? "", [[null, [["", t("settings.language.system", { name: usual })], ...all]]], (code) => setLanguage(code || null));
  list.id = "language";
  return h("div", { class: "row language" }, h("span", { class: "name" }, title), list);
}

export function settingsScreen({ app, call, invoke, setLanguage }) {
  const { settings } = app;
  const option = (title, text, checked, onchange, disabled) => {
    const input = toggle(title, checked, async (on) => {
      if (!(await onchange(on))) input.checked = !on;
    });
    input.disabled = Boolean(disabled);
    return h("label", { class: "row option" }, h("span", { class: "name" }, title, h("small", {}, text)), input);
  };
  const save = (key) => (on) =>
    call("save_settings", {
      startMinimized: settings.start_minimized,
      minimizeToTray: settings.minimize_to_tray,
      closeToTray: settings.close_to_tray,
      checkUpdates: settings.check_updates,
      [key]: on,
    });

  return {
    element: h(
      "div",
      { class: "page" },
      h("header", {}, h("h1", {}, t("settings.title"))),
      h(
        "div",
        { class: "content" },
        h("div", { class: "grid pair" },
        card(
          t("settings.look"),
          languageRow(settings.language, setLanguage),
          h(
            "div",
            { class: "choices themes", role: "radiogroup", "aria-label": t("settings.theme") },
            THEMES.map((id) =>
              choice(
                currentTheme() === id,
                t(`theme.${id}`),
                t(`theme.${id}.hint`),
                (event) => {
                  setTheme(id);
                  for (const button of event.currentTarget.parentElement.children) {
                    button.setAttribute("aria-checked", String(button === event.currentTarget));
                  }
                },
                h("i", { class: "swatch", "data-theme": id }, h("b"), h("b"), h("b")),
              ),
            ),
          ),
        ),
        card(
          t("settings.start"),
          option(t("settings.autostart"), t("settings.autostart.hint"), app.autostart, (enabled) => call("set_autostart", { enabled })),
          option(t("settings.minimized"), t("settings.minimized.hint"), settings.start_minimized, save("startMinimized"), !app.has_tray),
        ),
        card(
          t("settings.window"),
          option(t("settings.close"), t("settings.close.hint"), settings.close_to_tray, save("closeToTray"), !app.has_tray),
          option(t("settings.minimize"), t("settings.minimize.hint"), settings.minimize_to_tray, save("minimizeToTray"), !app.has_tray),
        ),
        gamesCard({ app, call, invoke }),
        app.broken.length > 0 &&
          card(
            t("settings.broken"),
            h("p", { class: "hint" }, t("settings.broken.hint", { files: app.broken.join(", ") })),
          ),
        card(
          t("settings.about"),
          h("p", { class: "hint" }, `ds3-app ${app.version}. ${updateText(app.updates)}`),
          option(t("updates.check"), t("updates.check.hint"), settings.check_updates, save("checkUpdates")),
          h(
            "div",
            { class: "buttons" },
            app.updates.kind === "available" &&
              h("button", { class: "primary", onclick: () => invoke("open_updates").catch((error) => toast(String(error), "error")) }, t("updates.open")),
            h("button", {
              class: "ghost",
              onclick: async (event) => {
                const button = event.currentTarget;
                button.disabled = true;
                if (!(await call("check_updates"))) button.disabled = false;
              },
            }, t("updates.check_now")),
          ),
          h("p", { class: "hint" }, t("settings.disclaimer")),
        ),
        ),
      ),
    ),
    live() {},
  };
}

