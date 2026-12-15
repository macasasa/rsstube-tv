'use strict';
// Video is unpacked on the graphics card that draws the screen (core/graphics.js says
// why that has to be said), and without any card if that still goes wrong.

const fs = require('fs');
const path = require('path');
const { cardForVideo } = require('../core/graphics');

// The graphics cards as Linux lists them; none where there is no such list.
function readCards(directory = '/sys/class/drm') {
  const names = (folder) => { try { return fs.readdirSync(folder); } catch { return []; } };
  const read = (...parts) => { try { return fs.readFileSync(path.join(directory, ...parts), 'utf8').trim(); } catch { return ''; } };
  const all = names(directory);
  return all.filter((name) => /^card\d+$/.test(name)).map((card) => ({
    node: names(path.join(directory, card, 'device', 'drm')).find((name) => /^renderD\d+$/.test(name)) || null,
    // Its sockets are listed beside it: card1-HDMI-A-1.
    connected: all.some((name) => name.startsWith(card + '-') && read(name, 'status') === 'connected'),
    boot: read(card, 'device', 'boot_vga') === '1'
  }));
}

// Before the app is ready: Chromium reads this when its graphics process starts.
function prepareVideo(app, { cards = readCards(), log = () => {} } = {}) {
  const node = cardForVideo(cards);
  if (node && !app.commandLine.hasSwitch('render-node-override')) app.commandLine.appendSwitch('render-node-override', '/dev/dri/' + node);
  // Chromium starts a crashed graphics process again, with the switches of that
  // moment, and gives up on the card altogether after a few crashes. From the first
  // one on, until the app is closed, the processor unpacks the video.
  app.on('child-process-gone', (event, details) => {
    if (details.type !== 'GPU' || !['crashed', 'abnormal-exit'].includes(details.reason)) return;
    if (app.commandLine.hasSwitch('disable-accelerated-video-decode')) return;
    log(`the graphics process stopped (${details.exitCode}): video is unpacked without the graphics card from here on`);
    app.commandLine.appendSwitch('disable-accelerated-video-decode');
  });
}

module.exports = { readCards, prepareVideo };
