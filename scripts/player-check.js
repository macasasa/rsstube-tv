'use strict';
// Plays real videos and says what the player did:
//   npx electron . --in-memory --windowed --debug-player --debug-skip-onboarding --debug-run=scripts/player-check.js
// VIDEOS=id,id picks the videos (a playlist of them, so Next is checked too).
const path = require('path');
const os = require('os');
const fs = require('fs');

module.exports = async ({ app, window, library }) => {
  const out = process.env.OUT || os.tmpdir();
  const page = (code) => window.webContents.executeJavaScript(code, true);
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const snapshot = () => page(`window.__rsstube.player.snapshot()`);
  const say = (label, value) => console.log(label.padEnd(30), typeof value === 'string' ? value : JSON.stringify(value));
  const key = async (keyCode) => { window.webContents.sendInputEvent({ type: 'keyDown', keyCode }); window.webContents.sendInputEvent({ type: 'keyUp', keyCode }); await wait(300); };
  const until = async (label, test, seconds = 40) => {
    for (let i = 0; i < seconds * 2; i++) { const snap = await snapshot(); if (snap && test(snap)) return snap; await wait(500); }
    say('TIMED OUT: ' + label, await snapshot());
    return null;
  };
  const shot = async (name) => { const file = path.join(out, name + '.png'); fs.writeFileSync(file, (await window.webContents.capturePage()).toPNG()); };
  window.webContents.on('console-message', (event) => { if (event.level === 'error' || event.level === 3) console.log('  PAGE ERROR', event.message); });

  try {
    const ids = (process.env.VIDEOS || 'aqz-KE-bpKQ,jNQXAC9IVRw').split(',');
    // `library` is the server's calls by name, each a promise.
    const created = await library.createPlaylist('Check', 'videos');
    for (const id of ids) {
      await library.addVideo({ videoID: id, title: 'Video ' + id, authorName: 'Someone' }, null);
      await library.toggleItem(created.id, id);
    }
    await library.setFilter({ playlistID: created.id });
    if (process.env.PANEL) await library.setSettings('default', { details: process.env.PANEL });
    await wait(1500);
    await page(`void window.__rsstube.actions.play(${JSON.stringify(ids[0])}, { playlistID: ${JSON.stringify(created.id)} })`);
    let snap = await until('ready', (s) => s.ready, 40);
    say('ready', !!snap);
    snap = await until('playing', (s) => s.time > 3 && !s.paused, 30);
    say('playing', snap);
    if (process.env.PANEL) { await wait(6000); say('panel', await snapshot()); say('panel text', await page(`[...document.querySelectorAll('.details .line, .details p')].slice(0, 4).map((e) => e.textContent.slice(0, 50))`)); say('current line', await page(`(document.querySelector('.line.current') || {}).textContent || null`)); }
    await shot('p1-playing');
    if (snap) {
      say('qualities', await page(`window.__rsstube.player.debugCommand('qualities')`));
      say('caption tracks', (await page(`window.__rsstube.player.debugCommand('captionTracks')`) || []).length);
      const before = snap.time;
      await key('l'); await key('l'); await key('l');
      await wait(2500);
      snap = await snapshot();
      say('3 quick skips moved', Math.round(snap.time - before));
      await key('k');
      await wait(1500);
      say('paused by Play/Pause', (await snapshot()).paused);
      await shot('p2-paused');
      await key('k');
      await page(`window.__rsstube.player.debugActions.seek(${Math.max(20, Math.floor((snap.duration || 100) - 8))})`);
      const moved = await until('next video', (s) => s.index === 1 && s.ready && s.time > 1, 60);
      say('moved on at the end', moved && { index: moved.index, videoID: moved.videoID, time: Math.round(moved.time) });
      const first = await library.videoDTO(ids[0]);
      say('first video now', { isWatched: first.isWatched, position: first.position, duration: first.duration });
      await page(`void window.__rsstube.player.debugActions.seek(30)`);
      await wait(2500);
      await key('Escape'); await key('Escape');
      await wait(800);
      say('closed', (await snapshot()) === null);
      const second = await library.videoDTO(ids[1]);
      say('second video saved', second && { position: second.position, played: !!second.lastPlayedAt });
    }
  } catch (error) {
    console.log('CHECK FAILED', error);
  }
  app.quit();
};
