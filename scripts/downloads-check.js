'use strict';
// Download to Server in the real app, this script playing the worker, so nothing is
// asked of YouTube: a playlist is downloaded and kept up from its menu, Activity
// follows along, one video fails and is tried again, one is removed, the queue is paused,
// and a longer playlist is one line that opens to its videos.
//   SERVER=http://127.0.0.1:8787 SERVER_USER=<admin's name> SERVER_PASSWORD=<password> \
//     FILM=<an mp4, H.264 and AAC> scripts/check.sh downloads-check.js --debug-skip-onboarding
// The server runs with --media, is set up, that user's library is empty and no worker
// is let in. Pictures go to $OUT.
const fs = require('fs');
const os = require('os');
const path = require('path');

const VIDEOS = [['jNQXAC9IVRw', 'Me at the zoo'], ['aqz-KE-bpKQ', 'Big Buck Bunny'], ['dQw4w9WgXcQ', 'A third one']];

module.exports = async ({ app, window, library }) => {
  const { SERVER, SERVER_USER, SERVER_PASSWORD, FILM } = process.env;
  const out = process.env.OUT || os.tmpdir();
  const page = (code) => window.webContents.executeJavaScript(code, true);
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const say = (label, value) => console.log(label.padEnd(34), typeof value === 'string' ? value : JSON.stringify(value));
  const shot = async (name) => { await wait(400); fs.writeFileSync(path.join(out, name + '.png'), (await window.webContents.capturePage()).toPNG()); };
  const key = async (...codes) => { for (const keyCode of codes) { window.webContents.sendInputEvent({ type: 'keyDown', keyCode }); window.webContents.sendInputEvent({ type: 'keyUp', keyCode }); await wait(260); } };
  const until = async (label, test, seconds = 40) => { for (let i = 0; i < seconds * 4; i++) { const value = await test().catch(() => null); if (value) return value; await wait(250); } say('TIMED OUT: ' + label, ''); return null; };
  const items = () => page(`[...document.querySelectorAll('.menu-item .label')].map((e) => e.firstChild.textContent)`);
  const choose = async (label) => { await page(`[...document.querySelectorAll('.menu-item')].find((e) => e.querySelector('.label').firstChild.textContent === ${JSON.stringify(label)}).click()`); await wait(700); };
  const press = async (selector) => { await page(`window.__rsstube.focus(document.querySelector(${JSON.stringify(selector)}))`); await key('Enter'); await wait(700); };
  const rows = () => page(`[...document.querySelectorAll('.page .row')].map((e) => [e.querySelector('.label').firstChild.textContent, e.querySelector('small') ? e.querySelector('small').textContent : '', e.querySelector('.value') ? e.querySelector('.value').textContent : ''].filter(Boolean).join(' | '))`);
  const subtitle = () => page(`(document.querySelector('.content header p, .content .content-head p') || {}).textContent`);
  window.webContents.on('console-message', (event) => { if (event.level === 'error' || event.level === 3) console.log('  PAGE ERROR', event.message); });

  const ask = async (who, method, route, body, raw) => (await fetch(SERVER + route, { method, body: raw || (body ? JSON.stringify(body) : undefined), headers: who ? { Authorization: 'Bearer ' + who } : {} })).json();

  try {
    await wait(1200);
    await page(`window.host.app('serverSignIn', ${JSON.stringify(SERVER)}, ${JSON.stringify(SERVER_USER)}, ${JSON.stringify(SERVER_PASSWORD)})`);
    await page(`void window.host.app('serverFinish', false)`);
    await wait(2500);
    const list = await library.createPlaylist('Holiday', 'videos');
    for (const [videoID, title] of VIDEOS) { await library.addVideo({ videoID, title, authorName: 'Someone' }, null); if (videoID !== VIDEOS[2][0]) await library.addItem(list.id, videoID); }
    await library.setFilter({ playlistID: list.id });
    await wait(1200);
    const openMenu = async () => { await page(`[...document.querySelectorAll('.tools .chip')].find((e) => e.textContent === 'More').click()`); await wait(700); };
    await openMenu();
    say('before downloads are on', { offered: (await items()).filter((label) => /Download/.test(label)), side: await page(`!!document.querySelector('[data-key="activity"]')`) });
    await key('Escape');

    // An admin turns downloads on and lets the worker in, on the server's page.
    const admin = (await ask(null, 'POST', '/api/sign-in', { name: SERVER_USER, password: SERVER_PASSWORD, device: 'check' })).key;
    await ask(admin, 'POST', '/api/admin/downloads/settings', { on: true, limitGB: 5, freeGB: 0 });
    const link = await ask(null, 'POST', '/api/link/start', { device: 'Downloader', kind: 'worker' });
    await ask(admin, 'POST', '/api/admin/downloads/approve', { code: link.code });
    const worker = (await ask(null, 'POST', '/api/link/collect', { secret: link.secret })).key;
    const claim = async () => until('a job', async () => (await ask(worker, 'POST', '/api/work/claim', { tool: 'a script' })).job, 120);
    const work = (job, what, body) => ask(worker, 'POST', `/api/work/${job.id}/${what}`, body || {});
    const deliver = async (job) => { await ask(worker, 'PUT', `/api/work/${job.id}/video`, null, fs.readFileSync(FILM)); await work(job, 'done'); };

    await wait(1500);
    await openMenu();
    say('the playlist\'s menu', await items());
    await shot('d1-menu');
    await choose('Keep Downloaded');
    await wait(800);
    say('under its name', await subtitle());
    const first = await claim();
    await work(first, 'progress', { done: 40, total: 100 });
    // By the controller's way: the side menu's line, then OK.
    await press('[data-key="activity"]');
    say('Activity', await rows());
    await shot('d2-downloading');
    await work(first, 'progress', { done: 80, total: 100 });
    await wait(3600);
    say('a moment later', await rows());
    await deliver(first);
    const second = await claim();
    await work(second, 'failed', { reason: 'gone' });
    await wait(3600);
    say('one there, one failed', await rows());
    await shot('d3-done');
    await key('Down');
    say('focus', await page(`document.activeElement.querySelector('.label').firstChild.textContent`));
    await page(`document.querySelector('.page [data-id="${second.videoID}"]').click()`);
    await wait(700);
    say('its menu', await items());
    await choose('Try Again');
    say('again', await rows());
    await deliver(await claim());
    await key('Escape');
    await library.addItem(list.id, VIDEOS[2][0]);
    const third = await claim();
    say('added later, asked for by itself', third.videoID === VIDEOS[2][0]);
    await work(third, 'failed', { reason: 'busy' });
    await wait(1200);
    say('the list', await subtitle());
    await shot('d4-list');
    await press('[data-key="activity"]');
    say('YouTube turned it away', await page(`[...document.querySelectorAll('.page .row-note')].map((e) => e.textContent)`));
    await page(`document.querySelector('.page [data-id="${first.videoID}"]').click()`);
    await wait(700);
    await choose('Remove from Server');
    await choose('Remove');
    await wait(800);
    say('one removed', await rows());
    await key('Escape');
    // A longer playlist: one line, its own page, and all of it taken off again.
    const songs = await library.createPlaylist('Songs', 'music');
    for (let i = 1; i <= 8; i++) { const videoID = 'song' + String(i).padStart(7, '0'); await library.addVideo({ videoID, title: 'Song ' + i, authorName: 'A band' }, null); await library.addItem(songs.id, videoID); }
    await library.downloadPlaylist(songs.id);
    await wait(1200);
    say('the menu\'s line', await page(`document.querySelector('[data-key="activity"]').innerText.replace(/\\s+/g, ' ')`));
    await press('[data-key="activity"]');
    say('a line per playlist', await rows());
    await shot('d5-groups');
    await page(`document.querySelector('.page [data-id="stop"]').click()`);
    await wait(900);
    say('paused', [await page(`[...document.querySelectorAll('.page .row-note')].map((e) => e.textContent)`), (await rows())[0]]);
    await page(`document.querySelector('.page [data-id="stop"]').click()`);
    await wait(900);
    await page(`document.querySelector('.page [data-id="waiting:${songs.id}"]').click()`);
    await wait(900);
    say('inside it', [await page(`document.querySelector('.page:last-of-type h1').textContent`), (await rows()).length]);
    await shot('d6-inside');
    await page(`document.querySelector('.page:last-of-type [data-id="remove-all"]').click()`);
    await wait(600);
    await choose('Remove');
    await wait(1500);
    say('back on Activity without it', [await page(`document.querySelectorAll('.page').length`), await rows()]);
    await key('Escape');
    // A kid profile is offered none of it.
    const kid = await library.createProfile('Kid', true);
    await library.switchProfile(kid.id);
    await wait(1500);
    say('in a kid profile', await page(`!!document.querySelector('[data-key="activity"]')`));
  } catch (error) {
    console.log('CHECK FAILED', error);
  }
  app.quit();
};
