'use strict';
// Playing a video a home server holds, in the real app: it connects to the server,
// puts a film in the server's import folder, plays it from there, jumps, shows its
// captions, closes and resumes, and takes the file away in the middle, after which
// the video has to carry on from YouTube:
//   SERVER=http://127.0.0.1:8787 SERVER_USER=<name> SERVER_PASSWORD=<password> \
//     MEDIA=<the server's --media folder> FILM=<an mp4, H.264 and AAC, two minutes or more> \
//     scripts/check.sh held-check.js --debug-skip-onboarding
// The server must be set up and that user's library empty. OFFLINE=1 stops before the
// file is taken away: for a run without the internet. Pictures go to $OUT.
const fs = require('fs');
const os = require('os');
const path = require('path');

const ID = 'aqz-KE-bpKQ';

module.exports = async ({ app, window, library }) => {
  const { SERVER, SERVER_USER, SERVER_PASSWORD, MEDIA, FILM, OFFLINE } = process.env;
  const out = process.env.OUT || os.tmpdir();
  const page = (code) => window.webContents.executeJavaScript(code, true);
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const say = (label, value) => console.log(label.padEnd(34), typeof value === 'string' ? value : JSON.stringify(value));
  const shot = async (name) => fs.writeFileSync(path.join(out, name + '.png'), (await window.webContents.capturePage()).toPNG());
  const snapshot = () => page('window.__rsstube.player.snapshot()');
  const brief = (snap) => snap && { from: snap.from, time: Math.round(snap.time), duration: Math.round(snap.duration), paused: snap.paused, captions: snap.captions, quality: snap.quality, transcript: snap.transcript, failed: snap.failed };
  const until = async (label, test, seconds = 30) => {
    for (let i = 0; i < seconds * 4; i++) { const value = await test().catch(() => null); if (value) return value; await wait(250); }
    say('TIMED OUT: ' + label, brief(await snapshot()));
    return null;
  };
  const playing = (from, after) => async () => { const snap = await snapshot(); return snap && snap.ready && !snap.paused && snap.from === from && snap.time > after ? snap : null; };
  window.webContents.on('console-message', (event) => { if (event.level === 'error' || event.level === 3) console.log('  PAGE ERROR', event.message); });

  try {
    await wait(1200);
    const signedIn = await page(`window.host.app('serverSignIn', ${JSON.stringify(SERVER)}, ${JSON.stringify(SERVER_USER)}, ${JSON.stringify(SERVER_PASSWORD)})`);
    say('connected', !!signedIn.connected);
    await page(`void window.host.app('serverFinish', false)`);
    await wait(2500);

    const list = await library.createPlaylist('Held', 'videos');
    await library.addVideo({ videoID: ID, title: 'Big Buck Bunny', authorName: 'Blender' }, '0:00 Start\n0:40 Middle\n1:20 Later');
    await library.toggleItem(list.id, ID);
    await library.setSettings('default', { captionsOn: true, details: 'transcript' });
    await library.setFilter({ playlistID: list.id });
    fs.copyFileSync(FILM, path.join(MEDIA, 'import', `film [${ID}].mp4`));
    fs.writeFileSync(path.join(MEDIA, 'import', `film [${ID}].en.json3`), JSON.stringify({ events: Array.from({ length: 100 }, (_, n) => ({ tStartMs: n * 3000, dDurationMs: 3000, segs: [{ utf8: `Line ${n}` }] })) }));
    say('held', !!(await until('held', async () => (await library.heldVideos()).length, 60)));
    await wait(1500);
    say('badge and picture', await page(`({ badge: !!document.querySelector('.video .held'), picture: (document.querySelector('.video img') || {}).src })`));
    await shot('h1-list');

    const play = () => page(`void window.__rsstube.actions.play(${JSON.stringify(ID)}, { playlistID: ${JSON.stringify(list.id)} })`);
    await play();
    say('plays', brief(await until('playing', playing('server', 2))));
    const before = (await snapshot()).time;
    await page(`void window.__rsstube.player.debugActions.seek(70)`);
    say('after a jump to 1:10', brief(await until('jumped', playing('server', 71))));
    await wait(1200);
    say('caption on the picture', await page(`(document.querySelector('.film-captions p') || {}).textContent || null`));
    say('chapter', (await snapshot()).chapter);
    await shot('h2-playing');
    await page(`window.__rsstube.player.debugCommand('pause')`);
    await wait(800);
    say('paused', (await snapshot()).paused);
    await page(`window.__rsstube.player.close()`);
    say('place kept', Math.round((await library.videoDTO(ID)).position));
    await play();
    say('resumes', brief(await until('resumed', playing('server', 60))));
    if (!OFFLINE) {
      const tree = path.join(MEDIA, 'library');
      const film = fs.readdirSync(tree, { recursive: true }).find((name) => name.endsWith('.mp4'));
      await page(`void window.__rsstube.player.debugActions.seek(100)`);
      await wait(1000);
      fs.rmSync(path.join(tree, film));
      const at = (await snapshot()).time;
      // The film is played on from a part that isn't there any more.
      const gone = Date.now();
      await page(`void window.__rsstube.player.debugActions.seek(20)`);
      const moved = await until('YouTube', playing('youtube', 19), 60);
      say('the file was taken away', { at: Math.round(at), then: brief(moved), seconds: Math.round((Date.now() - gone) / 1000) });
      await shot('h3-youtube');
    }
    say('moved by itself before the jump', Math.round(before));
  } catch (error) {
    console.log('CHECK FAILED', error);
  }
  app.quit();
};
