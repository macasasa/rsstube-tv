// Getting around with a controller, a remote, a keyboard or a mouse.
//
// A TV is used without a pointer, so one element always has the focus and the
// directions move it to the nearest control that way, by where things are on screen.
// A mouse or a pen works beside that: while it moves, what is under it lights up
// (<html class="pointing">), and any other input puts the pointer away again.
// Screens stack as layers (the list, a dialog over it, the player): only the top
// layer takes input, and Back closes it.

import { app } from './base.js';

const layers = [];
let listeners = [];

// A layer: {root, onAction(action) → true when handled, onBack()}.
export function pushLayer(layer) {
  layer.previous = document.activeElement;
  layers.push(layer);
  queueMicrotask(() => {
    if (layers[layers.length - 1] !== layer) return;
    const initial = layer.initial && layer.initial();
    focus(initial || first(layer.root));
  });
  return layer;
}

export function popLayer(layer) {
  const index = layers.indexOf(layer);
  if (index < 0) return;
  layers.splice(index, 1);
  const top = layers[layers.length - 1];
  if (!top) return;
  const previous = layer.previous;
  focus(previous && previous.isConnected && top.root.contains(previous) ? previous : (top.initial && top.initial()) || first(top.root));
}

// Where the focus goes when `layer` closes, in place of where it was when the layer
// opened: the player moved on to another video, and that one's tile is the place.
export function returnFocusTo(layer, element) { layer.previous = element; }

export const topLayer = () => layers[layers.length - 1] || null;

// Told about every input, whatever it does: the kid lock's idle timer listens.
export function onActivity(listener) { listeners.push(listener); }

const visible = (element) => element.isConnected && element.offsetParent !== null && !element.disabled;

function focusables(root) {
  return [...root.querySelectorAll('[data-f]')].filter(visible);
}

export function first(root) {
  return root ? focusables(root)[0] || null : null;
}

export function focus(element, block = element && element.dataset.scroll) {
  if (!element) return;
  element.focus({ preventScroll: true });
  // Keeps the focused control comfortably inside its scrolling areas.
  element.scrollIntoView({ block: block || 'center', inline: 'nearest', behavior: 'smooth' });
}

// Each zone (the side menu, the content) remembers where the focus was, so going
// back into it returns there rather than to whatever is geometrically nearest.
document.addEventListener('focusin', (event) => {
  const zone = event.target.closest && event.target.closest('[data-zone]');
  if (zone) zone._last = event.target;
});

function score(from, to, direction) {
  const horizontal = direction === 'left' || direction === 'right';
  const forward = { left: from.left - to.right, right: to.left - from.right, up: from.top - to.bottom, down: to.top - from.bottom }[direction];
  const centerGap = horizontal
    ? (direction === 'right' ? to.left + to.width / 2 - (from.left + from.width / 2) : from.left + from.width / 2 - (to.left + to.width / 2))
    : (direction === 'down' ? to.top + to.height / 2 - (from.top + from.height / 2) : from.top + from.height / 2 - (to.top + to.height / 2));
  if (centerGap <= 1 || forward < -Math.min(horizontal ? from.width : from.height, horizontal ? to.width : to.height) / 2) return null;
  // How far sideways it is: nothing when the two overlap on the other axis.
  const [a1, a2, b1, b2] = horizontal ? [from.top, from.bottom, to.top, to.bottom] : [from.left, from.right, to.left, to.right];
  const sideways = Math.max(0, Math.max(a1, b1) - Math.min(a2, b2));
  const drift = Math.abs((a1 + a2) / 2 - (b1 + b2) / 2);
  return Math.max(0, forward) + sideways * 4 + drift * 0.05;
}

// A control scrolled out of a list (a [data-clip] box) is reached from inside that
// list, which scrolls to it, never from outside: Up from the side menu's top row
// goes round to its bottom, not into lists scrolled away above.
function inView(current, element) {
  const clip = element.parentElement && element.parentElement.closest('[data-clip]');
  if (!clip || clip.contains(current)) return true;
  const area = clip.getBoundingClientRect(), rect = element.getBoundingClientRect();
  return rect.bottom > area.top + 1 && rect.top < area.bottom - 1;
}

function nearest(current, candidates, direction) {
  const from = current.getBoundingClientRect();
  let best = null, bestScore = Infinity;
  for (const candidate of candidates) {
    if (candidate === current || !inView(current, candidate)) continue;
    const value = score(from, candidate.getBoundingClientRect(), direction);
    if (value !== null && value < bestScore) { best = candidate; bestScore = value; }
  }
  return best;
}

// The control a direction leads to inside `root`, or null at its edge.
export function nearestIn(root, current, direction) {
  return nearest(current, focusables(root), direction);
}

// Where a ring wraps to: the farthest row of `root` the other way that is on screen
// (not scrolled out of a list), its control nearest the current one sideways.
export function wrapTarget(root, current, direction) {
  const box = root.getBoundingClientRect();
  const shown = focusables(root).filter((element) => {
    const rect = element.getBoundingClientRect();
    const clip = element.parentElement.closest('[data-clip]');
    const area = clip ? clip.getBoundingClientRect() : box;
    return rect.top >= area.top - 1 && rect.bottom <= area.bottom + 1;
  });
  if (!shown.length) return null;
  const tops = shown.map((element) => element.getBoundingClientRect().top);
  const edge = direction === 'up' ? Math.max(...tops) : Math.min(...tops);
  const from = current.getBoundingClientRect();
  const middle = (rect) => rect.left + rect.width / 2;
  return shown.filter((element, index) => Math.abs(tops[index] - edge) < 2)
    .sort((a, b) => Math.abs(middle(a.getBoundingClientRect()) - middle(from)) - Math.abs(middle(b.getBoundingClientRect()) - middle(from)))[0];
}

export function move(direction) {
  const layer = topLayer();
  if (!layer) return false;
  const all = focusables(layer.root);
  const current = document.activeElement;
  if (!current || !layer.root.contains(current) || !visible(current)) { focus((layer.initial && layer.initial()) || all[0]); return true; }

  // Sideways inside a row (a shelf of videos) stays in that row to its end.
  const row = current.closest('[data-row]');
  let pool = all;
  if (row && (direction === 'left' || direction === 'right')) {
    const inRow = nearest(current, all.filter((element) => row.contains(element)), direction);
    if (inRow) { focus(inRow); return true; }
    // Past its end the only way on is another zone (the side menu), never a
    // diagonal jump into the shelf above or below.
    const zone = current.closest('[data-zone]');
    pool = all.filter((element) => element.closest('[data-zone]') !== zone);
  }
  // Up and down stay in their zone while it has something that way: from a lone
  // video, Up reaches the buttons above it, never the side menu, which is nearer
  // on screen but one press Left anyway.
  const zone = current.closest('[data-zone]');
  let target = (zone && (direction === 'up' || direction === 'down') && nearest(current, pool.filter((element) => zone.contains(element)), direction))
    || nearest(current, pool, direction);
  if (!target) return false;
  const into = target.closest('[data-zone]');
  if (into && into !== zone && into._last && visible(into._last) && layer.root.contains(into._last)) target = into._last;
  focus(target);
  return true;
}

// What every input becomes: up, down, left, right, ok, back, menu, alt, play,
// previous, next, rewind, forward, search, fullscreen.
export function dispatch(action, isPointer = false) {
  if (!isPointer) pointing(false);
  for (const listener of listeners) listener(action);
  // Full screen belongs to the window, not to a screen: it works on every layer.
  if (action === 'fullscreen') { app('toggleFullscreen'); return; }
  const layer = topLayer();
  if (!layer) return;
  if (layer.onAction && layer.onAction(action) === true) return;
  if (['up', 'down', 'left', 'right'].includes(action)) { move(action); return; }
  if (action === 'ok') {
    const current = document.activeElement;
    if (current && layer.root.contains(current) && current.matches('[data-f]') && !isTyping(current)) current.click();
    return;
  }
  if (action === 'back' && layer.onBack) layer.onBack();
}

const isTyping = (element) => !!element && (element.tagName === 'INPUT' || element.tagName === 'TEXTAREA');

const KEYS = {
  ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right', Enter: 'ok', Escape: 'back', Backspace: 'back',
  BrowserBack: 'back', ContextMenu: 'menu', m: 'menu', x: 'alt', ' ': 'play', k: 'play', MediaPlayPause: 'play',
  PageUp: 'previous', PageDown: 'next', MediaTrackPrevious: 'previous', MediaTrackNext: 'next', '[': 'previous', ']': 'next',
  j: 'rewind', l: 'forward', MediaRewind: 'rewind', MediaFastForward: 'forward', '/': 'search', f: 'fullscreen'
};

document.addEventListener('keydown', (event) => {
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  const typing = isTyping(document.activeElement);
  // In a text field the keys type. Up and Down leave it, Enter sends it, Escape backs out.
  if (typing && !['ArrowUp', 'ArrowDown', 'Enter', 'Escape'].includes(event.key)) return;
  if (typing && event.key === 'Enter') {
    event.preventDefault();
    document.activeElement.dispatchEvent(new CustomEvent('send', { bubbles: true }));
    return;
  }
  const action = KEYS[event.key] || KEYS[event.key.toLowerCase()];
  if (!action) return;
  event.preventDefault();
  dispatch(action);
});

const pointing = (isOn) => document.documentElement.classList.toggle('pointing', isOn);

// A list that scrolls under a pointer lying still reports a move as well: only one
// that went somewhere counts, and only the fourth in a row: Game Mode puts its pointer
// in place with a few when the app starts. A finger has nothing to hover with.
let last = { x: null, y: null, at: -Infinity, count: 0 };
document.addEventListener('pointermove', (event) => {
  if (event.pointerType === 'touch' || (event.clientX === last.x && event.clientY === last.y)) return;
  last = { x: event.clientX, y: event.clientY, at: event.timeStamp, count: event.timeStamp - last.at < 1000 ? last.count + 1 : 1 };
  if (last.count < 4) return;
  pointing(true);
  for (const listener of pointerListeners) listener();
});
// Told while a mouse or a pen moves: the player brings its controls up.
const pointerListeners = [];
export function onPointer(listener) { pointerListeners.push(listener); }

// The bar that names the controller's buttons is a bar of buttons for a mouse. Pressing
// one leaves the focus where it is, since that is what it acts on.
const onHint = (event) => event.target.closest && event.target.closest('.hint');
const HINTS = { A: 'ok', B: 'back', X: 'alt', Y: 'menu', LB: 'previous', RB: 'next' };
document.addEventListener('click', (event) => {
  const hint = onHint(event);
  if (hint && HINTS[hint.dataset.pad]) dispatch(HINTS[hint.dataset.pad], true);
});

// Clicks and taps work too; a click on a control gives it the focus first.
document.addEventListener('mousedown', (event) => {
  if (onHint(event)) { event.preventDefault(); return; }
  for (const listener of listeners) listener('pointer');
  const control = event.target.closest && event.target.closest('[data-f]');
  if (control) control.focus({ preventScroll: true });
});
document.addEventListener('contextmenu', (event) => {
  event.preventDefault();
  const control = event.target.closest && event.target.closest('[data-f]');
  if (control) { control.focus({ preventScroll: true }); dispatch('menu', true); }
});

// ---- Controllers (the standard layout Steam Input presents: A/B/X/Y, bumpers,
// triggers, Start, d-pad, left stick; a PlayStation pad's by place).
const BUTTONS = { 0: 'ok', 1: 'back', 2: 'alt', 3: 'menu', 4: 'previous', 5: 'next', 6: 'rewind', 7: 'forward', 9: 'play',
  12: 'up', 13: 'down', 14: 'left', 15: 'right' };
const REPEATS = new Set(['up', 'down', 'left', 'right', 'rewind', 'forward']);
const held = new Map(); // action → the time it fires next

// On Linux the app reads every controller itself (app/gamepads.js) and says what
// each one holds. While it reads any, Chromium's are left alone: it sees some of the
// same controllers, and has room for only four.
const linuxPads = new Map(); // controller → its held actions
let readingLinux = 0;
let padListeners = [];
// Whose buttons the screens show (base.js padKey): the controller used last.
const showButtons = (family) => { if (family && document.documentElement.dataset.buttons !== family) document.documentElement.dataset.buttons = family; };
window.host.onGamepad(({ id, actions, reading, buttons }) => {
  readingLinux = reading;
  showButtons(buttons);
  if (id !== null) {
    if (actions.length) linuxPads.set(id, actions); else linuxPads.delete(id);
  }
  for (const listener of padListeners) listener();
});
window.host.app('controllers').then((now) => { readingLinux = now.reading; showButtons(now.buttons); }, () => {});

// Settings, Controllers: told when a controller connects, goes or is used.
export function onControllers(listener) {
  padListeners.push(listener);
  return () => { padListeners = padListeners.filter((item) => item !== listener); };
}
export const readsLinuxControllers = () => readingLinux > 0;
const lastPress = new Map(); // Chromium's pad index → when it last held something

// The controllers Chromium reports, for Settings when the app isn't reading Linux's.
export function browserControllers() {
  return [...(navigator.getGamepads ? navigator.getGamepads() : [])].filter((pad) => pad && pad.connected)
    .map((pad) => ({ id: 'browser' + pad.index, name: pad.id, status: 'reading', lastInput: lastPress.get(pad.index) || null }));
}

function poll(now) {
  const pressed = new Set();
  if (!readingLinux) {
    for (const pad of navigator.getGamepads ? navigator.getGamepads() : []) {
      if (!pad || !pad.connected) continue;
      const before = pressed.size;
      pad.buttons.forEach((value, index) => { if (value.pressed && BUTTONS[index]) pressed.add(BUTTONS[index]); });
      const [x = 0, y = 0] = pad.axes;
      if (Math.abs(x) > 0.6 && Math.abs(x) >= Math.abs(y)) pressed.add(x > 0 ? 'right' : 'left');
      else if (Math.abs(y) > 0.6) pressed.add(y > 0 ? 'down' : 'up');
      if (pressed.size > before) {
        lastPress.set(pad.index, Date.now());
        // Chromium names a pad "DualSense Wireless Controller (... Vendor: 054c ...)".
        showButtons(/054c|dualsense|dualshock|playstation/i.test(pad.id) ? 'playstation' : 'xbox');
      }
    }
  }
  // Two controllers holding one action count once: it fires when the first presses.
  for (const actions of linuxPads.values()) for (const action of actions) pressed.add(action);
  const changed = pressed.size !== held.size || [...pressed].some((action) => !held.has(action));
  if (changed && !readingLinux) for (const listener of padListeners) listener();
  for (const action of [...held.keys()]) if (!pressed.has(action)) held.delete(action);
  for (const action of pressed) {
    if (!held.has(action)) {
      // A held direction repeats after a pause, like a held key.
      held.set(action, REPEATS.has(action) ? now + 420 : Infinity);
      dispatch(action);
    } else if (now >= held.get(action)) {
      held.set(action, now + 110);
      dispatch(action);
    }
  }
  requestAnimationFrame(poll);
}
requestAnimationFrame(poll);
