'use strict';
// Every controller on a Linux machine, read from its input device, so any of them can
// drive the app (core/gamepads.js says why Chromium's own reading isn't enough).
// The interface gets each controller's held actions; app.js merges them.
//
// Each device is read by a `cat` of its node. A read from Node itself would wait on
// a thread of libuv's shared pool, four by default, for as long as the app runs, and
// the file and network work of the whole app shares that pool.

const fs = require('fs');
const { spawn } = require('child_process');
const rules = require('../core/gamepads');

class Gamepads {
  constructor({ onChange, env = process.env, devicesFile = '/proc/bus/input/devices', inputDirectory = '/dev/input', every = 2000, log = () => {} }) {
    this.onChange = onChange;
    this.env = env;
    this.devicesFile = devicesFile;
    this.inputDirectory = inputDirectory;
    this.every = every;
    this.log = log;
    this.devices = new Map(); // id → {device, status, reader, pad, actions, lastInput}
    this.steamPads = new Map(); // Steam's pad number → the controller behind it
    this.timer = null;
  }

  // False where there is nothing to read (not Linux, or no input devices file).
  start() {
    if (!fs.existsSync(this.devicesFile)) return false;
    this.scan();
    // Controllers come and go; the list is read again every couple of seconds.
    this.timer = setInterval(() => this.scan(), this.every);
    return true;
  }

  stop() {
    clearInterval(this.timer);
    for (const entry of this.devices.values()) if (entry.reader) entry.reader.kill();
    this.devices.clear();
  }

  // How many controllers are being read: when any is, the interface stops reading
  // Chromium's, which would see some of the same ones again.
  readingCount() {
    return [...this.devices.values()].filter((entry) => entry.status === 'reading').length;
  }

  // For Settings, Controllers: each with the name people know it by, and for
  // Steam's pads the controller behind them.
  list() {
    return rules.describe([...this.devices.values()].map(({ device, status, lastInput }) => ({
      id: device.id, name: device.name, vendor: device.vendor, product: device.product, status, lastInput
    })), this.steamPads);
  }

  // Whose buttons the screens show: 'playstation' or 'xbox'.
  buttons() { return rules.buttonFamily(this.list()); }

  // What Steam says is behind its pads (core/gamepads.js). Steam rewrites the file
  // as controllers come and go, so it is read again with every scan.
  virtualPads() {
    const file = this.env.SteamVirtualGamepadInfo;
    if (!file) return new Map();
    try {
      return rules.parseVirtualPads(fs.readFileSync(file, 'utf8'));
    } catch {
      return new Map();
    }
  }

  scan() {
    let found;
    try {
      found = rules.parseDevices(fs.readFileSync(this.devicesFile, 'utf8'));
    } catch {
      return;
    }
    const steamPads = this.virtualPads();
    let changed = JSON.stringify([...steamPads]) !== JSON.stringify([...this.steamPads]);
    this.steamPads = steamPads;
    for (const device of found) {
      const known = this.devices.get(device.id);
      // A reader that stopped while its controller stayed (not for want of
      // permission) starts again.
      if (known && known.status === 'gone') { known.status = 'reading'; this.read(known); }
      if (known) continue;
      const entry = { device, status: rules.isSkipped(device, this.env) ? 'skipped' : 'reading', reader: null, pad: new rules.Pad(device), actions: [], lastInput: null };
      this.devices.set(device.id, entry);
      if (entry.status === 'reading') this.read(entry);
      this.log(`controller ${device.name} (${device.vendor}:${device.product}, ${device.event}): ${entry.status}`);
      changed = true;
    }
    for (const [id, entry] of this.devices) {
      if (found.some((device) => device.id === id)) continue;
      if (entry.reader) entry.reader.kill();
      this.devices.delete(id);
      if (entry.actions.length) this.onChange(id, []);
      changed = true;
    }
    if (changed) this.onChange(null, []);
  }

  read(entry) {
    const reader = spawn('cat', [`${this.inputDirectory}/${entry.device.event}`], { stdio: ['ignore', 'pipe', 'pipe'] });
    entry.reader = reader;
    let rest = Buffer.alloc(0);
    let problem = '';
    reader.stdout.on('data', (chunk) => {
      const { events, rest: left } = rules.decode(rest.length ? Buffer.concat([rest, chunk]) : chunk);
      rest = left;
      for (const event of events) entry.pad.feed(event);
      const actions = entry.pad.actions();
      if (actions.join() === entry.actions.join()) return;
      entry.actions = actions;
      entry.lastInput = Date.now();
      this.onChange(entry.device.id, actions);
    });
    reader.stderr.on('data', (chunk) => { problem += chunk; });
    reader.on('error', () => { problem = problem || 'no cat'; });
    reader.on('close', () => {
      if (this.devices.get(entry.device.id) !== entry) return;
      entry.reader = null;
      // Unplugged: the next scan drops it. Not allowed to read it: said in
      // Settings, and not tried again until it is plugged in anew.
      entry.status = /permission/i.test(problem) ? 'denied' : 'gone';
      if (entry.actions.length) { entry.actions = []; this.onChange(entry.device.id, []); }
      this.log(`controller ${entry.device.name}: ${entry.status} ${problem.trim()}`);
      this.onChange(null, []);
    });
  }
}

module.exports = { Gamepads };
