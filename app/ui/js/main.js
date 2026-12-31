// State of the window and navigation. Profiles are edited as a draft: games
// get the changes only after they are saved.

import { confirm, h, menu, openMenu, s, toast } from "./dom.js";
import { setTexts, t } from "./i18n.js";
import { BUTTONS, batteryText } from "./labels.js";
import { sortable } from "./sortable.js";
import "./theme.js";
import { feedbackTab, gamepadScreen, layoutTab, sensorsTab, settingsScreen, sticksTab, triggersTab, whenButton } from "./screens.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const TABS = {
  layout: layoutTab,
  sticks: sticksTab,
  triggers: triggersTab,
  sensors: sensorsTab,
  feedback: feedbackTab,
};

const sidebar = document.getElementById("sidebar");
const main = document.getElementById("main");

let app = null;
let live = null;
/** "gamepad", "settings" or the id of a profile. */
let page = "gamepad";
let tab = "layout";
let draft = null;
/** The standard profile, for the reset buttons. */
let usual = null;
let find = false;
let screen = { live() {} };
let bar = null;
let sidebarLive = () => {};
/** Shows on the page of a profile whether it is the active one. */
let refreshStatus = () => {};

const copy = (value) => JSON.parse(JSON.stringify(value));

/** Every button present and every empty field explicit. */
function normalize(profile) {
  const result = { left_shape: "cross", right_shape: "cross", ...copy(profile) };
  for (const key of ["left_range", "right_range"]) result[key] = { anti_deadzone: 0, max_zone: 100, smoothness: 0, end_smoothness: 0, ...result[key] };
  result.trigger_max_zone = { left: 100, right: 100, ...result.trigger_max_zone };
  for (const key of ["trigger_deadzone", "trigger_anti_deadzone", "trigger_smoothness", "trigger_end_smoothness"]) result[key] = { left: 0, right: 0, ...result[key] };
  result.rumble = { enabled: true, ...result.rumble };
  for (const button of BUTTONS) {
    result.buttons[button] = { digital: null, analog: null, threshold: 0, deadzone: 0, max_zone: 100, smoothness: 0, end_smoothness: 0, ...result.buttons[button] };
  }
  for (const directions of [result.left_stick, result.right_stick, result.tilt]) {
    for (const name of Object.keys(directions)) {
      directions[name] = { target: null, deadzone: 0, ...directions[name] };
    }
  }
  return result;
}

/** Text that does not depend on the order of keys. */
const canonical = (value) =>
  JSON.stringify(value, (_, item) =>
    item && typeof item === "object" && !Array.isArray(item)
      ? Object.fromEntries(Object.entries(item).sort(([a], [b]) => (a < b ? -1 : 1)))
      : item,
  );

const isDirty = () =>
  draft !== null && canonical(draft) !== canonical(normalize(app.profiles[page]));

/** Runs a command that returns the new state. Returns whether it worked. */
async function call(command, args) {
  try {
    app = await invoke(command, args);
    renderSidebar();
    return true;
  } catch (error) {
    toast(String(error), "error");
    return false;
  }
}

/** Like `call`, for commands that also create a profile to open. */
async function open(command, args) {
  if (blocked()) return;
  try {
    const opened = await invoke(command, args);
    if (!opened) return;
    app = opened.state;
    tab = "layout";
    show(opened.id);
  } catch (error) {
    toast(String(error), "error");
  }
}

/** Unsaved changes keep the user on the page, as in Discord. */
function blocked() {
  if (!isDirty()) return false;
  bar.classList.remove("shake");
  void bar.offsetWidth; // Restarts the animation.
  bar.classList.add("shake");
  return true;
}

function go(next) {
  if (next !== page && !blocked()) show(next);
}

function show(next) {
  page = next;
  draft = typeof page === "number" ? normalize(app.profiles[page]) : null;
  renderSidebar();
  renderMain();
}

function renderSidebar() {
  // A name being typed must not be lost. Finishing it draws the sidebar anew.
  // The same goes for a profile being dragged.
  if (sidebar.querySelector(".rename, .held")) return;
  const link = (target, ...content) =>
    h("button", { class: "nav", "aria-current": page === target ? "page" : null, onclick: () => go(target) }, content);

  const state = h("small");
  const lamp = h("i", { class: "lamp" });
  sidebarLive = () => {
    const controller = live?.controller;
    lamp.className = `lamp ${controller ? (live.output_error ? "warn" : "on") : ""}`;
    const text = controller ? batteryText(controller.battery) : live?.starting ? t("pad.starting") : t("pad.disconnected");
    if (state.textContent !== text) state.textContent = text;
  };

  const focused = sidebar.contains(document.activeElement);
  sidebar.replaceChildren(
    h("div", { class: "brand" }, "ds3-app", app.demo && h("span", { class: "badge" }, t("sidebar.demo"))),
    link("gamepad", lamp, h("span", { class: "label" }, "DualShock 3", state)),
    h(
      "div",
      { class: "section" },
      h("span", {}, t("sidebar.profiles")),
      menu(t("sidebar.add"), "+", [
        [t("profile.new"), () => open("create_profile")],
        [t("profile.import"), () => open("import_profile")],
      ]),
    ),
    h(
      "div",
      { class: "profiles" },
      app.order.map((id) => profileRow(id, app.profiles[id], link)),
    ),
    link("settings", h("span", { class: "label" }, t("settings.title")), app.updates.kind === "available" && h("span", { class: "badge on" }, t("sidebar.update"))),
  );
  if (focused) sidebar.querySelector("[aria-current]")?.focus();
  sidebarLive();
}

/** A profile in the sidebar with everything that can be done to it. */
function profileRow(id, profile, link) {
  const items = [
    id !== app.active && [t("profile.apply"), () => applyProfile(id)],
    [t("profile.rename"), () => rename()],
    [t("profile.duplicate"), () => open("duplicate_profile", { id })],
    [t("profile.export"), () => exportProfile(id)],
    Object.keys(app.profiles).length > 1 && [t("profile.delete"), () => removeProfile(id), "danger"],
  ];
  const button = link(
    id,
    h("span", { class: "label" }, profile.name),
    id === app.active && h("span", { class: "badge on" }, t("profile.active")),
  );
  button.title = profile.name;
  button.addEventListener("dblclick", () => rename());
  button.addEventListener("keydown", (event) => {
    if (event.key === "F2") rename();
    const step = event.altKey && { ArrowUp: -1, ArrowDown: 1 }[event.key];
    if (step) moveProfile(id, app.order.indexOf(id) + step);
    if (event.key === "Delete" && Object.keys(app.profiles).length > 1) removeProfile(id);
  });
  const row = h(
    "div",
    {
      class: "profile",
      "data-id": id,
      oncontextmenu: (event) => openMenu(items, event.clientX, event.clientY),
    },
    button,
    menu(t("profile.actions", { name: profile.name }), "⋯", items),
  );
  sortable(row, button, (place) => (place === null ? renderSidebar() : moveProfile(id, place)));
  return row;

  function rename() {
    // Opening the profile may have rebuilt the sidebar since.
    const place = sidebar.querySelector(`.profile[data-id="${id}"]`);
    let done = false;
    const finish = async (save) => {
      if (done) return;
      done = true;
      input.classList.remove("rename");
      const name = input.value.trim();
      if (!save || !name || name === profile.name) return renderSidebar();
      const saved = { ...app.profiles[id], name };
      if (!(await call("save_profile", { id, json: JSON.stringify(saved) }))) return renderSidebar();
      // Other changes on the page stay unsaved.
      if (page === id) draft.name = app.profiles[id].name;
      renderMain();
    };
    const input = h("input", {
      class: "rename",
      "aria-label": t("profile.new_name"),
      maxlength: 40,
      spellcheck: "false",
      value: profile.name,
      onblur: () => finish(true),
      onkeydown: (event) => {
        if (event.key === "Enter") finish(true);
        if (event.key === "Escape") finish(false);
      },
    });
    place.replaceChildren(input);
    input.focus();
    input.select();
  }
}

/** Puts a profile at another place in the list. */
async function moveProfile(id, place) {
  if (place < 0 || place >= app.order.length) return;
  const order = app.order.filter((other) => other !== id);
  order.splice(place, 0, id);
  const before = app.order;
  // Shown at once, so that the row does not jump back for a moment.
  app.order = order;
  renderSidebar();
  sidebar.querySelector(`.profile[data-id="${id}"] .nav`)?.focus({ focusVisible: false });
  if (await call("set_order", { order })) {
    sidebar.querySelector(`.profile[data-id="${id}"] .nav`)?.focus({ focusVisible: false });
    if (page === "settings") renderMain();
  } else {
    app.order = before;
    renderSidebar();
  }
}

async function applyProfile(id) {
  // The saved version would be applied, not what is on the page.
  if (id === page && blocked()) return;
  if (await call("apply_profile", { id })) {
    renderMain();
    toast(t("profile.applied", { name: app.profiles[id].name }));
  }
}

async function exportProfile(id) {
  if (id === page && blocked()) return;
  try {
    if (await invoke("export_profile", { id })) toast(t("profile.exported"));
  } catch (error) {
    toast(String(error), "error");
  }
}

async function removeProfile(id) {
  const { name } = app.profiles[id];
  if (!(await confirm(t("profile.delete_question", { name }), t("profile.delete_warning"), t("profile.delete")))) return;
  if (!(await call("delete_profile", { id }))) return;
  if (page === id) show(app.active);
  else renderMain();
  toast(t("profile.deleted", { name }));
}

function renderMain() {
  bar = null;
  refreshStatus = () => {};
  if (page === "gamepad") {
    screen = gamepadScreen({ app, live, active: app.profiles[app.active] });
    main.replaceChildren(screen.element);
  } else if (page === "settings") {
    screen = settingsScreen({ app, invoke, setLanguage, call: async (...args) => (await call(...args)) && (renderMain(), true) });
    const scroll = main.querySelector(".content")?.scrollTop ?? 0;
    main.replaceChildren(screen.element);
    main.querySelector(".content").scrollTop = scroll;
  } else {
    renderProfile();
  }
  screen.live(live);
}

/** `null` follows Windows. */
async function setLanguage(language) {
  if (!(await call("set_language", { language }))) return renderMain();
  setTexts(await invoke("get_texts"));
  renderSidebar();
  renderMain();
  document.getElementById("language")?.focus();
}

const pencil = () =>
  s("svg", { viewBox: "0 0 16 16", class: "pencil", "aria-hidden": "true" }, s("path", { d: "M2.5 13.5l.7-3L10.7 3a1.2 1.2 0 0 1 1.7 0l.6.6a1.2 1.2 0 0 1 0 1.7L5.500 12.800zM9.500 4.200l2.300 2.300" }));

function renderProfile() {
  const id = page;
  const status = () =>
    id === app.active
      ? h("span", { class: "badge on big" }, t("profile.active"))
      : h("button", { class: "primary", onclick: () => applyProfile(id) }, t("profile.apply"));
  let shown = status();
  refreshStatus = () => {
    const next = status();
    shown.replaceWith(next);
    shown = next;
    when.refresh();
  };
  const name = h("input", {
    class: "title",
    "aria-label": t("profile.name"),
    title: t("profile.name_hint"),
    maxlength: 40,
    spellcheck: "false",
    value: draft.name,
    onkeydown: (event) => event.key === "Enter" && name.blur(),
    oninput: () => {
      draft.name = name.value;
      changed();
    },
  });
  // Without a mark the name looks like plain text.
  const title = h(
    "div",
    { class: "title-box" },
    name,
    h("button", { class: "icon", title: t("profile.edit_name"), "aria-label": t("profile.edit_name"), onclick: () => (name.focus(), name.select()) }, pencil()),
  );
  const when = whenButton({
    id,
    games: () => app.settings.games,
    profiles: () => app.profiles,
    automatic: () => draft.auto_apply,
    setAutomatic: (on) => {
      draft.auto_apply = on;
      changed();
    },
    call,
    invoke,
  });
  const body = h("div", { class: "tab-body" });

  const changed = () => (bar.hidden = !isDirty());
  const renderTab = () => {
    // Rebuilding must not lose the place and the focus.
    const scroll = body.firstChild?.scrollTop ?? 0;
    const focus = body.contains(document.activeElement)
      ? document.activeElement.getAttribute("aria-label")
      : null;
    screen = TABS[tab]({
      id,
      draft,
      usual,
      changed,
      rerender: renderTab,
      find,
      live: () => live,
      setFind: (on) => {
        find = on;
        renderTab();
      },
      openTab: (next) => selectTab(next),
      standard: async () => {
        const fresh = copy(usual);
        for (const key of ["buttons", "left_stick", "right_stick", "left_shape", "right_shape", "left_range", "right_range", "trigger_deadzone", "trigger_max_zone", "trigger_anti_deadzone", "trigger_smoothness", "trigger_end_smoothness", "tilt"]) draft[key] = fresh[key];
        changed();
        renderTab();
      },
      testRumble: () => invoke("test_rumble", { left: draft.rumble.left, right: draft.rumble.right }),
    });
    body.replaceChildren(screen.element);
    screen.live(live);
    screen.element.scrollTop = scroll;
    if (focus) body.querySelector(`[aria-label="${CSS.escape(focus)}"]`)?.focus({ preventScroll: true });
  };
  const tabs = Object.keys(TABS).map((key) =>
    h("button", { role: "tab", "data-tab": key, onclick: () => selectTab(key) }, t(`tab.${key}`)),
  );
  const selectTab = (next) => {
    tab = next;
    tabs.forEach((button) => button.setAttribute("aria-selected", String(button.dataset.tab === tab)));
    body.replaceChildren();
    renderTab();
  };

  bar = h(
    "div",
    { class: "unsaved", hidden: true, role: "alert" },
    h("span", {}, t("profile.unsaved")),
    h("button", { class: "ghost", onclick: () => show(id) }, t("profile.discard")),
    h(
      "button",
      {
        class: "primary",
        onclick: async () => {
          if (await call("save_profile", { id, json: JSON.stringify(draft) })) {
            draft = normalize(app.profiles[id]);
            const scroll = screen.element.scrollTop;
            renderMain();
            screen.element.scrollTop = scroll;
            toast(id === app.active ? t("profile.saved_active") : t("profile.saved"));
          }
        },
      },
      t("profile.save"),
    ),
  );

  main.replaceChildren(
    h(
      "div",
      { class: "page" },
      h(
        "header",
        {},
        title,
        when.element,
        shown,
        bar,
      ),
      h("div", { class: "tabs", role: "tablist" }, tabs),
      body,
    ),
  );
  selectTab(tab);
  changed();
}

// The menu and the keys of a browser have no place here: reloading would lose
// unsaved changes.
document.addEventListener("contextmenu", (event) => event.preventDefault());
document.addEventListener("keydown", (event) => {
  const control = event.ctrlKey && ["KeyR", "KeyP", "KeyF", "KeyG", "KeyU", "KeyS", "KeyJ", "KeyO"].includes(event.code);
  const back = event.altKey && ["ArrowLeft", "ArrowRight"].includes(event.key);
  if (control || back || ["F3", "F5", "F7"].includes(event.key)) event.preventDefault();
});

// Subscribed first: `get_state` asks for a full picture right away.
await listen("live", ({ payload }) => {
  live = payload;
  if (!app) return;
  sidebarLive();
  screen.live(live);
});
// Changes from the tray, a started game or a connected gamepad. The page of a
// profile is not drawn anew: someone may be moving a slider.
await listen("state", ({ payload }) => {
  if (!app) return;
  const updated = canonical(app.updates) !== canonical(payload.updates);
  app = payload;
  renderSidebar();
  refreshStatus();
  if (page === "gamepad" || (page === "settings" && updated)) renderMain();
});
setTexts(await invoke("get_texts"));
usual = normalize(await invoke("standard_profile", { name: "" }));
app = await invoke("get_state");
show("gamepad");
