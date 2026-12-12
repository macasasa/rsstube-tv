'use strict';
// Plays real videos from a playlist and says what the lyrics panel showed for each:
//   scripts/check.sh lyrics-check.js --debug-skip-onboarding
// Real network: YouTube and, with LOOKUP=on, lrclib.net.
//   VIDEOS=id,id     the videos (their titles and uploaders come from YouTube's oEmbed)
//   KIND=music|videos   the playlist's kind (music)
//   LOOKUP=on|off|ask   Lyrics from LRCLIB: on, off, or not asked yet, where the panel's
//                       offer is answered with the arrow keys (on)
//   PLACE=picture|side  where the lyrics show (picture: over the video, as in karaoke)
//   OUT=<folder>     pictures of the window
const path = require('path');
const os = require('os');
const fs = require('fs');

module.exports = async ({ app, window, library, lyrics }) => {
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
  const shot = async (name) => fs.writeFileSync(path.join(out, name + '.png'), (await window.webContents.capturePage()).toPNG());
  const focused = () => page(`(() => { const e = document.activeElement; return e ? (e.dataset.key || e.dataset.id || e.className) + ': ' + e.textContent.slice(0, 24) : null; })()`);
  // The line the panel marks, the first words of it only, and where it starts.
  const place = process.env.PLACE || 'picture';
  const current = () => page(`(() => { const s = window.__rsstube.player.snapshot(); const e = document.querySelector('.details .line.current');
    if (s.onPicture) return { time: Math.round(s.time * 10) / 10, index: s.sung && s.sung.mode === 'current' ? s.sung.index : null, words: s.sung ? s.sung.words : null };
    return { time: Math.round(s.time * 10) / 10, index: e ? Number(e.dataset.index) : null, words: e ? e.textContent.split(' ').slice(0, 3).join(' ') : null }; })()`);
  // Over the picture: for a few seconds, every change of line, how long after (or
  // before, negative) the line's start by the player's own clock.
  const timing = (seconds) => page(`new Promise((done) => { const changes = []; let last = null; const until = performance.now() + ${seconds} * 1000;
    const look = () => { const s = window.__rsstube.player.snapshot(); const sung = s && s.sung;
      if (sung && sung.mode === 'current' && sung.index !== last) { if (last !== null) changes.push(Math.round((s.now - sung.start) * 1000)); last = sung.index; }
      if (performance.now() < until) requestAnimationFrame(look); else done(changes); };
    look(); })`);
  window.webContents.on('console-message', (event) => { if (event.level === 'error' || event.level === 3) console.log('  PAGE ERROR', event.message); });

  try {
    const ids = (process.env.VIDEOS || 'dQw4w9WgXcQ').split(',');
    const kind = process.env.KIND || 'music';
    const lookup = process.env.LOOKUP || 'on';
    const created = await library.createPlaylist('Check', kind);
    for (const id of ids) {
      // A few hundred bytes about the video: its real title and uploader, for the song search.
      const basic = await fetch('https://www.youtube.com/oembed?format=json&url=' + encodeURIComponent('https://www.youtube.com/watch?v=' + id))
        .then((response) => (response.ok ? response.json() : null)).then((json) => json && { title: json.title, authorName: json.author_name }).catch(() => null);
      await library.addVideo({ videoID: id, title: basic ? basic.title : 'Video ' + id, authorName: basic ? basic.authorName : 'Someone' }, null);
      await library.toggleItem(created.id, id);
    }
    await library.setFilter({ playlistID: created.id });
    await library.setSettings('default', { details: 'transcript', lyricsLookup: lookup === 'ask' ? null : lookup === 'on', lyricsPlacement: place });
    say('playlist', { kind, lookup, place });
    await wait(1500);
    await page(`void window.__rsstube.actions.play(${JSON.stringify(ids[0])}, { playlistID: ${JSON.stringify(created.id)} })`);

    for (let index = 0; index < ids.length; index++) {
      console.log('--- ' + ids[index]);
      let snap = await until('playing', (s) => s.index === index && s.ready && s.time > 2 && !s.paused, 60);
      if (!snap) continue;
      say('title', ((await library.videoDTO(ids[index])) || {}).title);
      if (lookup === 'ask' && index === 0) {
        say('offer shown', await page(`!!document.querySelector('.details .offer, .karaoke .offer')`));
        await shot('lyrics-offer');
        // With the arrow keys only: from the controls into the panel, to Turn On.
        const path_ = [];
        for (let step = 0; step < 14 && !(await page(`!!document.activeElement && document.activeElement.dataset.key === 'lyrics-on'`)); step++) {
          await key(step === 0 ? 'Up' : step % 2 ? 'Right' : 'Up');
          path_.push(await focused());
        }
        say('reached by arrows', path_);
        await key('Enter');
        say('offer gone', !(await page(`!!document.querySelector('.details .offer, .karaoke .offer')`)));
        say('setting now', (await library.state()).profile.settings.lyricsLookup);
      }
      // Settled: no longer loading, and the captions were looked at for fitting.
      snap = await until('panel', (s) => s.transcript !== null && s.transcript !== 'loading' && (!s.lyrics || s.lyrics.state !== 'found' || s.source !== null), 40);
      await wait(6000);
      snap = await snapshot();
      say('panel', { lines: snap.transcript, source: snap.source, lyrics: snap.lyrics, duration: Math.round(snap.duration) });
      // Instrumental breaks: rows of their own, three dots that fill until the next line.
      say('breaks, start to end (s)', snap.breaks.slice(0, 6));
      if (snap.breaks.length) {
        const pause = snap.breaks.find(([start, end]) => end - start >= 6) || snap.breaks[0];
        const dots = () => page(`[...document.querySelectorAll('.details .line.break.current .dots i, .karaoke .sung.current .dots i')].map((dot) => Math.round(parseFloat(dot.style.getPropertyValue('--fill'))))`);
        await page(`void window.__rsstube.player.debugActions.seek(${pause[0] + (pause[1] - pause[0]) * 0.2})`);
        await wait(2500);
        const early = await dots();
        await page(`void window.__rsstube.player.debugActions.seek(${pause[0] + (pause[1] - pause[0]) * 0.7})`);
        await wait(2500);
        say('dots fill through a break, %', { early, later: await dots(), from: pause[0], to: pause[1] });
        await shot(`lyrics-break-${place}`);
      }
      say('kept timing', ((lyrics.entry(ids[index]) || {}).timing) || null);
      say('panel text has "null"', await page(`[...document.querySelector('.details').childNodes].some((n) => n.nodeType === 3)`));
      say('header', await page(`[...document.querySelectorAll('.details h2, .details > p, .karaoke-note')].map((e) => e.textContent).join(' | ')`));
      say('on the picture', { onPicture: snap.onPicture, captionsHidden: snap.captionsHidden, sidePanel: await page(`document.querySelector('.player').classList.contains('with-panel')`),
        captionsButton: await page(`!!document.querySelector('.player [data-id="captions"]')`) });
      if (snap.source) {
        // Does the marked line follow playback? Jump to the middle and look twice.
        await page(`void window.__rsstube.player.debugActions.seek(${Math.floor((snap.duration || 120) * 0.4)})`);
        await wait(5000);
        const first = await current();
        await wait(9000);
        const second = await current();
        say('current line', first);
        say('9 s later', second);
        say('follows playback', first.index !== null && second.index !== null && second.index > first.index);
        if (snap.onPicture) {
          const changes = await timing(15);
          say('line changes (ms after start)', changes);
          await shot(`lyrics-karaoke-${index}`);
          // With the controls up the lines rise above them.
          await key('Up');
          await wait(700);
          await shot(`lyrics-karaoke-controls-${index}`);
        }
        if (index === 0) {
          // The Lyrics menu, by keys only: from Play along the controls to Lyrics, then OK.
          await page(`document.querySelector('.player .play-button').focus()`);
          for (let step = 0; step < 14 && !(await page(`document.activeElement && document.activeElement.dataset.id === 'details'`)); step++) await key('Right');
          say('reached by arrows', await focused());
          await key('Return');
          await wait(500);
          say('Lyrics menu', await page(`[...document.querySelectorAll('.menu-items > *')].map((e) => (e.classList.contains('menu-heading') ? '# ' : '') + e.textContent.trim().slice(0, 40))`));
          await shot('lyrics-menu');
          await key('Escape');
          await wait(400);
        }
      }
      await shot(`lyrics-${kind}-${lookup}-${index}`);
      if (index + 1 < ids.length) await page(`void window.__rsstube.player.debugActions.next(true)`);
    }
  } catch (error) {
    console.log('CHECK FAILED', error);
  }
  app.quit();
};
