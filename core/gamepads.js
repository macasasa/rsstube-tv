'use strict';
// Controllers read straight from Linux, for app/gamepads.js. Chromium's own gamepad
// support keeps four places and gives them to whatever joystick shows up first. In
// Steam's Game Mode that includes the physical controllers Steam asks every game to
// skip (it plays them through virtual pads of its own), so a second controller often
// found no place. Read here, every controller counts, and Steam's list is honoured.

// From linux/input-event-codes.h.
const EV_SYN = 0, EV_KEY = 1, EV_ABS = 3;
const SYN_DROPPED = 3;
const ABS = { X: 0x00, Y: 0x01, Z: 0x02, RZ: 0x05, GAS: 0x09, BRAKE: 0x0a, HAT0X: 0x10, HAT0Y: 0x11 };

// Buttons by their Linux code, as the same actions as the browser's standard layout
// in ui/js/nav.js. X and Y are xpad's codes, which Steam's virtual pads use too.
const BUTTONS = {
  0x130: 'ok', // A
  0x131: 'back', // B
  0x133: 'alt', // X
  0x134: 'menu', // Y
  0x136: 'previous', // LB
  0x137: 'next', // RB
  0x138: 'rewind', // LT, as a button
  0x139: 'forward', // RT, as a button
  0x13b: 'play', // Start
  0x220: 'up', 0x221: 'down', 0x222: 'left', 0x223: 'right' // a d-pad of buttons
};
// Sony's drivers name the face buttons by place, so square (left) and triangle (top)
// arrive the other way round from xpad's X and Y.
const SONY = '054c';
const SONY_BUTTONS = { ...BUTTONS, 0x133: 'menu', 0x134: 'alt' };

// Whether a device's key bitmask ("B: KEY=7cdb000000000000 0 0 0 0", 64-bit words,
// the highest first, as a 64-bit kernel writes it) has this key.
function hasKey(mask, code) {
  const words = String(mask).trim().split(/\s+/).reverse();
  const word = words[Math.floor(code / 64)];
  return !!word && /^[0-9a-f]+$/i.test(word) && ((BigInt('0x' + word) >> BigInt(code % 64)) & 1n) === 1n;
}

// /proc/bus/input/devices: a block per input device. Controllers are the joysticks
// (a jsN handler) with a gamepad's A button: Linux calls tablets and flight sticks
// joysticks too, and a pen's position would read as a pushed stick. Each is read
// through its eventN node.
function parseDevices(text) {
  const devices = [];
  for (const block of String(text).split(/\n\s*\n/)) {
    const line = (prefix) => (block.split('\n').find((item) => item.startsWith(prefix)) || '').slice(prefix.length);
    const ids = /Vendor=([0-9a-f]{4}) Product=([0-9a-f]{4})/i.exec(line('I: ')) || [];
    const handlers = line('H: Handlers=').trim().split(/\s+/);
    const event = handlers.find((name) => /^event\d+$/.test(name));
    if (!event || !handlers.some((name) => /^js\d+$/.test(name)) || !hasKey(line('B: KEY='), 0x130)) continue;
    const name = /^Name="(.*)"$/.exec(line('N: ')) || [];
    devices.push({
      // The sysfs path names this one device; an eventN number is reused by the next.
      id: line('S: Sysfs=').trim() || event,
      name: name[1] || '',
      vendor: (ids[1] || '').toLowerCase(),
      product: (ids[2] || '').toLowerCase(),
      event
    });
  }
  return devices;
}

// Steam's lists of controllers a game should skip or keep, as SDL reads them:
// "0x28de/0x1102,0x045e/0x028e". null when Steam set none.
function deviceList(value) {
  if (!value) return null;
  const ids = new Set();
  for (const item of String(value).split(',')) {
    const match = /^\s*0x([0-9a-f]{1,4})\/0x([0-9a-f]{1,4})\s*$/i.exec(item);
    if (match) ids.add(`${match[1].toLowerCase().padStart(4, '0')}/${match[2].toLowerCase().padStart(4, '0')}`);
  }
  return ids;
}

function isSkipped(device, env) {
  const id = `${device.vendor}/${device.product}`;
  const only = deviceList(env.SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT);
  if (only && !only.has(id)) return true;
  const skip = deviceList(env.SDL_GAMECONTROLLER_IGNORE_DEVICES);
  return !!skip && skip.has(id);
}

// struct input_event on 64-bit Linux: two 8-byte times, then type, code, value.
const EVENT_SIZE = 24;
function decode(buffer) {
  const events = [];
  for (let at = 0; at + EVENT_SIZE <= buffer.length; at += EVENT_SIZE) {
    events.push({ type: buffer.readUInt16LE(at + 16), code: buffer.readUInt16LE(at + 18), value: buffer.readInt32LE(at + 20) });
  }
  return { events, rest: buffer.subarray(buffer.length - (buffer.length % EVENT_SIZE)) };
}

// One controller's state, from its events, as the actions it holds now. Linux sends
// only changes, so an axis is read with the range its kind of controller uses.
class Pad {
  constructor(device = {}) {
    this.buttons = device.vendor === SONY ? SONY_BUTTONS : BUTTONS;
    // Sony's sticks are 0 to 255 around 128; xpad's, Steam's and most others' are signed 16-bit.
    this.stick = device.vendor === SONY ? { center: 128, half: 128 } : { center: 0, half: 32768 };
    this.reset();
  }

  reset() {
    this.held = new Set();
    this.axes = {};
    this.triggerMax = {};
  }

  feed(event) {
    if (event.type === EV_SYN && event.code === SYN_DROPPED) { this.reset(); return; }
    if (event.type === EV_KEY && this.buttons[event.code]) {
      if (event.value) this.held.add(this.buttons[event.code]); else this.held.delete(this.buttons[event.code]);
    } else if (event.type === EV_ABS) {
      this.axes[event.code] = event.value;
      if (event.value > (this.triggerMax[event.code] || 0)) this.triggerMax[event.code] = event.value;
    }
  }

  // Analog triggers come as 0 to 255, 0 to 1023 or 0 to 32767: pressed past half of
  // the smallest of those that fits what was seen.
  trigger(code) {
    const value = this.axes[code] || 0;
    const seen = this.triggerMax[code] || 0;
    const full = seen <= 255 ? 255 : seen <= 1023 ? 1023 : 32767;
    return value > full / 2;
  }

  actions() {
    const actions = new Set(this.held);
    const hatX = this.axes[ABS.HAT0X] || 0, hatY = this.axes[ABS.HAT0Y] || 0;
    if (hatX) actions.add(hatX > 0 ? 'right' : 'left');
    if (hatY) actions.add(hatY > 0 ? 'down' : 'up');
    // The left stick as the d-pad, the way ui/js/nav.js reads it from the browser.
    const read = (code) => (code in this.axes ? (this.axes[code] - this.stick.center) / this.stick.half : 0);
    const x = read(ABS.X), y = read(ABS.Y);
    if (Math.abs(x) > 0.6 && Math.abs(x) >= Math.abs(y)) actions.add(x > 0 ? 'right' : 'left');
    else if (Math.abs(y) > 0.6) actions.add(y > 0 ? 'down' : 'up');
    if (this.trigger(ABS.Z) || this.trigger(ABS.BRAKE)) actions.add('rewind');
    if (this.trigger(ABS.RZ) || this.trigger(ABS.GAS)) actions.add('forward');
    return [...actions].sort();
  }
}

module.exports = { parseDevices, deviceList, isSkipped, decode, Pad, EVENT_SIZE };
