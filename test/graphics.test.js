'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { EventEmitter } = require('events');
const { cardForVideo } = require('../core/graphics');
const { readCards, prepareVideo } = require('../app/graphics');

const card = (node, connected, boot) => ({ node, connected, boot });

test('one graphics card, or none, leaves the choice alone', () => {
  assert.equal(cardForVideo([]), null);
  assert.equal(cardForVideo([card('renderD128', true, true)]), null);
  assert.equal(cardForVideo([card('renderD128', true, true), card(null, false, false)]), null);
});

test('video goes to the card the screen is plugged into', () => {
  assert.equal(cardForVideo([card('renderD128', true, true), card('renderD129', false, false)]), 'renderD128');
  assert.equal(cardForVideo([card('renderD128', false, true), card('renderD129', true, false)]), 'renderD129');
});

test('screens on both cards, or on neither, go by where the machine started', () => {
  assert.equal(cardForVideo([card('renderD128', true, false), card('renderD129', true, true)]), 'renderD129');
  assert.equal(cardForVideo([card('renderD128', false, false), card('renderD129', false, true)]), 'renderD129');
  assert.equal(cardForVideo([card('renderD128', true, false), card('renderD129', true, false)]), null);
});

test('the cards are read as Linux lists them', (t) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'rsstube-cards-'));
  t.after(() => fs.rmSync(root, { recursive: true }));
  const write = (file, text) => { fs.mkdirSync(path.dirname(path.join(root, file)), { recursive: true }); fs.writeFileSync(path.join(root, file), text); };
  write('card1/device/boot_vga', '1\n');
  write('card1/device/drm/renderD128/dev', '');
  write('card1-HDMI-A-1/status', 'connected\n');
  write('card1-DP-1/status', 'disconnected\n');
  write('card2/device/boot_vga', '0\n');
  write('card2/device/drm/renderD129/dev', '');
  write('card2-DP-4/status', 'disconnected\n');
  // Not card1's: the name only starts the same way.
  write('card10-DP-1/status', 'connected\n');
  write('version', 'drm\n');
  assert.deepEqual(readCards(root), [card('renderD128', true, true), card('renderD129', false, false)]);
  assert.deepEqual(readCards(path.join(root, 'missing')), []);
});

// Electron's app, as far as this needs it.
function fakeApp() {
  const switches = new Map();
  return Object.assign(new EventEmitter(), { switches,
    commandLine: { hasSwitch: (name) => switches.has(name), appendSwitch: (name, value = '') => switches.set(name, value) } });
}
const TWO = [card('renderD128', true, true), card('renderD129', false, false)];

test('the card is named to Chromium, unless the person already named one', () => {
  const app = fakeApp();
  prepareVideo(app, { cards: TWO });
  assert.deepEqual([...app.switches], [['render-node-override', '/dev/dri/renderD128']]);
  const told = fakeApp();
  told.commandLine.appendSwitch('render-node-override', '/dev/dri/renderD129');
  prepareVideo(told, { cards: TWO });
  assert.equal(told.switches.get('render-node-override'), '/dev/dri/renderD129');
});

test('a crash of the graphics process, and nothing else, turns the card off for video', () => {
  const app = fakeApp();
  prepareVideo(app, { cards: [] });
  app.emit('child-process-gone', {}, { type: 'Utility', reason: 'crashed', exitCode: 1 });
  app.emit('child-process-gone', {}, { type: 'GPU', reason: 'clean-exit', exitCode: 0 });
  assert.equal(app.switches.size, 0);
  app.emit('child-process-gone', {}, { type: 'GPU', reason: 'abnormal-exit', exitCode: 8704 });
  assert.ok(app.switches.has('disable-accelerated-video-decode'));
});
