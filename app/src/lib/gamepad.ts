// Bridges the Gamepad API onto keyboard events, so every screen only has to
// handle arrows / Enter / Escape and works the same with a controller.

type Key = "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" | "Enter" | "Escape" | "ContextMenu" | "PageUp" | "PageDown" | "GamepadStart";

// Standard mapping: https://w3c.github.io/gamepad/#remapping
const BUTTONS: Record<number, Key> = {
  0: "Enter", // A
  1: "Escape", // B
  3: "ContextMenu", // Y
  4: "PageUp", // LB: previous tab
  5: "PageDown", // RB: next tab
  9: "GamepadStart", // Start / Menu: the console
  12: "ArrowUp",
  13: "ArrowDown",
  14: "ArrowLeft",
  15: "ArrowRight",
};

const DEADZONE = 0.5;
const REPEAT_DELAY = 380;
const REPEAT_RATE = 90;

export function startGamepadBridge(): () => void {
  const held = new Map<Key, number>(); // key -> next repeat time
  let raf = 0;
  // The first look after a pad appears: a Menu button already down is left
  // alone until let go. Hearth opened from the tray by holding View and Menu
  // would otherwise read it as a press, and close the console it just opened.
  // Other buttons count, so the first A after Hearth opens still works.
  let fresh = true;

  const press = (key: Key) => {
    // Every press, not just on connect: a mouse move in between switches the
    // focus rings and button hints off, and the next press brings them back.
    // Chromium never treats our scripted focus as keyboard focus, so the CSS
    // draws rings for `[data-input="gamepad"] :focus` itself.
    document.documentElement.dataset.input = "gamepad";
    const target = (document.activeElement as HTMLElement | null) ?? document.body;
    target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
    if (key === "Enter" && target instanceof HTMLElement && target.matches("button, a, [role=button]")) {
      target.click();
    }
  };

  const tick = (t: number) => {
    const down = new Set<Key>();
    for (const pad of navigator.getGamepads()) {
      if (!pad) continue;
      pad.buttons.forEach((b, i) => b.pressed && BUTTONS[i] && down.add(BUTTONS[i]));
      const [x = 0, y = 0] = pad.axes;
      if (x < -DEADZONE) down.add("ArrowLeft");
      if (x > DEADZONE) down.add("ArrowRight");
      if (y < -DEADZONE) down.add("ArrowUp");
      if (y > DEADZONE) down.add("ArrowDown");
    }
    // The pad is shared with whatever has focus: a game on another screen
    // mustn't also steer Hearth. A button still down when Hearth gets focus
    // back waits to be let go, so pressing it in the game doesn't count here.
    if (fresh) {
      fresh = false;
      if (down.has("GamepadStart")) held.set("GamepadStart", Infinity);
    }
    if (!document.hasFocus()) {
      held.clear();
      for (const key of down) held.set(key, Infinity);
      raf = requestAnimationFrame(tick);
      return;
    }
    for (const key of down) {
      const next = held.get(key);
      if (next === undefined) {
        press(key);
        held.set(key, t + REPEAT_DELAY);
      } else if (t >= next && key.startsWith("Arrow")) {
        press(key);
        held.set(key, t + REPEAT_RATE);
      }
    }
    for (const key of held.keys()) if (!down.has(key)) held.delete(key);
    raf = requestAnimationFrame(tick);
  };

  const onConnect = () => {
    document.documentElement.dataset.input = "gamepad";
    if (!raf) raf = requestAnimationFrame(tick);
  };
  const onPointer = () => {
    document.documentElement.dataset.input = "pointer";
  };

  window.addEventListener("gamepadconnected", onConnect);
  window.addEventListener("pointermove", onPointer, { passive: true });
  if (navigator.getGamepads().some(Boolean)) onConnect();

  return () => {
    cancelAnimationFrame(raf);
    window.removeEventListener("gamepadconnected", onConnect);
    window.removeEventListener("pointermove", onPointer);
  };
}
