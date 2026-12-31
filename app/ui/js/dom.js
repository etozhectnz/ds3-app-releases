// Small helpers for building the page. Text always goes in as text, never as
// markup: profile names come from files of other people.

import { t } from "./i18n.js";

const SVG = "http://www.w3.org/2000/svg";

function build(element, props, children) {
  for (const [name, value] of Object.entries(props ?? {})) {
    if (value === undefined || value === null || value === false) continue;
    if (name.startsWith("on")) element.addEventListener(name.slice(2), value);
    else if (name === "value" || name === "checked") element[name] = value;
    else element.setAttribute(name, value === true ? "" : value);
  }
  element.append(...children.flat(Infinity).filter((child) => child || child === 0));
  return element;
}

export const h = (tag, props, ...children) => build(document.createElement(tag), props, children);
export const s = (tag, props, ...children) => build(document.createElementNS(SVG, tag), props, children);

/** `groups` is a list of [group label or null, [[value, text], ...]]. */
export function select(label, value, groups, onchange) {
  const option = ([id, text]) => h("option", { value: id }, text);
  const element = h(
    "select",
    { "aria-label": label, onchange: () => onchange(element.value) },
    // Shows the choice, cut with «…» if it is too long. Old WebView2 ignores it.
    h("button", { type: "button" }, h("selectedcontent")),
    groups.map(([name, options]) =>
      name ? h("optgroup", { label: name }, options.map(option)) : options.map(option),
    ),
  );
  element.value = value;
  return element;
}

export function toggle(label, checked, onchange, disabled = false) {
  const input = h("input", {
    type: "checkbox",
    role: "switch",
    class: "switch",
    "aria-label": label,
    checked,
    disabled,
    onchange: () => onchange(input.checked),
  });
  return input;
}

/** A slider with a field for the same value in percent next to it. All sliders
 * share the scale from 0 to 100, so equal values stand one under another;
 * `min` and `max` only stop the handle. */
export function slider(label, value, max, oninput, { disabled = false, min = 0 } = {}) {
  const scale = Math.max(100, max);
  const limit = (percent) => Math.min(max, Math.max(min, percent));
  const change = (percent) => {
    show(limit(percent));
    oninput(limit(percent));
  };
  const field = h("input", {
    type: "text",
    inputmode: "numeric",
    maxlength: 3,
    "aria-label": t("common.number", { name: label }),
    disabled,
    onfocus: () => field.select(),
    oninput: () => {
      const digits = field.value.replace(/\D/g, "");
      field.value = digits === "" ? "" : Math.min(max, Number(digits));
      // An empty field or a value still too small waits for the next digit.
      if (digits !== "" && Number(digits) >= min) change(Number(digits));
    },
    onblur: () => (field.value = input.value),
    onkeydown: (event) => {
      const step = { ArrowUp: 1, ArrowDown: -1 }[event.key];
      if (event.key === "Enter") field.blur();
      if (!step) return;
      event.preventDefault();
      change(input.valueAsNumber + step);
    },
  });
  const input = h("input", {
    type: "range",
    min: 0,
    max: scale,
    "aria-label": label,
    disabled,
    oninput: () => change(input.valueAsNumber),
  });
  const show = (percent) => {
    input.value = percent;
    input.style.setProperty("--fill", percent / scale);
    // The field being typed in keeps its text.
    if (document.activeElement !== field || Number(field.value) !== percent) field.value = percent;
  };
  show(value);
  const element = h("span", { class: "slider" }, input, h("span", { class: "percent" }, field, "%"));
  element.set = show;
  return element;
}

export function toast(text, kind = "ok") {
  const element = h("div", { class: `toast ${kind}` }, text);
  document.getElementById("toasts").append(element);
  setTimeout(() => element.remove(), kind === "error" ? 7000 : 3000);
}

/** Resolves to `true` if the user agreed. */
export function confirm(title, text, action) {
  return new Promise((resolve) => {
    const dialog = h(
      "dialog",
      { onclose: () => (dialog.remove(), resolve(dialog.returnValue === "yes")) },
      h(
        "form",
        { method: "dialog" },
        h("h2", {}, title),
        h("p", {}, text),
        h(
          "div",
          { class: "actions" },
          h("button", { class: "ghost", value: "no" }, t("common.cancel")),
          h("button", { class: "danger", value: "yes" }, action),
        ),
      ),
    );
    document.body.append(dialog);
    dialog.showModal();
  });
}

/** Opens a list of actions at a point: [[text, handler, class], ...]. It closes
 * by itself on a choice, a click elsewhere and Escape. */
export function openMenu(items, x, y, onclose) {
  const list = h(
    "div",
    {
      class: "menu",
      role: "menu",
      popover: "auto",
      ontoggle: (event) => {
        if (event.newState !== "closed") return;
        list.remove();
        onclose?.();
      },
      onkeydown: (event) => {
        const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
        if (!step) return;
        event.preventDefault();
        const buttons = [...list.children];
        const next = buttons.indexOf(document.activeElement) + step;
        buttons.at(next % buttons.length).focus();
      },
    },
    items.filter(Boolean).map(([text, action, kind]) =>
      h("button", { role: "menuitem", class: kind, onclick: () => (list.hidePopover(), action()) }, text),
    ),
  );
  document.body.append(list);
  list.showPopover();
  list.style.left = `${Math.max(8, Math.min(x, innerWidth - list.offsetWidth - 8))}px`;
  list.style.top = `${Math.max(8, Math.min(y, innerHeight - list.offsetHeight - 8))}px`;
  list.firstChild.focus();
}

/** A button that opens a menu under itself. */
export function menu(label, content, items) {
  let open = false;
  let wasOpen = false;
  const button = h(
    "button",
    {
      class: "icon",
      title: label,
      "aria-label": label,
      "aria-haspopup": "menu",
      "aria-expanded": "false",
      // The press itself closes an open menu; the click must not reopen it.
      onpointerdown: () => (wasOpen = open),
      onclick: () => {
        if (wasOpen) return (wasOpen = false);
        open = true;
        button.setAttribute("aria-expanded", "true");
        const { left, bottom } = button.getBoundingClientRect();
        openMenu(items, left, bottom + 4, () => {
          open = false;
          button.setAttribute("aria-expanded", "false");
        });
      },
    },
    content,
  );
  return button;
}
