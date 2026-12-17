// Where the interface starts: it puts the main screen up, connects it to the
// library's change notices, and owns the actions every screen shares.

import { h, button, t, plural, library, app, debug, loadFolderIcons } from './base.js';
import { pushLayer, popLayer, focus, returnFocusTo } from './nav.js';
import { confirm, toast, problem } from './dialogs.js';
import * as list from './list.js';
import * as player from './player.js';
import * as gate from './gate.js';
import { addFromYouTube, addToPlaylist, moveToFolder } from './add.js';
import { openSettings, switchProfile } from './settings.js';
import { addFromPhone } from './phone.js';
import * as updates from './updates.js';

const REFRESH_AFTER = 15 * 60 * 1000;
let view;
let renderTimer = null;
let refreshing = false;

const actions = {
  async play(videoID, source, fromStart = false) {
    const state = await library('state');
    await player.open(videoID, source, { fromStart, state, addToPlaylist,
      // Next and Previous bring the playing video to the middle of the list under
      // the player, and closing the player comes back to that video.
      onMove: async (playing, layer) => { const tile = await view.reveal(playing, true); if (tile && player.isOpen()) returnFocusTo(layer, tile); },
      // The list is drawn again, and moves only when the playing video isn't in clear view.
      onClose: async (playing) => { await view.render(); await view.reveal(playing, false); } });
  },
  add: () => addFromYouTube(),
  phone: () => addFromPhone(),
  settings: () => openSettings((videoID) => actions.play(videoID, null)),
  profiles: () => switchProfile(),
  addToPlaylist,
  moveToFolder,
  refresh: () => refresh(true),
  async quit() {
    if (await confirm({ title: t('Quit RSSTube?'), ok: t('Quit') })) app('quit');
  }
};

// Reads the channels' feeds. Asked for by hand it says how it went; by itself it
// only speaks up when there is something new.
async function refresh(byHand) {
  if (refreshing) return;
  refreshing = true;
  const status = document.getElementById('status');
  status.textContent = t('Refreshing…');
  status.classList.add('shown');
  try {
    const result = await library('refresh');
    if (result.offline) { if (byHand) toast(problem('offline')); }
    else if (result.added) toast(plural(result.added, '{n} new video.', '{n} new videos.'));
    else if (byHand) toast(result.failed ? plural(result.failed, 'Nothing new. {n} channel didn\'t answer.', 'Nothing new. {n} channels didn\'t answer.') : t('Nothing new.'));
  } finally {
    refreshing = false;
    status.classList.remove('shown');
  }
}

async function refreshIfStale() {
  if (player.isOpen() || refreshing) return;
  const state = await library('state');
  if (state.hasChannels && Date.now() - (state.device.lastRefreshAt || 0) > REFRESH_AFTER) refresh(false);
}

// The first run: a few channels to follow, so there is something to watch before
// anyone has to type a link with a controller.
async function onboarding() {
  const suggestions = await library('starterChannels');
  const picked = new Set();
  await new Promise((resolve) => {
    const grid = h('div.starter-grid');
    const finish = async (add) => {
      popLayer(layer);
      root.remove();
      if (add && picked.size) {
        toast(t('Getting your first videos…'));
        await library('addStarterChannels', suggestions.filter((channel) => picked.has(channel.channelID)));
      } else {
        await library('setDevice', { onboarded: true });
      }
      resolve();
    };
    for (const channel of suggestions) {
      const tile = button('starter', { dataset: { scroll: 'nearest' }, onclick() {
        if (picked.has(channel.channelID)) picked.delete(channel.channelID); else picked.add(channel.channelID);
        tile.classList.toggle('picked', picked.has(channel.channelID));
        go.textContent = picked.size ? t('Follow {n} and Start', { n: picked.size }) : t('Pick a Few Channels');
      } }, h('strong', channel.name), h('small', t(channel.topic)));
      grid.appendChild(tile);
    }
    const go = button('pill.primary', { onclick: () => (picked.size ? finish(true) : toast(t('Pick at least one, or skip.'))) }, t('Pick a Few Channels'));
    const root = h('div.page.onboarding',
      h('header', h('h1', t('YouTube without the algorithm')),
        h('p', t('Follow the channels you like and see every video they post, newest first. No recommendations, no ads, no account.'))),
      h('h3.row-heading', t('Start with a few, or add your own later')), grid,
      h('div.buttons', { dataset: { row: '' } }, go, button('pill', { onclick: () => finish(false) }, t('Skip'))));
    document.getElementById('overlays').appendChild(root);
    const layer = pushLayer({ root, onBack: () => finish(false), initial: () => grid.querySelector('[data-f]') });
  });
}

async function start() {
  await loadFolderIcons();
  view = list.mount(actions);
  // A newer RSSTube shows in the side menu; while a video plays, it waits.
  await updates.start(() => { if (player.isOpen()) view.markDirty(); else view.render(); });
  await view.render();

  // Any change to the library redraws the list, a little later so a burst of
  // changes (a refresh) is one redraw. While the player is up, the list waits.
  window.host.onLibrary((name, detail) => {
    if (name === 'refresh') {
      document.getElementById('status').textContent = t('Refreshing… {done} of {total}', detail);
      return;
    }
    if (detail === 'progress' || player.isOpen()) { view.markDirty(); return; }
    clearTimeout(renderTimer);
    renderTimer = setTimeout(() => view.render(), 120);
  });

  const state = await library('state');
  if (!state.device.onboarded && !state.hasChannels && !debug['skip-onboarding']) await onboarding();
  await view.render();
  focus(document.querySelector('.content .video, .content .empty [data-f]'));
  refreshIfStale();
  setInterval(refreshIfStale, 5 * 60 * 1000);
}

// For the checks in scripts/: a way to look at and drive the app from outside.
window.__rsstube = { player, library, gate, actions, focus, updates, render: () => view.render() };

start();
