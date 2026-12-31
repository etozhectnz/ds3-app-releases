// Moving a row of a list with the mouse.

/** A still press this long also takes the row, a moving one takes it at once. */
const HOLD_MS = 250;
const MIN_MOVE = 5;
/** Near an edge of a long list it scrolls by itself. */
const EDGE = 28;

/** Lets `row` be dragged by its `handle` among its neighbours. `done` gets the
 * new place, or null if the row was dropped where it was. */
export function sortable(row, handle, done) {
  handle.addEventListener("pointerdown", (event) => {
    if (event.button !== 0 || !event.isPrimary) return;
    const list = row.parentElement;
    const rows = [...list.children];
    if (rows.length < 2) return;
    const from = rows.indexOf(row);
    const start = event.clientY + list.scrollTop;
    const events = new AbortController();
    const on = (target, name, action) => target.addEventListener(name, action, { signal: events.signal, capture: true });
    let pointer = event.clientY;
    let to = from;
    let held = false;
    let frame = 0;

    const take = () => {
      if (held) return;
      held = true;
      row.setPointerCapture(event.pointerId);
      row.classList.add("held");
      for (const other of rows) if (other !== row) other.classList.add("moving");
      frame = requestAnimationFrame(scroll);
    };
    const place = () => {
      const step = rows[1].offsetTop - rows[0].offsetTop;
      const shift = Math.max(-from * step, Math.min((rows.length - 1 - from) * step, pointer + list.scrollTop - start));
      to = from + Math.round(shift / step);
      row.style.transform = `translateY(${shift}px)`;
      rows.forEach((other, at) => {
        if (other === row) return;
        const moved = at > from && at <= to ? -step : at < from && at >= to ? step : 0;
        other.style.transform = moved ? `translateY(${moved}px)` : "";
      });
    };
    const scroll = () => {
      const { top, bottom } = list.getBoundingClientRect();
      const speed = Math.min(0, pointer - top - EDGE) + Math.max(0, pointer - bottom + EDGE);
      if (speed) {
        list.scrollTop += Math.max(-12, Math.min(12, speed / 2));
        place();
      }
      frame = requestAnimationFrame(scroll);
    };
    const finish = (drop) => {
      clearTimeout(timer);
      cancelAnimationFrame(frame);
      events.abort();
      if (!held) return;
      // The release is a click for the browser, but not for the user.
      const swallow = (click) => click.stopPropagation();
      addEventListener("click", swallow, { capture: true, once: true });
      setTimeout(() => removeEventListener("click", swallow, { capture: true }));
      row.classList.remove("held");
      for (const other of rows) {
        other.classList.remove("moving");
        other.style.transform = "";
      }
      done(drop && to !== from ? to : null);
    };

    const timer = setTimeout(take, HOLD_MS);
    on(window, "pointermove", (move) => {
      pointer = move.clientY;
      if (Math.abs(pointer + list.scrollTop - start) >= MIN_MOVE) take();
      if (held) place();
    });
    on(window, "pointerup", () => finish(true));
    on(window, "pointercancel", () => finish(false));
    on(window, "blur", () => finish(false));
    on(window, "keydown", (key) => {
      if (!held) return;
      key.preventDefault();
      key.stopPropagation();
      if (key.key === "Escape") finish(false);
    });
  });
}
