'use strict';
// Walks the real app in one language and says what a translation got wrong where
// it shows: words that don't fit their button or row, and text that stayed English.
//   scripts/check.sh language-check.js --debug-language=de
// Pictures of every screen go to $OUT (default: the system's temporary folder), to be
// looked at: a line that wraps badly is seen, not measured. It needs the network: it
// follows real channels and plays a real video. STEPS picks what to walk.
const fs = require('fs');
const os = require('os');
const path = require('path');

const languages = require('../core/language');

module.exports = async ({ app, window, library }) => {
  const out = process.env.OUT || os.tmpdir();
  const steps = (process.env.STEPS || 'first,list,menus,add,phone,playlists,player,settings').split(',');
  const page = (code) => window.webContents.executeJavaScript(code, true);
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const key = async (...codes) => {
    for (const keyCode of codes) {
      window.webContents.sendInputEvent({ type: 'keyDown', keyCode });
      window.webContents.sendInputEvent({ type: 'keyUp', keyCode });
      await wait(260);
    }
  };
  const until = async (code, seconds = 40) => {
    for (let i = 0; i < seconds * 4; i++) { const value = await page(code).catch(() => null); if (value) return value; await wait(250); }
    return null;
  };
  const errors = [];
  window.webContents.on('console-message', (event) => { if (event.level === 'error' || event.level === 3) { errors.push(event.message); console.log('  PAGE ERROR', event.message); } });

  const spoken = await page('document.documentElement.lang');
  const table = languages.strings(spoken);
  // English phrases that are said differently in this language: seen on the screen, they are a miss.
  // (Not a word this language says too: "Profile" is German for profiles.)
  const said = new Set(Object.values(table));
  const english = Object.keys(table).filter((phrase) => table[phrase] !== phrase && !/\{\w+\}/.test(phrase)).map(languages.withoutContext).filter((phrase) => !said.has(phrase));
  console.log('language'.padEnd(26), spoken, `(${Object.keys(table).length} phrases)`);

  let pictures = 0;
  const found = { clipped: new Map(), english: new Map() };
  // One screen: its picture, and what on it doesn't fit or isn't translated. Titles
  // and names from YouTube are left out: they are cut short on purpose.
  const look = async (name) => {
    await wait(600);
    const file = path.join(out, `${spoken}-${String(++pictures).padStart(2, '0')}-${name}.png`);
    fs.writeFileSync(file, (await window.webContents.capturePage()).toPNG());
    const seen = await page(`(() => {
      const english = new Set(${JSON.stringify(english)});
      const result = { clipped: [], english: [] };
      const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
      while (walker.nextNode()) {
        const text = walker.currentNode.textContent.trim(), element = walker.currentNode.parentElement;
        if (!text || !element) continue;
        const box = element.getBoundingClientRect();
        if (!box.width || !box.height || getComputedStyle(element).visibility === 'hidden') continue;
        if (element.closest('.video, .starter strong, .channel-name, .queue-title, .player-title, .description, .transcript, .lyrics')) continue;
        if (english.has(text)) result.english.push(text);
        for (let holder = element; holder && holder !== document.body; holder = holder.parentElement) {
          const style = getComputedStyle(holder);
          if (style.overflowX === 'visible' && style.textOverflow !== 'ellipsis') continue;
          if (holder.scrollWidth > holder.clientWidth + 1 && style.overflowX !== 'auto' && style.overflowX !== 'scroll') result.clipped.push(text.slice(0, 70) + '   <' + (holder.className || holder.tagName) + '>');
          break;
        }
        if (box.right > window.innerWidth + 1 || box.left < -1) result.clipped.push(text.slice(0, 70) + '   <off the screen>');
      }
      return result;
    })()`);
    for (const kind of ['clipped', 'english']) for (const text of seen[kind]) if (!found[kind].has(text)) found[kind].set(text, name);
    return file;
  };
  const layers = () => page(`document.querySelectorAll('#overlays > *').length`);
  // Clicks what `find` gives, looks, and backs out of whatever it opened.
  const visit = async (name, find) => {
    const before = await layers();
    if (!(await page(`(() => { const element = ${find}; if (!element) return false; element.click(); return true; })()`))) return false;
    await wait(700);
    await look(name);
    for (let tries = 0; tries < 4 && (await layers()) > before; tries++) await key('Escape');
    return true;
  };

  try {
    await wait(1500);
    if (steps.includes('first') && await page(`!!document.querySelector('.onboarding')`)) {
      await look('welcome');
      await key('Enter');
      await look('starter-channels');
      await key('Right', 'Enter', 'Down', 'Enter');
      await look('starter-channels-picked');
      await page(`[...document.querySelectorAll('.onboarding button')].find((button) => button.classList.contains('primary')).click()`);
      await until(`document.querySelectorAll('.video.tile').length > 0`, 60);
    } else {
      await key('Escape');
      await library.subscribe('UCHnyfMqiRRG1u-2MsSQLbXA', 'Ωmega');
      await library.subscribe('@LinusTechTips');
      await library.refresh();
      await page('window.__rsstube.render()');
    }
    await until(`document.querySelectorAll('.video.tile').length > 0`, 60);

    if (steps.includes('list')) {
      await look('list');
      for (const show of ['all', 'watchLater', 'history', 'unwatched']) {
        await page(`document.querySelector('[data-key="show:${show}"]').click()`);
        await wait(900);
        await look('show-' + show);
      }
    }
    if (steps.includes('menus')) {
      const chips = await page(`document.querySelectorAll('.content-head .chip').length`);
      for (let index = 0; index < chips; index++) await visit('chip-' + index, `document.querySelectorAll('.content-head .chip')[${index}]`);
      await page(`window.__rsstube.focus(document.querySelector('.video.tile'))`);
      await key('m');
      await look('video-menu');
      await key('Escape');
      await page(`window.__rsstube.focus(document.querySelector('.group-head'))`);
      await look('group-hints');
      await visit('profiles', `document.querySelector('[data-key="profile"]')`);
    }
    if (steps.includes('add')) {
      await page('void window.__rsstube.actions.add()');
      await look('add-from-youtube');
      await key('Escape');
    }
    if (steps.includes('phone')) {
      await page('void window.__rsstube.actions.phone()');
      await look('add-from-phone');
      await key('Escape');
    }
    if (steps.includes('playlists')) {
      const videos = (await library.list({})).sections.flatMap((section) => section.videos).slice(0, 3);
      const made = await library.createPlaylist('Ωmega', 'music');
      await library.createPlaylist('Δelta', 'videos');
      for (const video of videos) await library.addItem(made.id, video.videoID);
      await page('window.__rsstube.render()');
      await wait(600);
      await page(`[...document.querySelectorAll('.side [data-key^="playlist:"]')][0].click()`);
      await wait(900);
      await look('playlist');
      const chips = await page(`document.querySelectorAll('.content-head .chip').length`);
      for (let index = 0; index < chips; index++) await visit('playlist-chip-' + index, `document.querySelectorAll('.content-head .chip')[${index}]`);
      await page(`window.__rsstube.focus(document.querySelector('.video'))`);
      await key('m');
      await look('playlist-video-menu');
      await key('Escape');
      if (await page(`(() => { const all = document.querySelector('[data-key="playlists:all"]'); if (all) all.click(); return !!all; })()`)) {
        await wait(900);
        await look('all-playlists');
        await key('Escape');
      }
      await page(`document.querySelector('[data-key="show:all"]').click()`);
      await wait(900);
    }
    if (steps.includes('player')) {
      const video = (await library.list({})).sections.flatMap((section) => section.videos)[0];
      await page(`void window.__rsstube.actions.play(${JSON.stringify(video.videoID)})`);
      await until(`!!document.querySelector('.player-buttons [data-f]')`, 30);
      await wait(5000);
      await key('Down');
      await look('player');
      for (const control of ['quality', 'sleep', 'details', 'playlist', 'chapters']) {
        await key('Down');
        await visit('player-' + control, `document.querySelector('.player-buttons [data-id="${control}"]')`);
      }
      await page('window.__rsstube.player.close()');
      // The player's own web view goes away: a picture taken at once comes out blank.
      await wait(2500);
    }
    if (steps.includes('settings')) {
      await page('void window.__rsstube.actions.settings()');
      await wait(800);
      await look('settings');
      // Every page of Settings, two levels down. A row with a chevron opens something;
      // whatever it opens (a page, a menu, a question) is looked at and left again.
      const rows = (depth) => page(`[...document.querySelectorAll('#overlays > .page:last-of-type .row:not(.static)')].filter((row) => row.querySelector('.icon:last-child') || row.querySelector('.value:not(.on)')).map((row) => row.dataset.id)`);
      for (const first of await rows()) {
        if (first === 'quit') continue;
        const before = await layers();
        await page(`document.querySelector('#overlays > .page:last-of-type .row[data-id=${JSON.stringify(first)}]').click()`);
        await wait(800);
        await look('settings-' + first.replace(/[^\p{L}\p{N}]+/gu, '-').slice(0, 24));
        if (await page(`document.querySelectorAll('#overlays > .page').length`) > 1 && (await layers()) === before + 1) {
          for (const second of await rows()) {
            const inner = await layers();
            await page(`document.querySelector('#overlays > .page:last-of-type .row[data-id=${JSON.stringify(second)}]').click()`);
            await wait(700);
            if ((await layers()) > inner) {
              await look('settings-' + first.replace(/[^\p{L}\p{N}]+/gu, '-').slice(0, 16) + '-' + second.replace(/[^\p{L}\p{N}]+/gu, '-').slice(0, 20));
              for (let tries = 0; tries < 4 && (await layers()) > inner; tries++) await key('Escape');
            }
          }
        }
        for (let tries = 0; tries < 4 && (await layers()) > before; tries++) await key('Escape');
      }
      await key('Escape');
    }
  } catch (error) {
    console.log('CHECK FAILED', error);
  }
  console.log('pictures'.padEnd(26), pictures, 'in', out);
  for (const [kind, label] of [['clipped', 'does not fit'], ['english', 'still English']]) {
    console.log(label.padEnd(26), found[kind].size);
    for (const [text, where] of found[kind]) console.log('   ', text, '  @', where);
  }
  console.log('page errors'.padEnd(26), errors.length);
  app.quit();
};
