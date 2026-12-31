// Names of controls. The order of BUTTONS is the bit order of the raw report,
// the order of PRESSURE is the order of its pressure bytes.

import { t } from "./i18n.js";

export const BUTTONS = [
  "select", "l3", "r3", "start", "up", "right", "down", "left", "l2",
  "r2", "l1", "r1", "triangle", "circle", "cross", "square", "ps",
];
export const PRESSURE = BUTTONS.slice(4, 16);

/** Printed on the controller, the same in every language. */
const PRINTED = {
  select: "Select", start: "Start", ps: "PS", l3: "L3", r3: "R3",
  l1: "L1", r1: "R1", l2: "L2", r2: "R2",
};
export const buttonName = (button) => PRINTED[button] ?? t(`button.${button}`);

/** Keys of the titles and the buttons under them. */
export const GROUPS = [
  ["group.face", ["triangle", "circle", "cross", "square"]],
  ["group.dpad", ["up", "right", "down", "left"]],
  ["group.shoulder", ["l1", "l2", "r1", "r2"]],
  ["group.other", ["select", "start", "ps", "l3", "r3"]],
];

export const DIRECTIONS = ["up", "down", "left", "right"];

/** Frames of LED animations; bit 0 is the first LED. The controller gets
 * the same frames from `LedEffect::frames` in ds3-core. */
export const LED_EFFECTS = {
  chase: [1, 2, 4, 8],
  bounce: [1, 2, 4, 8, 4, 2],
  fill: [0, 1, 3, 7, 15, 14, 12, 8],
  blink: [15, 0],
  alternate: [5, 10],
  twinkle: [1, 4, 10, 2, 9, 4, 3, 8],
};
/** Length of a step in milliseconds. */
export const LED_SPEEDS = { slow: 500, normal: 250, fast: 150 };

/** Order of bits in `pad_buttons` of the live picture. */
export const PAD_BUTTONS = [
  "a", "b", "x", "y", "left_bumper", "right_bumper", "back", "start", "guide",
  "left_stick", "right_stick", "dpad_up", "dpad_down", "dpad_left", "dpad_right",
];

export const OUTPUTS = {
  xbox360: { name: "XInput", pad: "Xbox 360" },
  dual_shock4: { name: "DirectInput", pad: "DualShock 4" },
};

const ARROWS = { up: "↑", down: "↓", left: "←", right: "→" };
const PAD_NAMES = {
  xbox360: {
    a: "A", b: "B", x: "X", y: "Y", left_bumper: "LB", right_bumper: "RB",
    back: "Back", start: "Start", guide: "Guide", left_stick: "LS", right_stick: "RS",
  },
  dual_shock4: {
    left_bumper: "L1", right_bumper: "R1",
    back: "Share", start: "Options", guide: "PS", left_stick: "L3", right_stick: "R3",
  },
};
/** The buttons of a DualShock 4 that have a sign instead of a name. */
const SIGNS = { a: "cross", b: "circle", x: "square", y: "triangle" };
const TRIGGERS = { xbox360: ["LT", "RT"], dual_shock4: ["L2", "R2"] };

export const triggerNames = (output) => TRIGGERS[output];
export const padButtonName = (output, button) =>
  button.startsWith("dpad_")
    ? t("pad.dpad", { arrow: ARROWS[button.slice(5)] })
    : PAD_NAMES[output][button] ?? buttonName(SIGNS[button]);

const triggerName = (output, axis) => TRIGGERS[output][["left_trigger", "right_trigger"].indexOf(axis)];
/** "left_up" is the left stick moved up. */
const stickName = (axis, short) => {
  const [stick, side] = axis.split("_");
  const arrow = ARROWS[side];
  return short ? t(`axis_short.${stick}`, { arrow }) : t(`axis.${stick}`, { arrow });
};

export function axisName(output, axis) {
  const trigger = triggerName(output, axis);
  return trigger ? t("pad.trigger", { name: trigger }) : stickName(axis, false);
}

/** The standard layout, the same as `Profile::xbox360` in ds3-core. */
const STANDARD = {
  cross: "a", circle: "b", square: "x", triangle: "y", l1: "left_bumper", r1: "right_bumper",
  l2: { analog: "left_trigger" }, r2: { analog: "right_trigger" },
  select: "back", start: "start", ps: "guide", l3: "left_stick", r3: "right_stick",
  up: "dpad_up", down: "dpad_down", left: "dpad_left", right: "dpad_right",
};
export const standardMap = (button) => {
  const map = STANDARD[button];
  return typeof map === "string" ? { digital: map } : map;
};

/** Buttons of the DualShock 3 that usually do what this one does now. A stick
 * direction has none. */
export const gameButtons = ({ digital, analog }) =>
  Object.keys(STANDARD).filter((button) => {
    const usual = standardMap(button);
    return (digital && usual.digital === digital) || (analog && usual.analog === analog);
  });

/** Whether the button does something else than in the standard layout. */
export function isRemapped(button, map) {
  const standard = standardMap(button);
  return ["digital", "analog"].some((kind) => (map[kind] ?? null) !== (standard[kind] ?? null));
}

const SHORT = { a: "✕", b: "○", x: "□", y: "△" };

/** What a button does, as short as it fits onto the drawing. */
export function shortMap(output, { digital, analog }) {
  const button = digital &&
    (ARROWS[digital.replace("dpad_", "")] ?? (output === "dual_shock4" && SHORT[digital]) ?? null);
  const names = [
    digital && (button || padButtonName(output, digital)),
    analog && (triggerName(output, analog) ?? stickName(analog, true)),
  ];
  return names.filter(Boolean).join(" + ") || t("pad.none");
}

const AXES = [
  "left_trigger", "right_trigger", "left_up", "left_down", "left_left",
  "left_right", "right_up", "right_down", "right_left", "right_right",
];

export const NONE = "";

export const buttonOptions = (output) => [
  [null, [[NONE, t("pad.unassigned")], ...PAD_BUTTONS.map((id) => [id, padButtonName(output, id)])]],
];

export const axisOptions = (output) => [[null, AXES.map((id) => [id, axisName(output, id)])]];

/** Values look like "axis:left_up" or "button:a". */
export const targetOptions = (output) => [
  [null, [[NONE, t("pad.unassigned")]]],
  [t("pad.smoothly"), AXES.map((id) => [`axis:${id}`, axisName(output, id)])],
  [t("pad.as_button"), PAD_BUTTONS.map((id) => [`button:${id}`, padButtonName(output, id)])],
];

export function targetToValue(target) {
  const entry = target && Object.entries(target)[0];
  return entry ? entry.join(":") : NONE;
}

export function valueToTarget(value) {
  if (value === NONE) return null;
  const [kind, id] = value.split(":");
  return { [kind]: id };
}

export function batteryText(battery) {
  switch (battery.kind) {
    case "level": return t("battery.level", { level: battery.level });
    case "charging": return t("battery.charging");
    case "charged": return t("battery.charged");
    default: return t("battery.unknown");
  }
}
