'use strict';
// The app used with a mouse: what is under it lights up and any key puts that away, the
// buttons named at the bottom right can be clicked, a video has its options at hand, the
// player comes up when the mouse moves and closes with a click, and a page that changes
// by itself stays where it was scrolled to.
//   scripts/check.sh mouse-check.js --debug-skip-onboarding
// Pictures go to $OUT. It follows a real channel and
// plays a real video for a moment.
const fs = require('fs');
const os = require('os');
const path = require('path');

module.exports = async ({ app, window, library }) => {
  const out = process.env.OUT || os.tmpdir();
  const page = (code) => window.webContents.executeJavaScript(code, true);
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const shot = async (name) => { await wait(400); fs.writeFileSync(path.join(out, name + '.png'), (await window.webContents.capturePage()).toPNG()); };
  let failed = 0;
  const check = (label, right, value = '') => { if (!right) failed += 1; console.log((right ? 'ok   ' : 'WRONG') + ' ' + label, right ? '' : JSON.stringify(value)); };
  const send = (event) => window.webContents.sendInputEvent(event);
  const key = async (keyCode) => { send({ type: 'keyDown', keyCode }); send({ type: 'keyUp', keyCode }); await wait(350); };
  const middle = (selector) => page(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return null; const b = e.getBoundingClientRect(); return { x: Math.round(b.x + b.width / 2), y: Math.round(b.y + b.height / 2) }; })()`);
  const over = async (selector) => { const at = await middle(selector); if (!at) { check('there is a ' + selector, false); return null; } for (const off of [4, 3, 2, 1, 0]) { send({ type: 'mouseMove', x: at.x - off, y: at.y - off }); await wait(40); } await wait(350); return at; };
  const click = async (selector) => { const at = await over(selector); if (!at) return; send({ type: 'mouseDown', ...at, button: 'left', clickCount: 1 }); send({ type: 'mouseUp', ...at, button: 'left', clickCount: 1 }); await wait(700); };
  const style = (selector, name) => page(`getComputedStyle(document.querySelector(${JSON.stringify(selector)})).${name}`);
  const pointing = () => page(`document.documentElement.classList.contains('pointing')`);
  window.webContents.on('console-message', (event) => { if (event.level === 'error' || event.level === 3) { failed += 1; console.log('  PAGE ERROR', event.message); } });

  try {
    await wait(1500);
    await library.subscribe('UCHnyfMqiRRG1u-2MsSQLbXA');
    await library.setFilter({ show: 'all' });
    for (let i = 0; i < 80 && !(await page(`!!document.querySelector('.video.tile')`)); i++) await wait(250);
    await wait(800);
    check('no pointer, no hover', !(await pointing()) && (await style('body', 'cursor')) === 'none');
    await over('.side-item:not(.selected):not(:focus)');
    check('a control under the mouse lights up', /inset/.test(await page(`getComputedStyle(document.querySelector('[data-f]:hover')).boxShadow`)), await page(`getComputedStyle(document.querySelector('[data-f]:hover')).boxShadow`));
    await page(`window.__rsstube.focus(document.querySelector('.side-item'))`);
    await over('.video.tile');
    check('a video lifts', /1\.025/.test(await style('.video.tile:hover', 'transform')), await style('.video.tile', 'transform'));
    check('its options are at hand', (await style('.video.tile:hover .options', 'display')) === 'grid');
    await shot('m1-hover');
    await click('.video.tile .options');
    check('the options open, and nothing plays', await page(`!!document.querySelector('.panel.menu') && !document.querySelector('.player')`));
    await over('.menu-item:not(:focus)');
    await shot('m2-menu');
    await click('.backdrop .hint[data-pad="B"]');
    check('Back closes them', await page(`!document.querySelector('.panel')`));
    await key('Down');
    check('a key puts the pointer away', !(await pointing()));

    // A page that is drawn again by itself, scrolled to its end with the focus at its top.
    await page(`document.querySelector('[data-key="settings"]').click()`);
    await wait(900);
    const scrolled = await page(`(() => { const body = document.querySelector('.page-body'); body.scrollTop = 9999; return body.scrollTop; })()`);
    // Opening a page under it and coming back draws it again.
    const row = await page(`(() => { const row = [...document.querySelectorAll('.page .row[data-id]')].find((e) => /Privacy/.test(e.textContent)); row.focus({ preventScroll: true }); return row.dataset.id; })()`);
    await key('Enter');
    await wait(500);
    await key('Escape');
    await wait(700);
    const after = await page(`({ top: document.querySelector('.page-body').scrollTop, id: document.activeElement.dataset.id })`);
    check('a page drawn again stays where it was', Math.abs(after.top - scrolled) < 2 && after.id === row, { scrolled, row, after });
    await over('.page .row:not(:focus)');
    await shot('m3-page');
    await click('.page .hint[data-pad="B"]');
    check('Back leaves the page', await page(`!document.querySelector('.page')`));

    await click('.video.tile .title');
    check('a click plays', await page(`!!document.querySelector('.player')`));
    for (let i = 0; i < 100 && !(await page(`(window.__rsstube.player.snapshot() || {}).ready === true`).catch(() => false)); i++) await wait(250);
    await wait(6500);
    check('the controls step aside', !(await page(`document.querySelector('.player').classList.contains('awake')`)));
    await over('.player-stage');
    check('the mouse brings them back', await page(`document.querySelector('.player').classList.contains('awake')`));
    await shot('m4-player');
    const before = await page(`window.__rsstube.player.snapshot().paused`);
    await click('.player-stage');
    await wait(900);
    check('a click on the picture plays or pauses', (await page(`window.__rsstube.player.snapshot().paused`)) !== before);
    await click('.player-close');
    check('and the arrow closes the player', await page(`!document.querySelector('.player')`));
  } catch (error) {
    failed += 1;
    console.log('CHECK FAILED', error);
  }
  console.log(failed ? `${failed} WRONG` : 'ALL RIGHT');
  app.quit();
};
