// The main screen: the side menu and, beside it, the one list of videos.
//
// On the phone the lists (Unwatched, Watch Later, History, All Videos, each
// playlist) live in a drop-down. On a TV they are the top layer of the side menu:
// always on screen, one press away.

import { h, button, icon, t, clock, length, ago, library, app, thumbnail, avatar } from './base.js';
import { pushLayer, focus, topLayer } from './nav.js';
import { menu, confirm, prompt, toast, alert } from './dialogs.js';
import * as gate from './gate.js';
import * as updates from './updates.js';

const SHOWS = [
  { id: 'unwatched', label: 'Unwatched', icon: 'inbox' },
  { id: 'watchLater', label: 'Watch Later', icon: 'bookmark' },
  { id: 'history', label: 'History', icon: 'clock' },
  { id: 'all', label: 'All Videos', icon: 'stack' }
];
const GROUPINGS = { channel: 'Channel', none: 'None', folder: 'Folder' };
const LAYOUTS = { shelves: 'Shelves', grid: 'Grid', list: 'List' };
const SORTS = { newest: 'Newest First', oldest: 'Oldest First' };
// A shelf shows this many videos, then a tile that opens the whole channel.
const SHELF_LIMIT = 18;
const PAGE = 120;

let root, side, content, layer;
let state, sidebar, current;
let search = '';
let searchAll = false;
let shown = PAGE;
let editing = false;
let dirty = false;
let actions = {};

export function mount(appActions) {
  actions = appActions;
  side = h('nav.side', { dataset: { zone: 'side', row: '' } });
  content = h('main.content', { dataset: { zone: 'content' } });
  root = h('div.main', side, content);
  document.getElementById('app').appendChild(root);
  layer = pushLayer({ root, onAction, onBack, initial: () => content.querySelector('.video, .empty [data-f]') || content.querySelector('[data-f]') || side.querySelector('.side-item.selected') || side.querySelector('[data-f]') });
  return { render, isTop: () => topLayer() === layer, markDirty: () => { dirty = true; }, isDirty: () => dirty };
}

function onBack() {
  if (editing) { editing = false; render(); return; }
  if (search) { search = ''; searchAll = false; render(); return; }
  const active = document.activeElement;
  // Back from the videos goes to the side menu; from there it asks before leaving.
  if (active && content.contains(active)) { focus(side.querySelector('.side-item.selected') || side.querySelector('[data-f]')); return; }
  actions.quit();
}

function onAction(action) {
  // The side menu is a ring: Up from the top lands on Settings, Add and Refresh,
  // which would otherwise be a walk past every playlist and folder.
  if ((action === 'up' || action === 'down') && side.contains(document.activeElement)) {
    const items = [...side.querySelectorAll('[data-f]')];
    const edge = action === 'up' ? items[0] : items[items.length - 1];
    if (document.activeElement === edge) { focus(action === 'up' ? items[items.length - 1] : items[0]); return true; }
  }
  const tile = document.activeElement && document.activeElement.closest('.video');
  if (action === 'search') { startSearch(); return true; }
  if (action === 'play' && sidebar) { return false; }
  if (!tile) return false;
  const video = videoOf(tile);
  if (!video) return false;
  if (action === 'menu') { videoMenu(video); return true; }
  // X: the quickest thing to do to a video in a list.
  if (action === 'alt' && !isMusic()) { library('setWatched', [video.videoID], !video.isWatched); return true; }
  if (editing && (action === 'previous' || action === 'next')) { library('moveItem', current.playlist.id, video.videoID, action === 'previous' ? 'up' : 'down'); return true; }
  return false;
}

const isMusic = () => !!(current && current.playlist && current.playlist.kind === 'music');
const videoOf = (tile) => current.sections.flatMap((section) => section.videos).find((video) => video.videoID === tile.dataset.key) || null;

// ---- Drawing

export async function render() {
  dirty = false;
  const keep = remember();
  [state, sidebar, current] = await Promise.all([library('state'), library('sidebar'), library('list', { search, searchAll })]);
  gate.setState(state, () => render());
  drawSide();
  drawContent();
  restore(keep);
}

// Where the focus was, so a redraw (a refresh finished, a video got watched) puts
// it back on the same thing, or on its neighbour when that thing is gone.
function remember() {
  const active = document.activeElement;
  if (!active || !root.contains(active)) return null;
  const zone = active.closest('[data-zone]');
  // Its place among its own kind: a video that's gone hands over to the next video,
  // never to a button that happens to come first.
  const kind = active.classList.contains('video') ? '.video' : '[data-key]:not(.video)';
  return { zone: zone.dataset.zone, key: active.dataset.key || null, kind, index: [...zone.querySelectorAll(kind)].indexOf(active) };
}

function restore(keep) {
  if (topLayer() !== layer) return;
  if (!keep) { if (!root.contains(document.activeElement)) focus(layer.initial()); return; }
  const zone = keep.zone === 'side' ? side : content;
  const keyed = [...zone.querySelectorAll(keep.kind)];
  const target = (keep.key && [...zone.querySelectorAll('[data-key]')].find((element) => element.dataset.key === keep.key))
    || keyed[Math.min(Math.max(keep.index, 0), keyed.length - 1)] || zone.querySelector('.video, .empty [data-f]') || zone.querySelector('[data-f]')
    || side.querySelector('.side-item.selected') || side.querySelector('[data-f]');
  if (target) target.focus({ preventScroll: true });
}

function sideItem(key, label, iconName, { selected = false, count = null, onSelect, leading = null }) {
  return button('side-item' + (selected ? '.selected' : ''), { dataset: { key, scroll: 'nearest' }, onclick: onSelect },
    leading || icon(iconName), h('span.label', label), count ? h('span.count', String(count)) : null);
}

function drawSide() {
  const filter = sidebar.filter;
  const profile = state.profile;
  const options = profile.listOptions;
  const items = [];
  items.push(sideItem('profile', profile.name || t('My Profile'), 'user', {
    leading: avatar(profile.name || 'R', profile.id), onSelect: actions.profiles
  }));
  if (profile.showsSearch) items.push(sideItem('search', search ? t('Search: {text}', { text: search }) : t('Search'), 'search', { selected: !!search, onSelect: startSearch }));

  items.push(h('div.side-heading', t('Lists')));
  for (const show of SHOWS) {
    // A kid profile only has the lists a parent allowed.
    if (options && !options.show.includes(show.id)) continue;
    items.push(sideItem('show:' + show.id, t(show.label), show.icon, {
      selected: !search && !filter.playlistID && !filter.scope && filter.show === show.id,
      count: show.id === 'unwatched' ? sidebar.counts.unwatched : show.id === 'watchLater' ? sidebar.counts.watchLater : null,
      onSelect: () => choose({ show: show.id, playlistID: null, scope: null })
    }));
  }
  if (sidebar.playlists.length) {
    items.push(h('div.side-heading', t('Playlists')));
    for (const playlist of sidebar.playlists) {
      items.push(sideItem('playlist:' + playlist.id, playlist.name, playlist.kind === 'music' ? 'music' : 'playlist', {
        selected: !search && filter.playlistID === playlist.id, count: playlist.count,
        onSelect: () => choose({ playlistID: playlist.id })
      }));
    }
  }
  if (sidebar.folders.length) {
    items.push(h('div.side-heading', t('Folders')));
    for (const folder of sidebar.folders) {
      items.push(sideItem('folder:' + folder, folder, 'folder', {
        selected: !search && !filter.playlistID && filter.scope && filter.scope.type === 'folder' && filter.scope.value === folder,
        onSelect: () => choose({ playlistID: null, scope: { type: 'folder', value: folder } })
      }));
    }
  }
  items.push(h('div.side-spacer'));
  // A newer RSSTube: one quiet line, never in a kid profile.
  const news = updates.toTell(profile);
  if (news) items.push(sideItem('update', news.label, 'download', { count: news.count, onSelect: () => updates.openUpdate() }));
  items.push(sideItem('add', t('Add from YouTube'), 'plus', { onSelect: actions.add }));
  items.push(sideItem('phone', t('Add from Phone'), 'phone', { onSelect: actions.phone }));
  items.push(sideItem('refresh', t('Refresh'), 'refresh', { onSelect: actions.refresh }));
  items.push(sideItem('settings', t('Settings'), 'gear', { onSelect: actions.settings }));
  if (profile.isKid) {
    // One button says for every gated control whether it's locked. Unlocked, it's
    // filled, so nobody hands the controller back without seeing it.
    items.push(sideItem('lock', gate.isUnlocked() ? t('Unlocked: Lock Now') : t('Locked'), gate.isUnlocked() ? 'unlock' : 'lock', {
      selected: gate.isUnlocked(), onSelect: () => (gate.isUnlocked() ? gate.lock() : gate.requireParent())
    }));
  }
  side.replaceChildren(h('div.brand', h('img.mark', { src: 'icon.png', alt: '' }), 'RSSTube'), ...items);
}

function choose(patch) {
  search = ''; searchAll = false; shown = PAGE; editing = false;
  library('setFilter', patch).then(async () => {
    await render();
    content.scrollTop = 0;
    // A followed playlist is read again when it's opened, at most every 10 minutes.
    if (patch.playlistID) library('refreshPlaylist', patch.playlistID, 10 * 60 * 1000);
  });
}

function title() {
  const filter = current.filter;
  if (search) return t('Search');
  if (current.playlist) return current.playlist.name;
  const show = t(SHOWS.find((item) => item.id === filter.show).label);
  return current.scopeTitle ? `${current.scopeTitle} · ${show}` : show;
}

function subtitle() {
  if (search) return current.total ? t('{n} videos for “{text}”', { n: current.total, text: search }) : t('Nothing found for “{text}”', { text: search });
  if (current.playlist) {
    const playlist = current.playlist;
    const count = playlist.kind === 'music' ? (playlist.count === 1 ? t('1 song') : t('{n} songs', { n: playlist.count }))
      : (playlist.count === 1 ? t('1 video') : t('{n} videos', { n: playlist.count }));
    return playlist.duration ? `${count} · ${length(playlist.duration)}` : count;
  }
  return current.total === 1 ? t('1 video') : t('{n} videos', { n: current.total });
}

function drawContent() {
  const filter = current.filter;
  const head = h('header.content-head', h('div.titles', h('h1', title()), h('p', subtitle())));
  const tools = h('div.tools', { dataset: { row: '' } });
  const options = state.profile.listOptions;
  const plain = ['history', 'watchLater'].includes(filter.show);

  if (search) {
    if (filter.playlistID) {
      tools.append(chip(t('This Playlist'), null, () => { searchAll = false; render(); }, !searchAll),
        chip(t('All Videos'), null, () => { searchAll = true; render(); }, searchAll));
    }
    tools.append(chip(t('Clear Search'), 'close', () => { search = ''; searchAll = false; render(); }));
  } else if (current.playlist) {
    drawPlaylistTools(tools, current.playlist);
  } else {
    if (filter.scope) tools.append(chip(t('Show All Channels'), 'close', () => choose({ scope: null })));
    const pick = (section, labels, key) => {
      const allowed = Object.keys(labels).filter((value) => !options || options[section].includes(value));
      // A kid's section with one option left has nothing to choose.
      if (allowed.length < 2) return;
      tools.append(chip(`${t(labels[filter[key]])}`, key === 'grouping' ? 'folder' : key === 'layout' ? 'tv' : 'down', async () => {
        const value = await menu({ title: t({ grouping: 'Group By', layout: 'Layout', sort: 'Sort' }[key]),
          items: allowed.map((option) => ({ label: t(labels[option]), value: option, checked: filter[key] === option })), selected: filter[key] });
        if (value) { await library('setFilter', { [key]: value }); render(); }
      }));
    };
    if (!plain) pick('grouping', GROUPINGS, 'grouping');
    pick('layout', LAYOUTS, 'layout');
    if (!plain) pick('sort', SORTS, 'sort');
    if (filter.show === 'unwatched' && current.total && gate.allowsChanges()) {
      tools.append(chip(t('Mark All as Watched'), 'checkCircle', async () => {
        const where = current.scopeTitle || t('every channel');
        if (await confirm({ title: t('Mark All as Watched?'), message: t('{n} videos in {where}.', { n: current.total, where }), ok: t('Mark as Watched') })) {
          await library('markAllWatched', filter.scope);
        }
      }));
    }
    if (filter.show === 'history' && current.total && !gate.isKid()) {
      tools.append(chip(t('Clear History'), 'trash', async () => {
        if (await confirm({ title: t('Clear History?'), message: t('Watched marks and resume positions stay.'), ok: t('Clear History'), danger: true })) await library('clearHistory');
      }));
    }
  }
  head.appendChild(tools);

  const body = h('div.sections');
  const layout = current.playlist || search ? (filter.layout === 'shelves' ? 'grid' : filter.layout) : filter.layout;
  let budget = shown;
  for (const section of current.sections) {
    if (budget <= 0) break;
    const element = h('section.section');
    if (section.title || section.channelID || section.folder !== undefined && section.folder !== null) {
      element.appendChild(h('h2.section-title',
        section.channelID ? avatar(section.title, section.channelID, section.avatarURL) : icon('folder'),
        section.title || t('No Folder'), h('span.count', String(section.videos.length))));
    }
    const isShelf = layout === 'shelves';
    const limit = isShelf ? SHELF_LIMIT : budget;
    const row = h('div.' + (isShelf ? 'shelf' : layout === 'list' ? 'rows' : 'grid'), isShelf ? { dataset: { row: '' } } : {});
    section.videos.slice(0, limit).forEach((video, index) => row.appendChild(layout === 'list' ? videoRow(video, index) : videoTile(video)));
    if (isShelf && section.videos.length > limit) {
      row.appendChild(button('video.more', { dataset: { key: 'more:' + section.key },
        onclick: () => choose(section.channelID ? { scope: { type: 'channel', value: section.channelID }, grouping: 'none' } : { scope: { type: 'folder', value: section.folder }, grouping: 'channel' }) },
      h('span', t('Show All {n}', { n: section.videos.length })), icon('chevron')));
    }
    if (!isShelf) budget -= Math.min(section.videos.length, limit);
    element.appendChild(row);
    body.appendChild(element);
  }
  if (budget <= 0 && current.total > shown) {
    body.appendChild(button('pill.more-button', { dataset: { key: 'more' }, onclick() { shown += PAGE; render(); } }, t('Show More')));
  }
  if (!current.sections.length) body.appendChild(emptyState());
  content.replaceChildren(head, body, hints());
}

function chip(label, iconName, onSelect, isOn = false) {
  return button('chip' + (isOn ? '.on' : ''), { dataset: { key: 'chip:' + label, scroll: 'nearest' }, onclick: onSelect }, iconName ? icon(iconName) : null, label);
}

function drawPlaylistTools(tools, playlist) {
  if (editing) {
    tools.append(chip(t('Done'), 'check', () => { editing = false; render(); }, true));
    return;
  }
  if (playlist.count) {
    tools.append(chip(t('Play'), 'play', () => {
      const videos = current.sections[0].videos;
      // In order, Play starts at the top; shuffled, at a random video.
      const start = playlist.shuffles ? videos[Math.floor(Math.random() * videos.length)] : videos[0];
      actions.play(start.videoID, { playlistID: playlist.id });
    }, true));
    tools.append(chip(playlist.shuffles ? t('Shuffled') : t('In Order'), 'shuffle', () => library('setPlaylistSettings', playlist.id, { shuffles: !playlist.shuffles }), playlist.shuffles));
    const next = { off: 'all', all: 'one', one: 'off' }[playlist.repeatMode];
    tools.append(chip({ off: t('Repeat Off'), all: t('Repeat All'), one: t('Repeat One') }[playlist.repeatMode], 'repeat',
      () => library('setPlaylistSettings', playlist.id, { repeatMode: next }), playlist.repeatMode !== 'off'));
  }
  // The rest is the parent's in a kid profile: it opens only unlocked.
  tools.append(chip(t('More'), 'more', async () => { if (await gate.requireParent()) playlistMenu(playlist); }));
}

async function playlistMenu(playlist) {
  const choice = await menu({ title: playlist.name, items: [
    !gate.isKid() && playlist.count ? { label: t('Share Playlist'), value: 'share', icon: 'link', detail: t('Copies a link another RSSTube can add') } : null,
    playlist.count > 1 ? { label: t('Edit Order'), value: 'order', icon: 'up' } : null,
    { label: t('Rename'), value: 'rename', icon: 'text' },
    { label: t('Plays As'), value: 'kind', icon: playlist.kind === 'music' ? 'music' : 'playlist', detail: playlist.kind === 'music' ? t('Music') : t('Videos') },
    { label: t('Delete Playlist'), value: 'delete', icon: 'trash', danger: true }
  ] });
  if (choice === 'share') {
    const result = await library('shareLink', playlist.id);
    if (!result) return;
    await app('copy', result.link);
    alert(t('Link Copied'), result.count < result.total
      ? t('The link carries the first {n} of {total} videos. Paste it into Add from YouTube in any RSSTube, on a phone too.', { n: result.count, total: result.total })
      : t('Paste it into Add from YouTube in any RSSTube, on a phone too.'));
  } else if (choice === 'order') {
    editing = true;
    await render();
    toast(t('Move a video with LB and RB, or open its options.'));
  } else if (choice === 'rename') {
    await prompt({ title: t('Rename Playlist'), value: playlist.name, check: async (value) => nameProblem(await library('renamePlaylist', playlist.id, value)) });
  } else if (choice === 'kind') {
    const kind = await pickKind(playlist.kind);
    if (kind) library('setPlaylistSettings', playlist.id, { kind });
  } else if (choice === 'delete') {
    if (await confirm({ title: t('Delete “{name}”?', { name: playlist.name }), message: t('Its videos stay in your library.'), ok: t('Delete Playlist'), danger: true })) {
      await library('deletePlaylist', playlist.id);
    }
  }
}

export const nameProblem = (result) => (!result.error ? null
  : result.error === 'empty' ? t('Type a name.') : t('There\'s already one with this name.'));

export function pickKind(selected = 'videos') {
  return menu({ title: t('Plays As'), message: t('Music plays every video from the start and keeps no watched state or history.'), selected,
    items: [{ label: t('Videos'), value: 'videos', icon: 'playlist', checked: selected === 'videos' }, { label: t('Music'), value: 'music', icon: 'music', checked: selected === 'music' }] });
}

function badges(video) {
  const music = isMusic();
  return [
    video.duration ? h('span.duration', clock(video.duration)) : null,
    // A resume position shows as a bar along the bottom of the picture.
    !music && video.position > 0 && video.duration ? h('span.progress', h('i', { style: `width:${Math.min(100, video.position / video.duration * 100)}%` })) : null,
    !music && video.isWatched ? h('span.watched', icon('check')) : null,
    video.watchLater ? h('span.later', icon('bookmark', true)) : null
  ];
}

function meta(video) {
  const parts = [];
  if (!(current.filter.grouping === 'channel' && !current.playlist && !search && !['history', 'watchLater'].includes(current.filter.show)) || current.filter.scope) parts.push(video.channelTitle);
  if (current.filter.show === 'history' && !current.playlist && !search) parts.push(ago(video.lastPlayedAt));
  else if (video.publishedAt && !isMusic()) parts.push(ago(video.publishedAt));
  if (video.isMembersOnly) parts.push(t('Members only'));
  return parts.filter(Boolean).join(' · ');
}

function videoTile(video) {
  const fresh = !isMusic() && !video.isWatched;
  return button('video.tile' + (fresh ? '.fresh' : ''), { dataset: { key: video.videoID }, onclick: () => open(video) },
    h('span.thumb', thumbnail(video.videoID), badges(video)),
    h('span.title', video.title), h('span.meta', meta(video)));
}

function videoRow(video, index) {
  const fresh = !isMusic() && !video.isWatched;
  return button('video.line' + (fresh ? '.fresh' : ''), { dataset: { key: video.videoID, scroll: 'nearest' }, onclick: () => open(video) },
    editing ? h('span.position', String(index + 1)) : null,
    h('span.thumb', thumbnail(video.videoID), badges(video)),
    h('span.text', h('span.title', video.title), h('span.meta', meta(video))));
}

function emptyState() {
  const filter = current.filter;
  const box = h('div.empty');
  const say = (headline, text, label, onSelect) => {
    box.append(h('h2', headline), h('p', text));
    if (label) box.append(button('pill.primary', { dataset: { key: 'empty' }, onclick: onSelect }, label));
  };
  if (search) say(t('Nothing Found'), t('Search looks through titles and channel names.'), t('Clear Search'), () => { search = ''; render(); });
  else if (current.playlist) say(t('No Videos Yet'), t('Open a video\'s options and choose Add to Playlist.'));
  else if (!state.hasChannels) say(t('No Channels Yet'), t('Add a channel with any YouTube link, a name like @veritasium, or bring your channels from another reader.'), t('Add from YouTube'), actions.add);
  else if (filter.scope) say(t('Nothing Here'), t('Showing only {name}.', { name: current.scopeTitle }), t('Show All Channels'), () => choose({ scope: null }));
  else if (filter.show === 'unwatched') say(t('All Caught Up'), t('New videos from your channels appear here.'), t('Refresh'), actions.refresh);
  else if (filter.show === 'watchLater') say(t('Nothing Saved'), t('Open a video\'s options and choose Watch Later.'));
  else if (filter.show === 'history') say(t('No History Yet'), t('Videos you play appear here.'));
  else say(t('No Videos'), t('Refresh to look for new videos.'), t('Refresh'), actions.refresh);
  return box;
}

function hints() {
  const pairs = editing
    ? [['LB', t('Move Up')], ['RB', t('Move Down')], ['Y', t('Options')], ['B', t('Done')]]
    : [['A', t('Play')], ['X', t('Watched')], ['Y', t('Options')], ['B', t('Menu')]];
  return h('footer.hints', pairs.map(([key, label]) => h('span', h('kbd', key), label)));
}

// ---- Acting on a video

// Opening a video from a playlist plays the rest after it, and so does Watch Later.
function open(video, fromStart = false) {
  const filter = current.filter;
  const source = current.playlist && !(search && searchAll) ? { playlistID: current.playlist.id }
    : (!search && filter.show === 'watchLater' && !filter.playlistID ? { watchLater: true } : null);
  actions.play(video.videoID, source, fromStart);
}

async function videoMenu(video) {
  const filter = current.filter;
  const playlist = current.playlist && !(search && searchAll) ? current.playlist : null;
  const music = !!playlist && playlist.kind === 'music';
  const canChange = gate.allowsChanges();
  const options = state.profile.listOptions;
  const allowsLater = !options || options.show.includes('watchLater');
  const items = [
    { label: video.position > 0 && !music ? t('Resume at {time}', { time: clock(video.position) }) : t('Play'), value: 'play', icon: 'play' },
    video.position > 0 && !music ? { label: t('Play from the Beginning'), value: 'restart', icon: 'restart' } : null,
    !music ? { label: video.isWatched ? t('Mark as Unwatched') : t('Mark as Watched'), value: 'watched', icon: 'checkCircle' } : null,
    allowsLater ? { label: video.watchLater ? t('Remove from Watch Later') : t('Watch Later'), value: 'later', icon: 'bookmark' } : null,
    canChange ? { label: t('Add to Playlist…'), value: 'playlist', icon: 'playlistAdd' } : null,
    playlist && canChange ? { heading: playlist.name } : null,
    playlist && canChange && !search ? { label: t('Move to Top'), value: 'top', icon: 'up' } : null,
    playlist && canChange && !search ? { label: t('Move to Bottom'), value: 'bottom', icon: 'down' } : null,
    playlist && canChange ? { label: t('Remove from Playlist'), value: 'remove', icon: 'trash', danger: true } : null,
    video.channelID && !playlist ? { heading: video.channelTitle } : null,
    video.channelID && !playlist && !(filter.scope && filter.scope.type === 'channel') ? { label: t('Show Only This Channel'), value: 'only', icon: 'eye' } : null,
    video.channelID && !playlist ? { label: t('Mark Channel as Watched'), value: 'channelWatched', icon: 'check' } : null,
    video.channelID && !playlist && canChange ? { label: t('Move to Folder…'), value: 'folder', icon: 'folder' } : null,
    filter.show === 'history' && !playlist && !search && !gate.isKid() ? { label: t('Remove from History'), value: 'forget', icon: 'trash', danger: true } : null,
    // Nothing that leads out of the app is ever offered to a kid, unlocked or not.
    !gate.isKid() ? { label: t('Copy Link'), value: 'copy', icon: 'link' } : null
  ];
  const choice = await menu({ title: video.title, message: video.channelTitle, items });
  if (choice === 'play') open(video);
  else if (choice === 'restart') open(video, true);
  else if (choice === 'watched') library('setWatched', [video.videoID], !video.isWatched);
  else if (choice === 'later') library('setWatchLater', video.videoID, !video.watchLater);
  else if (choice === 'playlist') actions.addToPlaylist(video.videoID);
  else if (choice === 'top' || choice === 'bottom') library('moveItem', playlist.id, video.videoID, choice);
  else if (choice === 'remove') {
    if (await confirm({ title: t('Remove from “{name}”?', { name: playlist.name }), message: video.title, ok: t('Remove'), danger: true })) library('removeItem', playlist.id, video.videoID);
  } else if (choice === 'only') choose({ scope: { type: 'channel', value: video.channelID }, playlistID: null });
  else if (choice === 'channelWatched') library('markAllWatched', { type: 'channel', value: video.channelID });
  else if (choice === 'folder') actions.moveToFolder(video.channelID);
  else if (choice === 'forget') library('removeFromHistory', video.videoID);
  else if (choice === 'copy') { await app('copy', `https://www.youtube.com/watch?v=${video.videoID}`); toast(t('Link copied.')); }
}

async function startSearch() {
  const text = await prompt({ title: current.filter.playlistID ? t('Search This Playlist') : t('Search'), value: search,
    placeholder: t('Title or channel'), ok: t('Search') });
  if (text === null) return;
  search = text.trim();
  searchAll = false;
  shown = PAGE;
  await render();
  focus(content.querySelector('.video') || content.querySelector('[data-f]'));
}

// Shows a playlist or a channel after something was added.
export function show(patch) { choose(patch); }
