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
  const steps = (process.env.STEPS || 'onboarding,list,groups,playing,playlists,folders,chapters,keep,older,menu,add,kid,settings').split(',');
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
      // By direction: up from the first video is its group's header, where X folds it.
      await page(`window.__rsstube.focus(document.querySelector('.section .video'))`);
      await key('Up');
      say('up from a video', await focused());
      await key('x');
      await wait(700);
      say('folded', await groups());
      say('focus stays on the header', await focused());
      await key('Down');
      say('down from a folded group', await focused());
      await shot('04d-folded');
      await key('Up', 'x');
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
      await page(`window.__rsstube.library('setFilter', { grouping: 'none' })`);
      await wait(700);
      say('shelves without groups: a grid', await page(`!!document.querySelector('.sections .grid') && !document.querySelector('.sections .shelf')`));
      await page(`window.__rsstube.library('setFilter', { grouping: 'channel' })`);
      await wait(700);
      await page(`window.__rsstube.library('setFilter', { show: 'unwatched' })`);
      await wait(700);
      const unwatched = (await library.state()).filter;
      say('Unwatched keeps its own', [unwatched.perGroup, unwatched.grouping, unwatched.sort]);
      await library.setFilter({ show: 'all', perGroup: '10' });
      await library.setFilter({ show: 'unwatched' });
      await wait(700);
    }
    if (steps.includes('playing')) {
      // Next brings the playing video to the middle of the list under the player;
      // closing the player comes back to it, and moves nothing that is in clear view.
      const made = await library.createPlaylist('Long One', 'videos');
      await library.setFilter({ show: 'all', grouping: 'none', layout: 'list' });
      const all = (await library.list({})).sections.flatMap((section) => section.videos).slice(0, 24);
      for (const video of all) await library.toggleItem(made.id, video.videoID);
      await library.setFilter({ playlistID: made.id, layout: 'list' });
      await wait(1200);
      const place = (id) => page(`(() => { const area = document.querySelector('.content').getBoundingClientRect(); const tile = [...document.querySelectorAll('.content .video')].find((e) => e.dataset.key === ${JSON.stringify(id)}); if (!tile) return null; const row = tile.getBoundingClientRect(); return Math.round(((row.top + row.bottom) / 2 - area.top) / area.height * 100); })()`);
      const scrolled = () => page(`Math.round(document.querySelector('.content').scrollTop)`);
      const ids = all.map((video) => video.videoID);
      say('a playlist of', ids.length);
      await page(`void window.__rsstube.actions.play(${JSON.stringify(ids[0])}, { playlistID: ${JSON.stringify(made.id)} })`);
      await until('the player', `window.__rsstube.player.isOpen()`);
      await wait(1500);
      say('opened at the top, scrolled', await scrolled());
      for (let i = 0; i < 12; i++) { await page(`window.__rsstube.player.debugActions.next(true)`); await wait(250); }
      await wait(1200);
      const playing = (await page(`window.__rsstube.player.snapshot()`)).videoID;
      say('after 12 Nexts plays the 13th', playing === ids[12]);
      say('its row, % down the list', await place(playing));
      say('scrolled under the player', await scrolled());
      await page(`void window.__rsstube.player.close()`);
      await wait(1500);
      say('closed: focus on the playing video', (await focused()) === playing);
      say('still in the middle', await place(playing));
      await shot('04g-playing-row');
      // Come back without a Next: a row in clear view stays where it is.
      await key('Down', 'Down', 'Down');
      await wait(900);
      const before = await scrolled();
      const here = await focused();
      await key('Enter');
      await until('the player', `window.__rsstube.player.isOpen()`);
      await wait(1500);
      await page(`void window.__rsstube.player.close()`);
      await wait(1500);
      say('opened and closed: the list stays', [before, await scrolled(), (await focused()) === here]);
      // Scrolled away meanwhile (as a redraw may leave it): closing brings the row back.
      await key('Enter');
      await until('the player', `window.__rsstube.player.isOpen()`);
      await wait(1200);
      await page(`window.__rsstube.player.debugActions.next(true)`);
      await wait(600);
      const last = (await page(`window.__rsstube.player.snapshot()`)).videoID;
      await page(`document.querySelector('.content').scrollTop = 0`);
      await page(`void window.__rsstube.player.close()`);
      await wait(1800);
      say('out of view: brought back', [await scrolled() > 0, await place(last), (await focused()) === last]);
      await library.setFilter({ playlistID: null, show: 'unwatched', layout: 'shelves', grouping: 'channel' });
      await wait(700);
    }
    if (steps.includes('playlists')) {
      // The playlists opened last and All Playlists in the side menu; All Playlists
      // beside the menu, with a search; several ticked and played as one; a mix saved.
      const videos = (await library.list({})).sections.flatMap((section) => section.videos);
      await library.setFilter({ show: 'all', grouping: 'none' });
      const pool = (await library.list({})).sections.flatMap((section) => section.videos).map((video) => video.videoID);
      const made = {};
      for (const [name, kind, from, to] of [['Ambient', 'videos', 0, 3], ['Blues', 'music', 3, 5], ['Cooking', 'videos', 5, 7], ['Drone', 'videos', 0, 0], ['Electro', 'videos', 0, 0], ['Folk Night', 'music', 6, 8], ['Guitar', 'videos', 0, 0]]) {
        made[name] = (await library.createPlaylist(name, kind)).id;
        for (const id of pool.slice(from, to)) await library.toggleItem(made[name], id);
      }
      await library.setFilter({ show: 'unwatched', grouping: 'channel' });
      await wait(900);
      const sidePlaylists = () => page(`[...document.querySelectorAll('.side [data-key^="playlist"] .label')].map((e) => e.textContent)`);
      const rows = () => page(`[...document.querySelectorAll('.playlist-row')].map((e) => e.querySelector('.label').firstChild.textContent + (e.classList.contains('ticked') ? ' ✓' : ''))`);
      const chips = () => page(`[...document.querySelectorAll('.tools .chip')].map((e) => e.textContent)`);
      const pressChip = async (label) => { await page(`window.__rsstube.focus([...document.querySelectorAll('.tools .chip')].find((e) => e.textContent === ${JSON.stringify(label)}))`); await key('Enter'); await wait(700); };
      // The Playlists section may have been folded away on this machine before.
      await page(`(() => { const section = document.querySelector('[data-key="section:playlists"]'); if (section.getAttribute('aria-expanded') === 'false') section.click(); })()`);
      await wait(500);
      say('side menu, nothing opened', await sidePlaylists());
      await library.setFilter({ playlistID: made['Guitar'] });
      await library.setFilter({ playlistID: made['Folk Night'] });
      await wait(900);
      say('after opening two', await sidePlaylists());
      await page(`window.__rsstube.focus(document.querySelector('[data-key="playlists:all"]'))`);
      await key('Enter');
      await wait(900);
      say('All Playlists', (await heading()) + ' / ' + (await rows()).join(', '));
      say('the menu stays, and marks it', await page(`!!document.querySelector('.side') && document.querySelector('[data-key="playlists:all"]').classList.contains('selected')`));
      say('focus on', await focused());
      say('tools', await chips());
      await pressChip('Search');
      await type('night FOLK');
      await wait(800);
      say('search: every word, any order', (await heading()) + ' / ' + (await rows()).join(', '));
      await pressChip('Clear Search');
      await pressChip('Select');
      say('selecting: tools', await chips());
      // By direction: down from the tools to the rows, ticking as it goes.
      await key('Down', 'Enter', 'Down', 'Enter', 'Down', 'Enter');
      say('ticked by direction', (await heading()) + ' / ' + (await rows()).join(', '));
      await shot('04h-all-playlists');
      await pressChip('Play');
      await until('the player', `window.__rsstube.player.isOpen()`);
      await wait(1200);
      const snap = await page(`window.__rsstube.player.snapshot()`);
      say('plays the mix from its top', [snap.videoID === pool[0], snap.index]);
      say('the player says', await until('its line', `(document.querySelector('.player-top p').textContent.match(/[0-9]+ of [0-9]+ · [0-9]+ Playlists/) || [])[0]`, 20));
      await page(`void window.__rsstube.player.close()`);
      await wait(1200);
      say('the mix', (await heading()) + ' / ' + (await chips()).join(', '));
      say('its videos, each once', await page(`document.querySelectorAll('.content .video').length`));
      say('a song has no unwatched dot', await page(`[...document.querySelectorAll('.content .video')].map((e) => (e.classList.contains('fresh') ? 'video' : 'song')).join(' ')`));
      say('the menu marks All Playlists', await page(`document.querySelector('[data-key="playlists:all"]').classList.contains('selected')`));
      await shot('04i-mix');
      await pressChip('More');
      say('More', await menuLabels());
      await choose('Save as Playlist…');
      say('both kinds: asks', await menuLabels());
      await choose('Music');
      await type('Ambient');
      say('a name that is taken', await page(`document.querySelector('.panel .error').textContent`));
      await type('Morning Mix');
      await wait(1200);
      say('saved and opened', await heading());
      say('side menu', await sidePlaylists());
      // Change Selection from a mix starts with its playlists ticked.
      await library.setFilter({ mix: [made['Ambient'], made['Blues']] });
      await wait(900);
      await pressChip('More');
      await choose('Change Selection');
      await wait(700);
      say('ticked to start with', (await rows()).filter((row) => row.endsWith('✓')));
      await key('Escape');
      await wait(500);
      say('Back ends selecting', await chips());
      await library.setFilter({ show: 'unwatched', playlistID: null, layout: 'shelves', grouping: 'channel' });
      await wait(700);
    }
    if (steps.includes('folders')) {
      // Folder icons everywhere a folder shows, the New and Edit Folder screen, and a
      // group's header: A shows only that group, X folds it.
      const drawings = Object.fromEntries((await page(`window.host.app('folderIcons')`)).flatMap((group) => group.icons).map((item) => [item.path, item.name]));
      const drawn = (selector) => page(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); return e ? e.getAttribute('d') : null; })()`).then((d) => drawings[d] || d);
      say('icons with a drawing', Object.keys(drawings).length);
      await library.setFolderIcon('Tech', 'tech');
      await library.setFilter({ show: 'all', layout: 'grid', grouping: 'folder' });
      await wait(900);
      say('side menu draws', await drawn('[data-key="folder:Tech"] svg path'));
      say('group headers', await page(`[...document.querySelectorAll('.group-head')].map((e) => e.querySelector('span').textContent + ' ' + e.getAttribute('aria-label'))`));
      say('the folder group draws', await drawn('.group-head svg path'));
      const hintText = () => page(`[...document.querySelectorAll('.content .hints > span')].map((e) => e.textContent).join(' | ')`);
      await page(`window.__rsstube.focus(document.querySelector('.section .video'))`);
      say('hints on a video', await hintText());
      await key('Up');
      say('hints on a header', (await focused()) + ' / ' + await hintText());
      await key('x');
      await wait(700);
      say('X folds it', await page(`document.querySelector('.group-head').getAttribute('aria-expanded') + ' / ' + document.querySelector('.section').querySelectorAll('.video').length`));
      say('hints then', await hintText());
      await key('x');
      await wait(700);
      await key('Enter');
      await wait(900);
      say('A shows only it', (await heading()) + ' / headers ' + await page(`document.querySelectorAll('.section-title').length`) + ' / menu marks ' + await page(`document.querySelector('[data-key="folder:Tech"]').classList.contains('selected')`));
      await page(`window.__rsstube.focus(document.querySelector('[data-key="show:all"]'))`);
      await key('Enter');
      await wait(900);
      // The channels in no folder have nothing to narrow to: A folds.
      await page(`window.__rsstube.focus(document.querySelector('.section:last-of-type .video'))`);
      await key('Up');
      say('no folder: hints', (await focused()) + ' / ' + await hintText());
      await key('Enter');
      await wait(700);
      say('no folder: A folds', await page(`[...document.querySelectorAll('.group-head')].pop().getAttribute('aria-expanded')`));
      await key('Enter');
      await wait(700);
      await library.setFilter({ grouping: 'channel' });
      await wait(900);
      await page(`window.__rsstube.focus(document.querySelector('.group-head'))`);
      await key('Enter');
      await wait(900);
      say('a channel header: only it', (await heading()) + ' / ' + await page(`[...document.querySelectorAll('.tools .chip')].map((e) => e.textContent)[0]`));
      await library.setFilter({ scope: null, show: 'unwatched' });
      await wait(700);
      // Edit Folder: the name and the icon on one screen.
      await page(`void window.__rsstube.actions.settings()`);
      await wait(700);
      const row = async (label) => { await page(`[...document.querySelectorAll('.page:last-of-type .row')].find((e) => e.querySelector('.label').firstChild.textContent === ${JSON.stringify(label)}).click()`); await wait(700); };
      await row('Folders');
      say('Folders lists', await page(`[...document.querySelectorAll('.page:last-of-type .row')].map((e) => e.querySelector('.label').textContent)`));
      say('with its icon', await drawn('.page:last-of-type .row svg path'));
      await row('Tech');
      await choose('Edit Folder');
      say('the screen', await page(`document.querySelector('.panel.folder-edit h2').textContent + ' / ' + document.querySelector('.panel.folder-edit input').value + ' / ' + document.querySelectorAll('.icon-choice').length + ' icons / ' + document.querySelector('.icon-name').textContent`));
      say('focus starts on its icon', await focused());
      await key('Right', 'Enter');
      say('right, select', (await focused()) + ' / ' + await page(`document.querySelector('.icon-name').textContent`));
      await key('Up', 'Up', 'Up');
      say('up reaches the name', await page(`document.activeElement.tagName`));
      await shot('04j-edit-folder');
      await page(`document.querySelector('.panel.folder-edit input').value = 'Technology'`);
      await key('Enter');
      await wait(900);
      say('saved', JSON.stringify((await library.sidebar()).folderIcons) + ' / ' + (await library.folders()).join(', '));
      await key('Escape', 'Escape');
      await wait(500);
      // New Folder, from moving a channel: the name and the icon, then the channel gets it.
      const channel = (await library.channels()).find((item) => !item.folder);
      await page(`void window.__rsstube.actions.moveToFolder(${JSON.stringify(channel.channelID)})`);
      await wait(700);
      say('the picker', await menuLabels());
      say('with its icon', await drawn('.menu-item[data-value="Technology"] svg path'));
      await choose('New Folder…');
      say('new: focus on', await page(`document.activeElement.tagName + ' / ' + document.querySelector('.icon-name').textContent`));
      await page(`document.querySelector('.panel.folder-edit input').value = 'Science'`);
      await page(`document.querySelector('.icon-choice[data-key="science"]').click()`);
      await key('Enter');
      await wait(1200);
      say('made', JSON.stringify((await library.sidebar()).folderIcons) + ' / ' + (await library.folders()).join(', '));
      await shot('04k-folders');
      await library.setFilter({ show: 'unwatched', layout: 'shelves', grouping: 'channel' });
      await wait(700);
    }
    if (steps.includes('chapters')) {
      // A description's chapters: the one that plays over the bar, marks on the bar,
      // a Chapters list that jumps, and headings in the transcript.
      const id = process.env.CHAPTER_VIDEO || 'aqz-KE-bpKQ';
      await library.addVideo({ videoID: id, title: 'A film in parts', authorName: 'Someone' },
        'A short film.\nMade at 9:30 one morning.\n\n0:00 Opening\n1:00 - The forest (and its birds)\n(3:30) The chase\n8:00 | Credits\n45:00 A time past the end\n\nThanks for watching.');
      await library.setSettings('default', { details: 'transcript' });
      await wait(600);
      const snap = () => page(`window.__rsstube.player.snapshot()`);
      await page(`void window.__rsstube.actions.play(${JSON.stringify(id)}, null, true)`);
      await until('the video', `(() => { const s = window.__rsstube.player.snapshot(); return s && s.ready && s.time > 1 && s.chapters.length; })()`, 60);
      let now = await snap();
      say('chapters, with the real length', now.chapters);
      say('plays', now.chapter + ' / over the bar: ' + await page(`document.querySelector('.player-chapter').textContent`));
      say('marks on the bar, % along', await page(`[...document.querySelectorAll('.chapter-marks i')].map((e) => Math.round(parseFloat(e.style.left)))`));
      say('a Chapters button', await page(`!!document.querySelector('.player-buttons [data-id="chapters"]')`));
      await page(`window.__rsstube.focus(document.querySelector('.player-buttons [data-id="chapters"]'))`);
      await key('Enter');
      await wait(700);
      say('the list', await page(`[...document.querySelectorAll('.menu-item')].map((e) => e.querySelector('.label').firstChild.textContent + ' ' + e.querySelector('small').textContent + (e.querySelector('.icon') ? ' ✓' : ''))`));
      say('focus on the one playing', await page(`document.activeElement.querySelector('.label').firstChild.textContent`));
      await shot('04l-chapters');
      await key('Down', 'Down', 'Enter');
      await wait(2500);
      now = await snap();
      say('jumped to', now.chapter + ' at ' + Math.round(now.time) + ' s / over the bar: ' + await page(`document.querySelector('.player-chapter').textContent`));
      // The transcript, when the video has one: each chapter is a heading with its time.
      await until('the transcript', `(() => { const s = window.__rsstube.player.snapshot(); return s && typeof s.transcript === 'number' ? true : s && ['none', 'failed', 'unavailable'].includes(s.transcript); })()`, 30);
      now = await snap();
      say('transcript lines', now.transcript);
      if (typeof now.transcript === 'number') {
        say('headings', await page(`[...document.querySelectorAll('.chapter-head')].map((e) => e.textContent + (e.classList.contains('current') ? ' ←' : ''))`));
        say('headings (H) among the lines (l)', await page(`[...document.querySelector('.details-body.lines').children].map((e) => (e.classList.contains('chapter-head') ? 'H' : 'l')).join('')`));
        await page(`window.__rsstube.focus(document.querySelector('.chapter-head[data-chapter="1"]'))`);
        await key('Enter');
        await wait(2500);
        now = await snap();
        say('a heading plays from there', now.chapter + ' at ' + Math.round(now.time) + ' s');
        await shot('04m-transcript-chapters');
      }
      await page(`void window.__rsstube.player.close()`);
      await wait(900);
      // A video whose description lists none has no button and no name.
      await library.addVideo({ videoID: 'jNQXAC9IVRw', title: 'Me at the zoo', authorName: 'jawed' }, 'We are at 0:05 in front of the elephants.');
      await page(`void window.__rsstube.actions.play('jNQXAC9IVRw', null, true)`);
      await until('the video', `(() => { const s = window.__rsstube.player.snapshot(); return s && s.ready && s.time > 1; })()`, 60);
      say('no chapters: no button, no name', await page(`!document.querySelector('.player-buttons [data-id="chapters"]') && document.querySelector('.player-chapter').textContent === ''`));
      await page(`void window.__rsstube.player.close()`);
      await library.setSettings('default', { details: 'description' });
      await wait(700);
    }
    if (steps.includes('keep')) {
      // Keep Videos: a channel with 40 uploads a month apart, kept forever so far.
      // A shorter period asks first, with how many would go, and removes at once.
      const backup = JSON.parse(await library.exportBackup());
      const channel = 'UCaaaaaaaaaaaaaaaaaaaaaa';
      backup.profiles.find((profile) => profile.id === 'default').settings.keepVideos = 'forever';
      backup.channels.push({ profileID: 'default', channelID: channel, title: 'A Channel of Old Videos', addedAt: Date.now(), lastRefreshedAt: Date.now() });
      const old = (n) => ('old' + n).padEnd(11, '_');
      for (let n = 0; n < 40; n++) {
        backup.videos.push({ profileID: 'default', videoID: old(n), channelID: channel, title: 'Old ' + n, publishedAt: Date.now() - n * 30 * 86400000, firstSeenAt: Date.now(),
          isWatched: true, lastPlayedAt: n === 39 ? Date.now() : null });
      }
      say('imported', await library.importBackup(JSON.stringify(backup)));
      const kept = async () => (await library.channels()).find((item) => item.channelID === channel);
      await library.setFilter({ show: 'all', scope: { type: 'channel', value: channel } });
      await wait(900);
      say('before', await heading());
      await page(`void window.__rsstube.actions.settings()`);
      await wait(700);
      const row = async (label) => { await page(`[...document.querySelectorAll('.page:last-of-type .row')].find((e) => e.querySelector('.label').firstChild.textContent === ${JSON.stringify(label)}).click()`); await wait(700); };
      await row('Videos & Lists');
      say('the row', await page(`(() => { const e = document.querySelector('.page:last-of-type .row[data-id="keep"]'); return e.querySelector('.label').firstChild.textContent + ': ' + e.querySelector('.value').textContent; })()`));
      await page(`window.__rsstube.focus(document.querySelector('.page:last-of-type .row[data-id="keep"]'))`);
      await key('Enter');
      await wait(600);
      say('offers', await menuLabels());
      say('focus on the one chosen', await page(`document.activeElement.querySelector('.label').firstChild.textContent`));
      await key('Up', 'Enter');
      await wait(900);
      say('asks first', await page(`document.querySelector('.panel.menu h2').textContent + ' / ' + document.querySelector('.panel.menu .message').textContent`));
      say('focus on', await page(`document.activeElement.querySelector('.label').firstChild.textContent`));
      await shot('04n-keep-videos');
      await key('Enter');
      await wait(600);
      say('Cancel keeps them', await page(`document.querySelector('.page:last-of-type .row[data-id="keep"] .value').textContent`) + ' / ' + (await library.list({})).total);
      await key('Enter');
      await wait(600);
      await choose('1 Year');
      await choose('Remove');
      await wait(900);
      say('Remove', await page(`document.querySelector('.page:last-of-type .row[data-id="keep"] .value').textContent`) + ' / ' + (await library.list({})).total + ' left / ' + await page(`document.getElementById('toast').textContent`));
      say('the played one stays', (await library.list({})).sections.flatMap((section) => section.videos).some((video) => video.videoID === old(39)));
      // Back to Forever asks nothing: it removes nothing.
      await key('Enter');
      await wait(600);
      await choose('Forever');
      say('Forever asks nothing', await page(`!document.querySelector('.panel.menu') && document.querySelector('.page:last-of-type .row[data-id="keep"] .value').textContent`));
      await key('Escape', 'Escape');
      await wait(500);
      await library.setFilter({ show: 'unwatched', scope: null, layout: 'shelves', grouping: 'channel' });
      await wait(700);
    }
    if (steps.includes('older')) {
      // A channel's older videos, live from YouTube under its All Videos: shown, and
      // saved only when one is played or put in a list.
      const channel = (await library.channels()).find((item) => item.title === 'Veritasium');
      await library.setFilter({ show: 'all', layout: 'grid', scope: { type: 'channel', value: channel.channelID } });
      await wait(1200);
      const inLibrary = async () => (await library.list({})).total;
      const olderTiles = () => page(`document.querySelectorAll('.older .video').length`);
      const before = await inLibrary();
      say('the channel alone', (await heading()) + ' / button: ' + await page(`document.querySelector('[data-key="older"]').textContent`));
      // By direction: down from the last video is the button.
      await page(`window.__rsstube.focus([...document.querySelectorAll('.section:not(.older) .video')].pop())`);
      await key('Down');
      say('down from the last video', await focused());
      await key('Enter');
      await until('older videos', `document.querySelectorAll('.older .video').length > 0`, 40);
      await wait(700);
      const first = await olderTiles();
      say('older videos shown', first + ' / ' + await page(`document.querySelector('.older .section-note').textContent`));
      say('focus: the first one brought', await page(`document.activeElement === document.querySelector('.older .video')`));
      say('none of them saved', (await inLibrary()) === before);
      say('button now', await page(`document.querySelector('[data-key="older"]').textContent`));
      await shot('04o-older-videos');
      // Options: what can be done with one puts it in the library.
      const picked = await page(`document.activeElement.dataset.key`);
      await key('m');
      await wait(500);
      say('its options', await menuLabels());
      await choose('Watch Later');
      await wait(900);
      say('saved for later', [(await library.sidebar()).counts.watchLater, (await inLibrary()) === before + 1, (await olderTiles()) === first - 1]);
      const saved = await library.videoDTO(picked);
      say('as the channel\'s, with its age', [saved.channelTitle, saved.isWatched, Math.round((Date.now() - saved.publishedAt) / 86400000) > 30]);
      // Playing one keeps it too.
      await page(`window.__rsstube.focus(document.querySelector('.older .video'))`);
      const played = await page(`document.activeElement.dataset.key`);
      await key('Enter');
      await until('the player', `window.__rsstube.player.isOpen()`, 20);
      await wait(2500);
      say('plays', (await page(`window.__rsstube.player.snapshot()`)).videoID === played);
      await page(`void window.__rsstube.player.close()`);
      await wait(1500);
      say('kept after playing', [(await inLibrary()) === before + 2, (await olderTiles()) === first - 2, (await focused()) === played]);
      // The page after.
      await page(`window.__rsstube.focus(document.querySelector('[data-key="older"]'))`);
      await key('Enter');
      await until('more', `document.querySelectorAll('.older .video').length > ${first}`, 40);
      await wait(700);
      say('more older videos', (await olderTiles()) + ' / none saved: ' + ((await inLibrary()) === before + 2));
      // Another list forgets them; Unwatched has no such button.
      await library.setFilter({ show: 'unwatched' });
      await wait(900);
      say('not in Unwatched', await page(`!document.querySelector('[data-key="older"]')`));
      await library.setFilter({ show: 'unwatched', scope: null, layout: 'shelves', grouping: 'channel' });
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
