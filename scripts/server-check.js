'use strict';
// Connecting the app to an RSSTube server elsewhere, in the real app: signing in
// with a name and password, then again by a code, with this script playing the
// person at the server's page who lets the device in:
//   SERVER=http://127.0.0.1:8787 SERVER_USER=<name> SERVER_PASSWORD=<password> \
//     scripts/check.sh server-check.js --debug-skip-onboarding
// The server must be running and set up, with an empty library for that user. It
// gives this device a library first, connects, brings the library along, checks it
// arrived, disconnects, and connects once more by a code. Pictures go to $OUT.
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

    const devicesThere = async (kind) => (await person('/api/me')).devices.filter((device) => device.kind === kind && device.name === os.hostname()).length;
    const field = (index) => `document.querySelectorAll('.panel.prompt input')[${index}]`;
    const fill = (index, text) => page(`(() => { const input = ${field(index)}; input.focus(); input.value = ${JSON.stringify(text)}; })()`);
    const error = () => page(`document.querySelector('.panel .error').textContent`);
    const errorStarting = (start, seconds = 15) => until('the answer', `document.querySelector('.panel .error') && document.querySelector('.panel .error').textContent.startsWith(${JSON.stringify(start)}) && document.querySelector('.panel .error').textContent`, seconds);
    const toTheForm = async () => {
      await openServer();
      await until('the menu', `document.querySelectorAll('.menu-item').length > 0`);
      say('offers', await menuLabels());
      await choose('RSSTube Server');
      await until('the form', `document.querySelectorAll('.panel.prompt input').length === 3`);
    };

    // ---- With a name and password, as on the iPhone
    await toTheForm();
    say('fields', await page(`[...document.querySelectorAll('.panel.prompt input')].map((input) => input.type + ':' + input.placeholder)`));
    say('focus starts on', await page(`document.activeElement.placeholder`));
    await key('Enter');
    say('nothing typed', await error());
    // An address that isn't one, one nothing answers at, then the real one.
    await fill(0, 'not an address at all'); await fill(1, process.env.SERVER_USER); await fill(2, 'x');
    await key('Enter');
    say('a wrong address', await errorStarting('That doesn'));
    await fill(0, '127.0.0.1:9'); await fill(2, 'x');
    await key('Enter');
    say('nothing there', await errorStarting('Nothing'));
    await fill(0, server.replace(/^http:\/\//, '')); await fill(2, 'not the password');
    await key('Enter');
    say('a wrong password', await errorStarting('Wrong'));
    say('the password is cleared', await page(`${field(2)}.value === '' && document.activeElement === ${field(2)}`));
    await shot('server-01-sign-in');
    // By direction alone: down from the password to the buttons, along them, and back up.
    await key('Down');
    const first = await page(`document.activeElement.textContent`);
    await key('Right');
    const second = await page(`document.activeElement.textContent`);
    await key('Right');
    say('buttons by direction', [first, second, await page(`document.activeElement.textContent`)]);
    await key('Up');
    say('and back up to', await page(`document.activeElement.placeholder`));
    await fill(2, process.env.SERVER_PASSWORD);
    await key('Enter');
    await until('the question', `[...document.querySelectorAll('.menu-item .label')].some((e) => e.textContent === 'Bring This Library')`);
    say('asks about the library', await page(`document.querySelector('.panel.menu h2').textContent.replace(/as .*/, 'as …')`));
    await choose('Bring This Library');
    await until('the reload', `window.host.app('serverInfo').then((info) => info.mode === 'server')`);
    await wait(1500);
    say('where the library is now', (await page(`window.host.app('serverInfo')`)).mode);
    say('playlists in the app', (await library.sidebar()).playlists.map((playlist) => `${playlist.name} (${playlist.count})`));
    const onServer = await person('/api/library/sidebar', []);
    say('playlists on the server', onServer.result.playlists.map((playlist) => `${playlist.name} (${playlist.count})`));
    say('this device at the server', await devicesThere('browser'));
    // Changed at the server, heard in the app.
    await person('/api/library/createPlaylist', ['Made on the phone']);
    say('the app hears of a change', await until('the new playlist in the side menu', `[...document.querySelectorAll('[data-key^="playlist:"]')].some((item) => item.textContent.includes('Made on the phone'))`, 15));
    await shot('server-02-connected');

    const disconnect = async () => {
      await openServer();
      await until('the menu', `document.querySelectorAll('.menu-item').length > 0`);
      await choose('This Device');
      await choose('Disconnect');
      await until('the reload', `window.host.app('serverInfo').then((info) => info.mode === 'device')`);
      await wait(1500);
    };
    await disconnect();
    say('back on this device', (await library.sidebar()).playlists.map((playlist) => playlist.name));
    say('this device at the server', await devicesThere('browser'));

    // ---- By a code instead. The form remembers the server and the name.
    await toTheForm();
    say('remembers', await page(`[${field(0)}.value, ${field(1)}.value === ${JSON.stringify(process.env.SERVER_USER)}, ${field(2)}.value]`));
    say('focus starts on', await page(`document.activeElement.placeholder`));
    await page(`[...document.querySelectorAll('.panel.prompt button')].find((e) => e.textContent === 'Use a Code Instead').click()`);
    const code = await until('the code', `document.querySelector('.panel.phone .link-code') && document.querySelector('.panel.phone .link-code').textContent`);
    say('code on screen', code ? code.replace(/[A-Z0-9]/g, '•') : null);
    say('with a picture to scan', await page(`!!document.querySelector('.panel.phone svg.code')`));
    say('focus on', await page(`document.activeElement.textContent`));
    await shot('server-03-code');
    say('the server names the device', (await person('/api/link/waiting', { code })).device === os.hostname());
    say('let in', await person('/api/link/approve', { code }));
    await until('the question', `[...document.querySelectorAll('.menu-item .label')].some((e) => e.textContent === 'Bring This Library')`);
    await choose('Start with the Server\'s');
    await until('the reload', `window.host.app('serverInfo').then((info) => info.mode === 'server')`);
    await wait(1500);
    say('linked at the server', await devicesThere('app'));
    await disconnect();
    say('gone from the server', await devicesThere('app'));
  } catch (error) {
    console.log('CHECK FAILED', error.stack);
  }
  app.quit();
};
