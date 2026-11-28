'use strict';
// Add from Phone, end to end in the real app, with this script playing the phone:
//   scripts/check.sh phone-check.js --debug-skip-onboarding
// It opens the screen with key presses, reads the QR code off a picture of the
// window (Chromium's own barcode reader, so the code is checked by something that
// didn't draw it), fetches the page a phone would get, sends a channel link and a
// channel file, and answers on the TV. Needs the network; pictures go to $OUT.
const fs = require('fs');
const os = require('os');
const path = require('path');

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
    fs.writeFileSync(file, (await window.webContents.capturePage()).toPNG());
    console.log('  picture', file);
    return file;
  };
  const until = async (label, code, seconds = 40) => {
    for (let i = 0; i < seconds * 4; i++) { const value = await page(code).catch(() => null); if (value) return value; await wait(250); }
    console.log('  TIMED OUT waiting for', label);
    return null;
  };
  const say = (label, value) => console.log(label.padEnd(34), typeof value === 'string' ? value : JSON.stringify(value));
  const menuLabels = () => page(`[...document.querySelectorAll('.menu-item .label')].map((e) => e.firstChild.textContent)`);
  window.webContents.on('console-message', (event) => { if (event.level === 'error' || event.level === 3) console.log('  PAGE ERROR', event.message); });

  try {
    await wait(1200);
    await key('Escape');
    // Reached with the keys alone: the side menu's own entry.
    await page(`window.__rsstube.focus(document.querySelector('[data-key="phone"]'))`);
    await key('Enter');
    await until('the screen', `!!document.querySelector('.panel.phone .code')`);
    say('focus on', await page(`document.activeElement.textContent`));
    const shown = await page(`document.querySelector('.panel.phone .address').textContent`);
    say('address shown', shown);
    const picture = await shot('phone-01-code');

    // The QR code, read back from the picture.
    const data = 'data:image/png;base64,' + fs.readFileSync(picture).toString('base64');
    const read = await page(`(async () => {
      if (!('BarcodeDetector' in window)) return 'no reader on this machine';
      const image = new Image(); image.src = ${JSON.stringify(data)}; await image.decode();
      const found = await new BarcodeDetector({ formats: ['qr_code'] }).detect(image);
      return found.length ? found[0].rawValue : 'nothing read';
    })()`).catch((error) => 'reader failed: ' + error.message);
    say('QR code reads as', read);
    say('QR code is the address', read === 'http://' + shown);
    const url = 'http://' + shown;

    // The phone's side.
    const got = await fetch(url);
    const html = await got.text();
    say('page', `${got.status}, ${html.length} bytes, ${/<textarea/.test(html) ? 'has the field' : 'NO FIELD'}`);
    say('a wrong key', (await fetch(url.slice(0, -1) + (url.endsWith('A') ? 'B' : 'A'))).status);
    const post = async (action, body) => (await fetch(`${url}/${action}`, { method: 'POST', body })).json();

    say('phone is told', await post('links', 'Look at https://www.youtube.com/@LinusTechTips\nnot a link'));
    await until('the channel', `[...document.querySelectorAll('#toast.shown')].some((e) => /Added/.test(e.textContent))`, 60);
    say('channels after a link', (await library.channels()).map((channel) => channel.title));
    say('the screen is still up', await page(`!!document.querySelector('.panel.phone')`));
    say('it says', await page(`document.querySelector('.panel.phone .state').textContent`));

    // A video link asks its question on the TV, over the code.
    say('phone is told', await post('links', 'https://youtu.be/jNQXAC9IVRw'));
    await until('the question', `document.querySelectorAll('.menu-item').length > 1`, 60);
    say('the TV asks', await menuLabels());
    await shot('phone-02-question');
    await key('Escape');

    const opml = `<?xml version="1.0"?><opml version="2.0"><body><outline text="Science">
      <outline type="rss" text="Veritasium" xmlUrl="https://www.youtube.com/feeds/videos.xml?channel_id=UCHnyfMqiRRG1u-2MsSQLbXA"/>
      <outline type="rss" text="A blog" xmlUrl="https://example.com/feed.xml"/></outline></body></opml>`;
    say('phone is told', await post('file', opml));
    await until('the result', `!!document.querySelector('.panel.menu h2')`);
    say('the TV says', await page(`document.querySelector('.panel.menu h2').textContent + ': ' + document.querySelector('.panel.menu .message').textContent`));
    await key('Enter');
    say('channels after the file', (await library.channels()).map((channel) => `${channel.title} [${channel.folder || ''}]`));
    say('not a channel file', await post('file', 'hello'));
    await until('the problem', `!!document.querySelector('.panel.menu h2')`);
    say('the TV says', await page(`document.querySelector('.panel.menu h2').textContent`));
    await key('Enter');

    // Back closes the screen and the door with it.
    await key('Escape');
    await wait(600);
    say('screen closed', await page(`!document.querySelector('.panel.phone')`));
    say('door closed', await fetch(url).then((response) => 'STILL OPEN ' + response.status, () => true));
    say('focus returns to', await page(`document.activeElement.dataset.key`));
  } catch (error) {
    console.log('CHECK FAILED', error.stack);
  }
  app.quit();
};
