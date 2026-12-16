// The server's own pages: setting it up, signing in, and then the library itself,
// in a browser: the lists, the player, Channels, Profiles, and Settings (devices,
// users, the library file). The TV app is the same library on a television; this is it on a computer
// or a phone. Every rule stays in the server: the page asks the same calls as the TV.

import { h, t, plural, ask, icon, mark, library, say, whenSignedOut } from './base.js';
import { toast } from './dialogs.js';
import * as browse from './browse.js';
import * as player from './player.js';
import * as account from './account.js';
import * as channels from './channels.js';
import * as profiles from './profiles.js';
import * as add from './add.js';
import * as gate from './gate.js';
import * as updates from './updates.js';
import * as media from './media.js';

const app = document.getElementById('app');
// The TV refreshes when the last refresh is older than this; so does a browser.
const REFRESH_AFTER = 15 * 60 * 1000;

let shell = null;     // {side, content, status} while signed in
let listening = 0;    // which run of the change notices is the current one
let refreshing = false;
let lastPage = null;  // which page was drawn last, so a redraw keeps its scroll

const browserName = () => {
  const agent = navigator.userAgent;
  const browser = /Firefox/.test(agent) ? 'Firefox' : /Edg\//.test(agent) ? 'Edge' : /Chrome/.test(agent) ? 'Chrome' : /Safari/.test(agent) ? 'Safari' : 'Browser';
  const system = /iPhone/.test(agent) ? 'iPhone' : /iPad/.test(agent) ? 'iPad' : /Android/.test(agent) ? 'Android' : /Mac/.test(agent) ? 'Mac' : /Windows/.test(agent) ? 'Windows' : /Linux/.test(agent) ? 'Linux' : '';
  return system ? `${browser} on ${system}` : browser;
};

// ---- Before anyone is signed in: a narrow page of its own

function narrow(...children) {
  stop();
  if (player.isOpen()) player.close({ quietly: true });
  shell = null;
  updates.forget();
  app.className = 'narrow';
  app.replaceChildren(...children);
}

function setupPage() {
  narrow(h('h1.titled', mark(), t('Set up RSSTube Server')),
    h('section', h('p', t('Make the first user. This one is the admin: it makes the other users and can remove them.')),
      account.form([{ name: 'name', label: t('Name'), autocomplete: 'username' }, { name: 'password', label: t('Password'), type: 'password', autocomplete: 'new-password' }],
        t('Create Admin'), (values) => ask('POST', '/api/setup', { ...values, device: browserName(), cookie: true }), () => start())));
}

function signInPage() {
  narrow(h('h1.titled', mark(), 'RSSTube Server'),
    h('section', account.form([{ name: 'name', label: t('Name'), autocomplete: 'username' }, { name: 'password', label: t('Password'), type: 'password', autocomplete: 'current-password' }],
      t('Sign In'), (values) => ask('POST', '/api/sign-in', { ...values, device: browserName(), cookie: true }), () => start())));
}

// Signed out by the server (removed from another device, a password changed).
whenSignedOut(() => { if (shell) toast(t('Signed out.')); signInPage(); });

// ---- Signed in: the side menu and, beside it, the library or Settings

// The pages beside the side menu other than the library, by what follows the #.
// Each is a parent's in a kid profile, as Settings is on the TV.
const PAGES = {
  settings: (content) => account.draw(content, { place: address().split('/')[1], said: null, again: (next) => route(next), signOut, redrawSide: () => browse.render(false) }),
  channels: (content) => channels.draw(content, { show: browse.choose }),
  profiles: (content) => profiles.draw(content),
  activity: (content) => media.draw(content)
};
// Settings has places of its own: #settings/devices.
const address = () => (/^#link=/.test(location.hash) ? 'settings/devices' : location.hash.slice(1));
const page = () => { const name = address().split('/')[0]; return PAGES[name] ? name : null; };

async function openPage(name) {
  if (!(await gate.requireParent())) return;
  closeDrawer();
  if (location.hash === '#' + name) route(); else location.hash = name;
}

function openShell() {
  app.className = 'shell';
  const side = h('nav.side', { 'aria-label': t('Library') });
  const content = h('main.content');
  const status = h('div.status', { role: 'status' });
  const scrim = h('div.scrim', { onclick: () => closeDrawer() });
  // On a phone the side menu is a drawer behind this button.
  const bar = h('header.bar', h('button.round', { type: 'button', 'aria-label': t('Menu'), onclick: () => app.classList.toggle('drawer') }, icon('menu')), h('span.brand', mark(), 'RSSTube'));
  app.replaceChildren(bar, side, scrim, content, status);
  shell = { side, content, status };
  browse.setup({
    side, content, page, closeDrawer, refresh, openPage,
    showLibrary: () => { history.pushState(null, '', location.pathname); route(); },
    lockChanged: () => route(),
    play: (videoID, source, fromStart) => play(videoID, source, fromStart)
  });
  add.setup({ show: browse.choose });
}

function closeDrawer() { app.classList.remove('drawer'); }

async function play(videoID, source, fromStart = false) {
  const state = browse.currentState();
  await player.open(videoID, source, { fromStart, state, addToPlaylist: add.addToPlaylist, onClose: () => browse.render() });
}

// What the address after # says to show.
async function route(said = null) {
  if (!shell) return;
  const name = page();
  if (name) {
    await browse.render(false);
    // A page is a parent's in a kid profile: checked once the profile is known, so
    // an address typed with #settings doesn't skip it.
    const state = browse.currentState();
    if (!state || (state.profile.isKid && !gate.isUnlocked())) { history.replaceState(null, '', location.pathname); await browse.render(true); return; }
    if (name === 'settings') await account.draw(shell.content, { place: address().split('/')[1], said, again: (next) => route(next), signOut, redrawSide: () => browse.render(false) });
    else await PAGES[name](shell.content);
    if (address() !== lastPage) shell.content.scrollTop = 0;
    lastPage = address();
  } else {
    lastPage = null;
    await browse.render(true);
  }
}

async function signOut() {
  await ask('POST', '/api/sign-out', {});
  shell = null;
  signInPage();
}

// ---- Changes made anywhere (the TV, a phone, this page) redraw what's shown

// Asks the server what changed, holding the question open until something does.
async function listen() {
  const run = ++listening;
  let cursor = null;
  let redraw = null;
  while (run === listening) {
    const answer = await ask('GET', '/api/events' + (cursor === null ? '' : `?after=${cursor}`));
    if (run !== listening) return;
    if (!answer || answer.error) {
      if (answer && answer.error === 'signIn') return;
      await new Promise((resolve) => setTimeout(resolve, 5000));
      continue;
    }
    // A server that restarted forgot what it said: everything is drawn again.
    const missed = answer.reset && cursor !== null;
    cursor = answer.cursor;
    let changed = missed;
    for (const notice of answer.notices || []) {
      if (notice.name === 'refresh') shell.status.textContent = t('Refreshing… {done} of {total}', notice.detail);
      // The place in a video changes every few seconds while one plays.
      else if (notice.name === 'changed' && !(notice.detail === 'progress' && player.isOpen())) changed = true;
    }
    if (!changed) continue;
    // A burst of changes (a refresh) is one redraw. Channels and Profiles are drawn
    // again too; Settings, which has forms half filled in, and the player stay put.
    clearTimeout(redraw);
    redraw = setTimeout(() => {
      if (run !== listening || !shell) return;
      const name = page();
      if (name && name !== 'settings') route(); else browse.render(!name);
    }, 150);
  }
}

function stop() { listening++; }

// Reads the channels' feeds. Asked for by hand it says how it went; by itself it
// only speaks up when there is something new.
async function refresh(byHand) {
  if (refreshing || !shell) return;
  refreshing = true;
  const status = shell.status;
  status.textContent = t('Refreshing…');
  status.classList.add('shown');
  try {
    const result = await library('refresh', {});
    if (!result || result.error) { if (byHand && result && result.error !== 'signIn') toast(say(result)); }
    else if (result.offline) { if (byHand) toast(say({ error: 'offline' })); }
    else if (result.added) toast(plural(result.added, '{n} new video.', '{n} new videos.'));
    else if (byHand) toast(result.failed ? plural(result.failed, 'Nothing new. {n} channel didn\'t answer.', 'Nothing new. {n} channels didn\'t answer.') : t('Nothing new.'));
  } finally {
    refreshing = false;
    status.classList.remove('shown');
  }
}

async function refreshIfStale() {
  if (!shell || player.isOpen() || refreshing || document.hidden) return;
  const state = await library('state');
  if (state && !state.error && state.hasChannels && Date.now() - (state.device.lastRefreshAt || 0) > REFRESH_AFTER) refresh(false);
}

// ---- Starting

async function start() {
  const status = await ask('GET', '/api/status');
  if (status.error) { narrow(h('h1.titled', mark(), 'RSSTube Server'), h('section', h('p.message.bad', t('The server isn\'t answering. Reload in a moment.')))); return; }
  if (status.needsSetup) { setupPage(); return; }
  const me = await ask('GET', '/api/me');
  if (me.error) { signInPage(); return; }
  openShell();
  await route();
  listen();
  refreshIfStale();
  // For an admin: whether a newer server is out. Asked once the page is up, since
  // the server may have to ask GitHub first.
  if (me.user.isAdmin) updates.load().then(() => { if (shell && updates.toTell()) browse.render(false); });
}

// A QR code scanned while the page is open only changes what follows the #.
window.addEventListener('hashchange', () => { if (shell) route(); else if (/^#link=/.test(location.hash)) start(); });
setInterval(refreshIfStale, 5 * 60 * 1000);

start();
