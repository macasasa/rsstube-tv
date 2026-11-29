'use strict';
// The app updating itself, on screen, against a made-up release (no GitHub, no
// change to this machine's app):
//   scripts/check.sh update-check.js --debug-skip-onboarding --debug-update=9.9.9
// It finds the side menu's line, opens it with key presses, updates, watches the
// progress, and restarts. Pictures go to $OUT.
const fs = require('fs');
const os = require('os');
const path = require('path');

module.exports = async ({ app, window }) => {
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
    fs.writeFileSync(file, (await window.webContents.capturePage()).toPNG());
    console.log('  picture', file);
  };
  const until = async (label, code, seconds = 30) => {
    for (let i = 0; i < seconds * 4; i++) { const value = await page(code).catch(() => null); if (value) return value; await wait(250); }
    console.log('  TIMED OUT waiting for', label);
    return null;
  };
  const say = (label, value) => console.log(label.padEnd(34), typeof value === 'string' ? value : JSON.stringify(value));
  const status = () => page(`window.host.app('updateStatus')`);
  window.webContents.on('console-message', (event) => { if (event.level === 'error' || event.level === 3) console.log('  PAGE ERROR', event.message); });

  try {
    await wait(1200);
    say('before asking', (await status()).available);
    // The app asks by itself a little after the start; here, at once.
    await page(`window.host.app('updateCheck')`);
    const line = await until('the side menu line', `document.querySelector('[data-key="update"]')?.textContent`);
    say('side menu says', line);
    await shot('update-01-side');

    await page(`window.__rsstube.focus(document.querySelector('[data-key="update"]'))`);
    await key('Enter');
    await until('the question', `!!document.querySelector('.panel.menu')`);
    say('title', await page(`document.querySelector('.panel.menu h2').textContent`));
    say('choices', await page(`[...document.querySelectorAll('.menu-item .label')].map((e) => e.firstChild.textContent)`));
    say('focus on', await page(`document.activeElement.querySelector('.label')?.firstChild.textContent`));
    await shot('update-02-question');
    await key('Enter');

    await until('progress', `!!document.querySelector('.panel.progress')`);
    await until('a step of progress', `/[1-9]/.test(document.querySelector('.panel.progress .message')?.textContent || '')`);
    say('progress says', await page(`document.querySelector('.panel.progress .message')?.textContent`));
    await shot('update-03-progress');
    // Hidden, it carries on, and the side menu says how far.
    await page(`document.querySelector('.panel.progress .pill').click()`);
    await wait(400);
    say('side menu while hidden', await page(`document.querySelector('[data-key="update"]')?.textContent`));
    const ready = await until('ready', `document.querySelector('.panel.menu h2')?.textContent.includes('ready') && document.querySelector('.panel.menu h2').textContent`, 60);
    say('when done', ready);
    say('status', (await status()).phase);
    await shot('update-04-ready');
    // Later: Settings says so too.
    await key('Down', 'Enter');
    await wait(400);
    say('side menu after Later', await page(`document.querySelector('[data-key="update"]')?.textContent`));
    await page(`void window.__rsstube.actions.settings()`);
    await until('settings', `!!document.querySelector('.page [data-id="update"]')`);
    say('settings rows', await page(`[...document.querySelectorAll('.page .row')].filter((r) => /Update|Look for/.test(r.textContent)).map((r) => r.textContent)`));
    await page(`document.querySelector('.page [data-id="update"]').scrollIntoView()`);
    await shot('update-05-settings');
    await key('Escape');
    await wait(300);
    say('restarting', 'Restart Now');
    await page(`window.__rsstube.focus(document.querySelector('[data-key="update"]'))`);
    await key('Enter');
    await until('the restart question', `document.activeElement?.dataset.value === 'restart'`);
    say('choices', await page(`[...document.querySelectorAll('.menu-item .label')].map((e) => e.firstChild.textContent)`));
    app.once('before-quit', () => console.log('restart: the app is quitting, as it should'));
    await key('Enter');
  } catch (error) {
    console.log('FAILED', error.stack);
    app.quit();
  }
  setTimeout(() => { console.log('  still running after restart: quitting'); app.quit(); }, 8000);
};
