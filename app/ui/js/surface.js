// The moving floor under the drawing of the controller. The drawing stands
// still, the floor leans together with the real controller, and every pressed button sends a wave through it.

import { h } from "./dom.js";

const COLUMNS = 45;
const ROWS = 26;
const CALM = matchMedia("(prefers-reduced-motion: reduce)");
/** Without news from the controller an unused window stops drawing. */
const AWAKE_MS = 1500;
const WAVE_SECONDS = 1.6;

const clamp = (value) => Math.max(-1, Math.min(1, value));
/** Leaning angle in radians for a tilt in g. */
const angle = (tilt) => Math.asin(clamp(tilt)) * 0.55;

export function surface() {
  const canvas = h("canvas", { class: "surface", "aria-hidden": "true" });
  const context = canvas.getContext("2d");
  const style = getComputedStyle(document.documentElement);
  const [accent, light, second] = ["--accent", "--accent-light", "--accent-second"].map((name) => style.getPropertyValue(name).trim());
  const lean = { x: 0, y: 0 };
  const goal = { x: 0, y: 0 };
  let waves = [];
  let buttons = 0;
  let heard = 0;
  let previous = 0;
  let time = 0;
  let running = false;

  function draw() {
    const scale = Math.min(2, devicePixelRatio);
    const [width, height] = [canvas.clientWidth, canvas.clientHeight];
    if (!width || !height) return;
    if (canvas.width !== Math.round(width * scale) || canvas.height !== Math.round(height * scale)) {
      canvas.width = Math.round(width * scale);
      canvas.height = Math.round(height * scale);
    }
    context.setTransform(scale, 0, 0, scale, 0, 0);
    context.clearRect(0, 0, width, height);

    // The left side goes down with the left grip, the far side goes up with
    // the triggers.
    const roll = angle(lean.x);
    const pitch = angle(lean.y);
    const [sinR, cosR] = [Math.sin(roll), Math.cos(roll)];
    // Always seen a little from above, otherwise it would shrink to a line.
    const slope = 0.3 + pitch * 0.55;
    const [sinP, cosP] = [Math.sin(slope), Math.cos(slope)];

    const glow = context.createRadialGradient(
      width * (0.5 - sinR * 0.5), height * (0.62 - sinP * 0.35), 0,
      width * (0.5 - sinR * 0.5), height * (0.62 - sinP * 0.35), Math.max(width, height) * 0.5,
    );
    glow.addColorStop(0, `${accent}4d`);
    glow.addColorStop(1, `${accent}00`);
    context.fillStyle = glow;
    context.fillRect(0, 0, width, height);

    for (let row = 0; row < ROWS; row++) {
      const z = (row / (ROWS - 1)) * 2 - 1; // From far to near.
      for (let column = 0; column < COLUMNS; column++) {
        const x = (column / (COLUMNS - 1)) * 2 - 1;
        let y = 0.07 * Math.sin(x * 4 + time * 1.1) * Math.cos(z * 3 - time * 0.8);
        const distance = Math.hypot(x, z * 0.8);
        for (const age of waves) {
          const ring = distance - age * 1.1;
          y += 0.22 * (1 - age / WAVE_SECONDS) * Math.exp(-ring * ring * 60);
        }
        const [x1, y1] = [x * cosR - y * sinR, x * sinR + y * cosR];
        const [y2, z2] = [y1 * cosP - z * sinP, y1 * sinP + z * cosP];
        const near = 1 / (2.5 - z2);
        const left = width * (0.5 + x1 * near * 1.5);
        const top = height * (0.3 + near * 0.62 - y2 * near * 0.95);
        const edge = Math.min(1, (1 - Math.abs(x)) * 3) * Math.min(1, (1 + z) * 1.6 + 0.08) * Math.min(1, (1 - z) * 2 + 0.1);
        const high = clamp(0.5 + y * 4);
        context.globalAlpha = Math.max(0, edge * (0.3 + 0.7 * Math.max(0, high)));
        context.fillStyle = high > 0.62 ? light : high > 0.4 ? accent : second;
        const size = near * 4 + Math.max(0, y) * 9;
        context.beginPath();
        context.arc(left, top, size / 2, 0, Math.PI * 2);
        context.fill();
      }
    }
    context.globalAlpha = 1;
  }

  function frame(now) {
    // A closed tab leaves the page, and its floor stops by itself.
    if (!canvas.isConnected || (!document.hasFocus() && now - heard > AWAKE_MS)) {
      running = false;
      return;
    }
    const step = Math.min(0.05, (now - previous) / 1000);
    previous = now;
    const follow = 1 - Math.exp(-step * 14);
    lean.x += (goal.x - lean.x) * follow;
    lean.y += (goal.y - lean.y) * follow;
    if (!CALM.matches) time += step;
    waves = waves.map((age) => age + step).filter((age) => age < WAVE_SECONDS);
    draw();
    requestAnimationFrame(frame);
  }

  const wake = () => {
    if (running) return;
    running = true;
    previous = performance.now();
    requestAnimationFrame(frame);
  };
  const onFocus = () => (canvas.isConnected ? wake() : removeEventListener("focus", onFocus));
  addEventListener("focus", onFocus);

  return {
    canvas,
    live(controller) {
      [goal.x, goal.y] = controller?.tilt ?? [0, 0];
      const now = controller?.buttons ?? 0;
      if (now & ~buttons && !CALM.matches) waves = [...waves.slice(-3), 0];
      buttons = now;
      heard = performance.now();
      wake();
    },
  };
}
