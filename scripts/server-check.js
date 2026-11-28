'use strict';
// Connecting the app to an RSSTube server elsewhere, in the real app, with this
// script playing the person at the server's page who lets the device in:
//   SERVER=http://127.0.0.1:8787 SERVER_USER=<name> SERVER_PASSWORD=<password> \
//     scripts/check.sh server-check.js --debug-skip-onboarding
// The server must be running and set up, with an empty library for that user. It
// gives this device a library first, connects, brings the library along, checks it
// arrived, and disconnects. Pictures go to $OUT.
const fs = require('fs');
const os = require('os');
const path = require('path');

module.exports = async ({ app, window, library }) => {
  const out = process.env.OUT || os.tmpdir();
  const server = (process.env.SERVER || 'http://127.0.0.1:8787').replace(/\/$/, '');
  const page = (code) => window.webContents.executeJavaScript(code, true);
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const key = async (...codes) => {
    for (const keyCode of codes) {
      window.webContents.sendInputEvent({ type: 'keyDown', keyCode });
      window.webContents.sendInputEvent({ type: 'keyUp', keyCode });
      await wait(260);
    }
  };
  const shot = async (name) => {
    await wait(500);
    const file = path.join(out, name + '.png');
    fs.writeFileSync(file, (await window.webContents.capturePage()).toPNG());
    console.log('  picture', file);
  };
  const until = async (label, code, seconds = 30) => {
    for (let i = 0; i < seconds * 4; i++) { const value = await page(code).catch(() => null); if (value) return value; await wait(250); }
    console.log('  TIMED OUT waiting for', label);
    return null;
  };
  const say = (label, value) => console.log(label.padEnd(34), typeof value === 'string' ? value : JSON.stringify(value));
  const choose = async (label) => { await page(`[...document.querySelectorAll('.menu-item')].find((e) => e.querySelector('.label').firstChild.textContent === ${JSON.stringify(label)}).click()`); await wait(500); };
  const menuLabels = () => page(`[...document.querySelectorAll('.menu-item .label')].map((e) => e.firstChild.textContent)`);
  const openServer = () => page(`void import('./js/server.js').then((module) => module.openServer())`);
  window.webContents.on('console-message', (event) => { if (event.level === 'error' || event.level === 3) console.log('  PAGE ERROR', event.message); });

  // The person at the server's page, as the API sees them.
  let personKey = null;
  const person = async (route, body) => {
    const response = await fetch(server + route, { method: body ? 'POST' : 'GET', body: body ? JSON.stringify(body) : undefined,
      headers: personKey ? { Authorization: 'Bearer ' + personKey } : {} });
    return response.json();
  };

  try {
    await wait(1200);
    await key('Escape');
    personKey = (await person('/api/sign-in', { name: process.env.SERVER_USER, password: process.env.SERVER_PASSWORD, device: 'server-check' })).key;
    say('signed in at the server', !!personKey);

    // A library of this device's own, to bring along.
    const created = await library.createPlaylist('From the TV', 'music');
    await library.addVideo({ videoID: 'jNQXAC9IVRw', title: 'Me at the zoo', authorName: 'jawed' }, null);
    await library.toggleItem(created.id, 'jNQXAC9IVRw');
    say('where the library is', await page(`window.host.app('serverInfo')`));

    await openServer();
    await until('the menu', `document.querySelectorAll('.menu-item').length > 0`);
    say('offers', await menuLabels());
    await choose('Connect to a Server…');
    // An address that isn't one, one nothing answers at, then the real one.
    const type = async (text) => { await page(`(() => { const input = document.querySelector('.panel input'); input.value = ${JSON.stringify(text)}; })()`); await key('Enter'); await wait(900); };
    await type('not an address at all');
    say('a wrong address', await page(`document.querySelector('.panel .error').textContent`));
    await type('127.0.0.1:9');
    say('nothing there', await until('the answer', `document.querySelector('.panel .error') && document.querySelector('.panel .error').textContent.startsWith('Nothing') && document.querySelector('.panel .error').textContent`, 15));
    await type(server.replace(/^http:\/\//, ''));
    const code = await until('the code', `document.querySelector('.panel.phone .link-code') && document.querySelector('.panel.phone .link-code').textContent`);
    say('code on screen', code ? code.replace(/[A-Z0-9]/g, '•') : null);
    say('with a picture to scan', await page(`!!document.querySelector('.panel.phone svg.code')`));
    say('focus on', await page(`document.activeElement.textContent`));
    await shot('server-01-code');

    say('the server names the device', (await person('/api/link/waiting', { code })).device === os.hostname());
    say('let in', await person('/api/link/approve', { code }));
    await until('the question', `[...document.querySelectorAll('.menu-item .label')].some((e) => e.textContent === 'Bring This Library')`);
    say('asks about the library', await page(`document.querySelector('.panel.menu h2').textContent.replace(/as .*/, 'as …')`));
    await choose('Bring This Library');
    await until('the reload', `window.host.app('serverInfo').then((info) => info.mode === 'server')`);
    await wait(1500);
    say('where the library is now', (await page(`window.host.app('serverInfo')`)).mode);
    say('playlists in the app', (await library.sidebar()).playlists.map((playlist) => `${playlist.name} (${playlist.count})`));
    const onServer = await person('/api/library/sidebar', []);
    say('playlists on the server', onServer.result.playlists.map((playlist) => `${playlist.name} (${playlist.count})`));
    const devices = (await person('/api/me')).devices.filter((device) => device.kind === 'app').length;
    say('devices linked at the server', devices);
    // Changed at the server, heard in the app.
    await person('/api/library/createPlaylist', ['Made on the phone']);
    say('the app hears of a change', await until('the new playlist', `[...document.querySelectorAll('[data-key^="playlist:"]')].some((e) => e.textContent.includes('Made on the phone'))`, 15));
    await shot('server-02-connected');

    await openServer();
    await until('the menu', `document.querySelectorAll('.menu-item').length > 0`);
    say('connected: offers', await menuLabels());
    await choose('Disconnect');
    await choose('Disconnect');
    await until('the reload', `window.host.app('serverInfo').then((info) => info.mode === 'device')`);
    await wait(1500);
    say('back on this device', (await library.sidebar()).playlists.map((playlist) => playlist.name));
    say('devices linked at the server', (await person('/api/me')).devices.filter((device) => device.kind === 'app').length);
  } catch (error) {
    console.log('CHECK FAILED', error.stack);
  }
  app.quit();
};
