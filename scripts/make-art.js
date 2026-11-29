'use strict';
// Draws the app icon and Steam's library artwork, using Electron as the renderer so
// the project needs no image tools:
//   npx electron scripts/make-art.js
// The mark and the red are the iOS app's icon (its AppIcon.icon layers, copied here).
// The pictures are committed; run this only when the artwork changes. The wordmark is
// set in Avenir Next, which macOS has, so run it on a Mac.
const { app, BrowserWindow } = require('electron');
const fs = require('fs');
const path = require('path');

const RED = '#E5312A';
// The play button with the RSS dot and waves cut out of it, on the icon's 1024 canvas.
const MARK = 'M369.37,222.41 L721.24,374.35 A149.93,149.93 0 0 1 721.24,649.65 L369.37,801.59 A149.93,149.93 0 0 1 160,663.94 L160,360.06 A149.93,149.93 0 0 1 369.37,222.41 Z M599.8,512 A62,62 0 1 0 723.8,512 A62,62 0 1 0 599.8,512 Z M453.06,626.19 A237.93,237.93 0 0 1 453.06,397.81 A44,44 0 0 1 530.26,440.04 A149.93,149.93 0 0 0 530.26,583.96 A44,44 0 0 1 453.06,626.19 Z M290.28,694.37 A413.87,413.87 0 0 1 290.28,329.63 A44,44 0 0 1 369.27,368.41 A325.87,325.87 0 0 0 369.27,655.59 A44,44 0 0 1 290.28,694.37 Z';
// The mark alone, cropped to its outline, for setting next to the name.
const mark = (height) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="160 210 652 604" height="${height}"><path fill="#fff" fill-rule="evenodd" d="${MARK}"/></svg>`;
const name = (size) => `<span style="font: 700 ${size}px 'Avenir Next', 'Helvetica Neue', sans-serif; color: #fff; letter-spacing: -0.02em; line-height: 1">RSSTube</span>`;
// A lighter corner and a darker one, so a large red surface isn't flat on a TV.
const backdrop = `background: radial-gradient(120% 140% at 0% 0%, #F0483A 0%, ${RED} 45%, #B81F1C 100%)`;
const centered = (direction, gap, content) =>
  `<div style="width:100%;height:100%;display:flex;flex-direction:${direction};align-items:center;justify-content:center;gap:${gap}px">${content}</div>`;

// The iOS icon places the mark 30 points right of center, where a play triangle
// looks centered.
const icon = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="512" height="512">
  <rect width="1024" height="1024" rx="230" fill="${RED}"/>
  <path transform="translate(30 0)" fill="#fff" fill-rule="evenodd" d="${MARK}"/>
</svg>`;

// The web client's icon (tab, side menu) is the same picture as a file of text, so
// it stays sharp at any size. The home-screen one has no corners of its own: iOS
// rounds it.
const iconFile = icon.replace(' width="512" height="512"', '');
const homeIcon = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="180" height="180">
  <rect width="1024" height="1024" fill="${RED}"/>
  <path transform="translate(30 0)" fill="#fff" fill-rule="evenodd" d="${MARK}"/>
</svg>`;
const PAGES = 'server/src/server/pages';

// The hero sits behind the logo and may hold no text: the feed's waves, spreading
// from the left edge, faint enough to stay a background.
const waves = [520, 900, 1280, 1660, 2040, 2420, 2800, 3180]
  .map((radius) => `<circle cx="-200" cy="620" r="${radius}" fill="none" stroke="#fff" stroke-opacity="0.05" stroke-width="150"/>`).join('');
const hero = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 3840 1240" width="100%" height="100%" style="display:block">${waves}</svg>`;

// Sizes are the ones Steam asks for (Steamworks, Library Assets).
const pictures = [
  { file: 'ui/icon.png', width: 512, height: 512, body: icon },
  { file: `${PAGES}/touch-icon.png`, width: 180, height: 180, body: homeIcon },
  { file: 'steam/capsule.png', width: 600, height: 900, style: backdrop, body: centered('column', 56, mark(250) + name(112)) },
  { file: 'steam/header.png', width: 920, height: 430, style: backdrop, body: centered('row', 36, mark(170) + name(150)) },
  { file: 'steam/hero.png', width: 3840, height: 1240, style: backdrop, body: hero },
  // No background: Steam lays the logo over the hero.
  { file: 'steam/logo.png', width: 1280, height: 320, body: centered('row', 56, mark(252) + name(224)) }
];

async function draw({ file, width, height, style = 'background: transparent', body }) {
  const window = new BrowserWindow({ width, height, show: false, frame: false, transparent: true,
    useContentSize: true, enableLargerThanScreen: true, webPreferences: { offscreen: true } });
  window.webContents.setFrameRate(30);
  const page = `<body style="margin:0;width:${width}px;height:${height}px;overflow:hidden;${style}">${body}</body>`;
  await window.loadURL('data:text/html;charset=utf-8,' + encodeURIComponent(page));
  await window.webContents.executeJavaScript('document.fonts.ready.then(() => new Promise((done) => setTimeout(done, 300)))');
  const image = await window.webContents.capturePage();
  const target = path.join(__dirname, '..', file);
  fs.mkdirSync(path.dirname(target), { recursive: true });
  // A high-density screen captures at twice the size; the file is always the stated one.
  fs.writeFileSync(target, image.resize({ width, height, quality: 'best' }).toPNG());
  console.log(`${file} ${width}x${height}`);
  window.destroy();
}

app.disableHardwareAcceleration();
// Each picture closes its window; without this the first one would end the run.
app.on('window-all-closed', () => {});
app.whenReady().then(async () => {
  fs.writeFileSync(path.join(__dirname, '..', PAGES, 'icon.svg'), iconFile + '\n');
  console.log(`${PAGES}/icon.svg`);
  for (const picture of pictures) await draw(picture);
  app.quit();
});
