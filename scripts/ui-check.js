'use strict';
// Drives the real app with real key presses and says what happened, for checking a
// change without hands:
//   npx electron . --in-memory --windowed --debug-run=scripts/ui-check.js
// Pictures go to $OUT (default: the system's temporary folder). It needs the network:
// it follows real channels and plays a real video.
const path = require('path');
const os = require('os');

module.exports = async ({ app, window, library }) => {
  const out = process.env.OUT || os.tmpdir();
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
    require('fs').writeFileSync(file, (await window.webContents.capturePage()).toPNG());
    console.log('  picture', file);
  };
  const focused = () => page(`(() => { const e = document.activeElement; return e ? (e.dataset.key || e.dataset.id || e.dataset.value || e.textContent.trim().slice(0, 40)) : null; })()`);
  const until = async (label, code, seconds = 40) => {
    for (let i = 0; i < seconds * 4; i++) { const value = await page(code).catch(() => null); if (value) return value; await wait(250); }
    console.log('  TIMED OUT waiting for', label);
    return null;
  };
  const say = (label, value) => console.log(label.padEnd(30), typeof value === 'string' ? value : JSON.stringify(value));
  const steps = (process.env.STEPS || 'onboarding,list,groups,menu,add,kid,settings').split(',');
  const errors = [];
  window.webContents.on('console-message', (event) => { if (event.level === 'error' || event.level === 3) { errors.push(event.message); console.log('  PAGE ERROR', event.message); } });

  try {
    await wait(1200);
    if (steps.includes('onboarding')) {
      say('first screen', await page(`document.querySelector('.onboarding h1') ? 'onboarding' : 'list'`));
      await shot('01-onboarding');
      await key('Enter', 'Right', 'Enter', 'Down', 'Enter');
      say('picked', await page(`document.querySelectorAll('.starter.picked').length`));
      await key('Down', 'Down', 'Down', 'Left');
      say('focus on', await focused());
      await key('Enter');
      await until('videos', `document.querySelectorAll('.video.tile').length > 0`, 60);
    } else {
      await key('Escape');
      await library.subscribe('@LinusTechTips', 'Tech');
      await library.subscribe('UCHnyfMqiRRG1u-2MsSQLbXA');
    }
    const type = async (text) => { await page(`(() => { const input = document.querySelector('.panel input'); input.value = ${JSON.stringify(text)}; })()`); await key('Enter'); };
    const menuLabels = () => page(`[...document.querySelectorAll('.menu-item .label')].map((e) => e.firstChild.textContent)`);
    const choose = async (label) => { await page(`[...document.querySelectorAll('.menu-item')].find((e) => e.querySelector('.label').firstChild.textContent === ${JSON.stringify(label)}).click()`); await wait(500); };
    const heading = () => page(`document.querySelector('.content-head h1').textContent + ' / ' + document.querySelector('.content-head p').textContent`);
    if (steps.includes('list')) {
      await wait(1500);
      say('channels', (await library.channels()).map((channel) => `${channel.title} (${channel.unwatched})`));
      say('focus starts on a video', await page(`document.activeElement.classList.contains('video')`));
      await shot('02-list');
      const start = await focused();
      await key('Down');
      say('down: the next shelf', (await focused()) !== start);
      await key('Up', 'Left', 'Left');
      say('left at the start: side menu', await focused());
      await page(`window.__rsstube.focus(document.querySelector('[data-key="show:all"]'))`);
      await key('Enter');
      await wait(900);
      say('All Videos', await heading());
      await key('Right');
      say('right from the menu: a video', await page(`document.activeElement.classList.contains('video')`));
      await key('Right', 'Right', 'Down');
      await shot('03-all-videos');
      await page(`window.__rsstube.library('setFilter', { layout: 'list', grouping: 'none' })`);
      await wait(700);
      await shot('04-list-layout');
      await page(`window.__rsstube.library('setFilter', { layout: 'grid', grouping: 'folder' })`);
      await wait(700);
      await shot('04b-grid-layout');
      await page(`window.__rsstube.library('setFilter', { layout: 'shelves', grouping: 'channel', show: 'unwatched' })`);
      await wait(700);
    }
    if (steps.includes('groups')) {
      // Each list's own Videos per Group, Show More in place, and folding groups.
      const groups = () => page(`[...document.querySelectorAll('.section')].map((e) => [e.querySelector('.section-title span').textContent, e.querySelectorAll('.video:not(.more)').length, (e.querySelector('.group-more .count') || e.querySelector('.video.more') || {}).textContent || '', e.querySelector('.group-head') ? e.querySelector('.group-head').getAttribute('aria-expanded') : 'no header'].join(' | '))`);
      const groupMenu = async () => { await page(`window.__rsstube.focus(document.querySelector('.tools .chip'))`); await key('Enter'); await wait(400); };
      await page(`window.__rsstube.library('setFilter', { show: 'all', layout: 'grid', grouping: 'channel' })`);
      await wait(900);
      say('All Videos, a grid', await groups());
      say('videos per group here', (await library.state()).filter.perGroup);
      await page(`window.__rsstube.focus(document.querySelector('.group-more'))`);
      await key('Enter');
      await wait(900);
      say('after Show More', await groups());
      say('focus: the first one added', await page(`(() => { const e = document.activeElement; return e.classList.contains('video') && [...e.closest('.section').querySelectorAll('.video')].indexOf(e); })()`));
      await shot('04c-show-more');
      // By direction: up from the first video is its group's header, which folds it.
      await page(`window.__rsstube.focus(document.querySelector('.section .video'))`);
      await key('Up');
      say('up from a video', await focused());
      await key('Enter');
      await wait(700);
      say('folded', await groups());
      say('focus stays on the header', await focused());
      await key('Down');
      say('down from a folded group', await focused());
      await shot('04d-folded');
      await key('Up', 'Enter');
      await wait(700);
      say('opened again, at its limit', await groups());
      await groupMenu();
      say('Group By offers', await menuLabels());
      await shot('04e-group-menu');
      await choose('5');
      await wait(700);
      say('5 per group', await groups());
      await groupMenu();
      await choose('Collapse All Groups');
      await wait(700);
      say('Collapse All', await groups());
      await groupMenu();
      say('then offers', (await menuLabels()).filter((label) => label.includes('All Groups')));
      await choose('Expand All Groups');
      await wait(700);
      await page(`window.__rsstube.library('setFilter', { layout: 'list' })`);
      await wait(700);
      say('as a list', await groups());
      await shot('04f-list-groups');
      await page(`window.__rsstube.library('setFilter', { layout: 'shelves' })`);
      await wait(700);
      say('as shelves', await groups());
      await page(`window.__rsstube.library('setFilter', { show: 'unwatched' })`);
      await wait(700);
      const unwatched = (await library.state()).filter;
      say('Unwatched keeps its own', [unwatched.perGroup, unwatched.grouping, unwatched.sort]);
      await library.setFilter({ show: 'all', perGroup: '10' });
      await library.setFilter({ show: 'unwatched' });
      await wait(700);
    }
    if (steps.includes('menu')) {
      await page(`window.__rsstube.focus(document.querySelector('.video.tile'))`);
      await key('m');
      say('video menu', await menuLabels());
      await shot('05-video-menu');
      await choose('Add to Playlist…');
      await choose('New Playlist…');
      await type('Road Trip');
      await wait(600);
      say('asks how it plays', await menuLabels());
      await choose('Music');
      say('playlists', (await library.sidebar()).playlists);
      await page(`window.__rsstube.focus(document.querySelector('.video.tile'))`);
      const before = (await library.sidebar()).counts.unwatched;
      await key('x');
      await wait(500);
      say('X marks watched', `${before} → ${(await library.sidebar()).counts.unwatched}`);
      say('focus stays on a video', await page(`document.activeElement.classList.contains('video')`));
      await page(`window.__rsstube.focus(document.querySelector('[data-key^="playlist:"]'))`);
      await key('Enter');
      await wait(900);
      say('playlist screen', (await heading()) + ' / ' + await page(`[...document.querySelectorAll('.tools .chip')].map((e) => e.textContent).join(', ')`));
      await shot('05b-playlist');
    }
    if (steps.includes('add')) {
      await page(`void window.__rsstube.actions.add()`);
      await wait(600);
      await shot('05c-add');
      await type('https://vimeo.com/1');
      await wait(900);
      say('a wrong link', await page(`document.querySelector('.panel h2').textContent + ': ' + document.querySelector('.panel .message').textContent`));
      await key('Enter');
      await wait(500);
      await type('Look at this https://www.youtube.com/playlist?list=PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr nice');
      await until('the question', `document.querySelector('.menu-item') && document.querySelector('.panel h2').textContent`, 30);
      say('a playlist link asks', await page(`document.querySelector('.panel h2').textContent + ' — ' + document.querySelector('.panel .message').textContent`));
      say('answers', await menuLabels());
      await shot('05d-question');
      await choose('The Whole Playlist');
      await until('the playlist', `document.querySelector('.content-head h1').textContent.includes('Muumi')`, 40);
      say('followed', await heading());
      await shot('05e-followed-playlist');
    }
    if (steps.includes('kid')) {
      const kid = await library.createProfile('Mia', true);
      await library.switchProfile(kid.id);
      await wait(900);
      say('kid side menu', await page(`[...document.querySelectorAll('.side-item .label')].map((e) => e.textContent)`));
      await page(`void window.__rsstube.actions.settings()`);
      await wait(600);
      const sum = await page(`document.querySelector('.panel.pad .message').textContent`);
      say('settings asks', await page(`document.querySelector('.panel.pad h2').textContent`) + ': ' + sum);
      await shot('05f-gate');
      const answer = async (text, offset) => {
        const [a, b] = text.match(/\d+/g).map(Number);
        for (const digit of String(a * b + offset)) await page(`document.querySelector('[data-key="${digit}"]').click()`);
        await page(`document.querySelector('[data-key="✓"]').click()`);
        await wait(600);
      };
      await answer(sum, 1);
      say('a wrong answer keeps it shut', await page(`!!document.querySelector('.panel.pad') && !document.querySelector('.page')`));
      await answer(await page(`document.querySelector('.panel.pad .message').textContent`), 0);
      say('the right one opens Settings', await page(`!!document.querySelector('.page') && window.__rsstube.gate.isUnlocked()`));
      await key('Escape');
      await wait(400);
      say('lock button', await page(`document.querySelector('[data-key="lock"]').textContent`));
      await library.switchProfile('default');
      await wait(900);
    }
    if (steps.includes('settings')) {
      await page(`void window.__rsstube.actions.settings()`);
      await wait(700);
      await shot('09-settings');
      say('settings rows', await page(`document.querySelectorAll('.page .row').length`));
      await key('Escape');
    }
  } catch (error) {
    console.log('CHECK FAILED', error);
  }
  say('page errors', errors.length);
  app.quit();
};
