// The main screen: the side menu and, beside it, the one list of videos.
//
// On the phone the lists (Unwatched, Watch Later, History, All Videos, each
// playlist) live in a drop-down. On a TV they are the top layer of the side menu:
// always on screen, one press away.

import { h, button, icon, t, plural, clock, length, ago, library, app, thumbnail, avatar, profileAvatar, hintBar, padName, folderIcon } from './base.js';
import { pushLayer, focus, topLayer, nearestIn, wrapTarget, onActivity, dispatch } from './nav.js';
import { menu, confirm, prompt, toast, alert, problem } from './dialogs.js';
import * as gate from './gate.js';
import * as downloads from './downloads.js';
import * as updates from './updates.js';

const SHOWS = [
  { id: 'unwatched', label: t('Unwatched'), icon: 'inbox' },
  { id: 'watchLater', label: t('Watch Later'), icon: 'bookmark' },
  { id: 'history', label: t('History'), icon: 'clock' },
  { id: 'all', label: t('All Videos'), icon: 'stack' }
];
const GROUPINGS = { channel: t('Channel'), none: t('None'), folder: t('Folder') };
const LAYOUTS = { shelves: t('Shelves'), grid: t('Grid'), list: t('List') };
const SORTS = { newest: t('Newest First'), oldest: t('Oldest First') };
const PER_GROUP = { 5: '5', 10: '10', 25: '25', all: t('All') };
// A shelf shows this many videos, then a tile that opens the whole channel.
const SHELF_LIMIT = 18;
const PAGE = 120;

let root, side, content, layer;
let state, sidebar, current;
let search = '';
let searchAll = false;
let shown = PAGE;
// How often Show More was pressed in each group. Never saved: another list or
// grouping, or folding the group, shows each group at its limit again.
let more = {};
// The video a Show More press brought in first, where the focus goes next.
let focusAfter = null;
let editing = false;
// A channel's older videos, read live from YouTube under the channel's own list and
// never saved until one is played or put in a list: {channelID, videos, next, asked,
// busy}. Null until the list is narrowed to a channel.
let older = null;
// All Playlists, in the content area beside the menu: {search, picking}, where
// `picking` is the playlists ticked to play as one (null while only looking), and
// `found` what the server answered. Null while a list shows.
let browsing = null;
let dirty = false;
let actions = {};

export function mount(appActions) {
  actions = appActions;
  side = h('nav.side', { dataset: { zone: 'side', row: '' } });
  content = h('main.content', { dataset: { zone: 'content' } });
  root = h('div.main', side, content);
  document.getElementById('app').appendChild(root);
  // The hints say what the buttons do where the focus is: a group's header has its
  // own. After every input, once it has moved the focus, and when a pointer does.
  const showHints = () => { const drawn = content.querySelector('.hints'); if (drawn && !browsing && topLayer() === layer) drawn.replaceWith(hints()); };
  onActivity(() => queueMicrotask(showHints));
  content.addEventListener('focusin', showHints);
  layer = pushLayer({ root, onAction, onBack, initial: () => content.querySelector('.video, .empty [data-f]') || content.querySelector('[data-f]') || side.querySelector('.side-item.selected') || side.querySelector('[data-f]') });
  return { render, reveal, isTop: () => topLayer() === layer, markDirty: () => { dirty = true; }, isDirty: () => dirty };
}

function onBack() {
  if (editing) { editing = false; render(); return; }
  if (browsing && browsing.picking) { browsing.picking = null; render(); return; }
  if (browsing && browsing.search) { browsing.search = ''; render(); return; }
  if (search) { search = ''; searchAll = false; render(); return; }
  const active = document.activeElement;
  // Back from the videos goes to the side menu; from there it asks before leaving.
  if (active && content.contains(active)) { focus(side.querySelector('.side-item.selected') || side.querySelector('[data-f]')); return; }
  actions.quit();
}

function onAction(action) {
  // The side menu is a ring: Up from Refresh and Settings at the top lands on Add at
  // the bottom, and Down from there comes back up.
  if ((action === 'up' || action === 'down') && side.contains(document.activeElement) && !nearestIn(side, document.activeElement, action)) {
    focus(wrapTarget(side, document.activeElement, action));
    return true;
  }
  const tile = document.activeElement && document.activeElement.closest('.video');
  if (action === 'search') { startSearch(); return true; }
  // X on a group's header folds the group away or opens it again.
  const head = document.activeElement && document.activeElement.closest('.group-head');
  if (head && action === 'alt') { foldGroup(head.dataset.group); return true; }
  if (action === 'play' && sidebar) { return false; }
  if (!tile) return false;
  const video = videoOf(tile);
  if (!video) return false;
  if (action === 'menu') { videoMenu(video); return true; }
  // X: the quickest thing to do to a video in a list.
  // An older video isn't in the library: there is nothing to mark.
  if (action === 'alt' && video.isOlder) return true;
  if (action === 'alt' && !isSong(video)) { library('setWatched', [video.videoID], !video.isWatched); return true; }
  if (editing && (action === 'previous' || action === 'next')) { library('moveItem', current.playlist.id, video.videoID, action === 'previous' ? 'up' : 'down'); return true; }
  return false;
}

// A playlist, or several shown as one (a mix): the list that reads like a playlist.
const listed = () => (current && (current.playlist || current.mix)) || null;
const isMusic = () => !!listed() && listed().kind === 'music';
// A song starts at 0:00 and has no watched mark. In a mix of both kinds each video
// says which it is; elsewhere the playlist decides for all of them.
const isSong = (video) => (typeof video.isSong === 'boolean' ? video.isSong : isMusic());
const olderOf = (tile) => (older && tile.closest('.older') ? older.videos.find((video) => video.videoID === tile.dataset.key) : null) || null;
const videoOf = (tile) => browsing ? null : olderOf(tile) || current.sections.flatMap((section) => section.videos).find((video) => video.videoID === tile.dataset.key) || null;

// ---- Drawing

export async function render() {
  dirty = false;
  const keep = remember();
  // The layout is a guess from the list before: when it changed, ask once more.
  const columns = gridColumns();
  [state, sidebar, current] = await Promise.all([library('state'), library('sidebar'), library('list', { search, searchAll, columns, more })]);
  if (gridColumns() !== columns) current = await library('list', { search, searchAll, columns: gridColumns(), more });
  gate.setState(state, () => render());
  if (browsing) browsing.found = await library('allPlaylists', browsing.search);
  // A playlist deleted elsewhere meanwhile is no longer ticked.
  if (browsing && browsing.picking) browsing.picking = new Set(sidebar.playlists.map((playlist) => playlist.id).filter((id) => browsing.picking.has(id)));
  drawSide();
  if (browsing) drawAllPlaylists(); else drawContent();
  restore(keep);
  if (focusAfter && topLayer() === layer) {
    const section = [...content.querySelectorAll('.section')].find((element) => element.dataset.group === focusAfter.group);
    const added = section && section.querySelectorAll('.video')[focusAfter.index];
    if (added) focus(added);
  }
  focusAfter = null;
}

// How many tiles a row of the grid holds on this screen, which decides where a
// group's limit ends (10 in three columns shows 12, so no row ends half empty).
// Measured on a grid of the real styles; one for the layouts that aren't a grid.
function gridColumns(layout = current ? current.filter.layout : null) {
  if (layout !== 'grid') return 1;
  const probe = h('div.grid', { style: 'visibility:hidden' });
  const holder = content.querySelector('.sections') || content;
  holder.appendChild(probe);
  const columns = getComputedStyle(probe).gridTemplateColumns.split(' ').filter(Boolean).length;
  probe.remove();
  return Math.max(1, columns);
}

// Brings the playing video's tile into view and answers it, or null when this list
// doesn't hold that video (it was opened from a search, or the list has changed).
// `always`: after a Next or Previous it goes to the middle wherever it was. Otherwise
// (the player closed) the list moves only when the tile isn't in clear view already:
// a list left a moment ago shouldn't shift under the person.
async function reveal(videoID, always) {
  if (!current) return null;
  const tileOf = () => [...content.querySelectorAll('.video')].find((element) => element.dataset.key === videoID) || null;
  let tile = tileOf();
  if (!tile) {
    // Past what is drawn so far: the list grows by whole pages until it holds it.
    const index = current.sections.flatMap((section) => section.videos).findIndex((video) => video.videoID === videoID);
    if (index < shown) return null;
    shown = (Math.floor(index / PAGE) + 1) * PAGE;
    await render();
    tile = tileOf();
    if (!tile) return null;
  }
  // At once, not gliding: a redraw on its way (the video just played is saved as the
  // player closes) would stop a glide where it had got to.
  if (always || !(await inClearView(tile))) tile.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
  // With the player gone the focus is the playing video's, wherever it was before.
  if (topLayer() === layer && document.activeElement !== tile) tile.focus({ preventScroll: true });
  return tile;
}

// Whether all of `tile` shows in the list, clear of the button hints over its bottom
// corner. The server decides (core::rules::reveal); the measuring is this screen's.
function inClearView(tile) {
  const area = content.getBoundingClientRect(), row = tile.getBoundingClientRect();
  // The hints are hidden while something is over the list: then nothing covers it.
  const hintBar = content.querySelector('.hints');
  const hints = hintBar ? hintBar.getBoundingClientRect() : null;
  const hintTop = hints && hints.height ? hints.top : area.bottom;
  const rowTop = row.top - area.top + content.scrollTop;
  return app('rowInClearView', rowTop, rowTop + row.height,
    { offset: content.scrollTop, height: content.clientHeight, coveredTop: 0, coveredBottom: Math.max(0, area.bottom - hintTop) });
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

// A round button with only an icon; its name shows while it has the focus.
function sideIcon(key, label, iconName, onSelect) {
  return button('side-icon', { dataset: { key }, onclick: onSelect, 'aria-label': label }, icon(iconName), h('span.tip', label));
}

// The side menu: what it is and the two things always wanted (Refresh, Settings) at
// the top, the lists in the middle, scrolling when there are many, and Add at the
// bottom. Top and bottom never move. Playlists and Folders fold away, remembered.
function drawSide() {
  const filter = sidebar.filter;
  const profile = state.profile;
  const options = profile.listOptions;
  const foldedHere = foldedSections(profile.id);
  const items = [];
  items.push(sideItem('profile', profile.name || t('My Profile'), 'user', {
    leading: profileAvatar(profile), onSelect: actions.profiles
  }));
  if (profile.showsSearch) items.push(sideItem('search', search ? t('Search: {text}', { text: search }) : t('Search'), 'search', { selected: !!search, onSelect: startSearch }));

  items.push(h('div.side-heading', t('Lists')));
  for (const show of SHOWS) {
    // A kid profile only has the lists a parent allowed.
    if (options && !options.show.includes(show.id)) continue;
    items.push(sideItem('show:' + show.id, show.label, show.icon, {
      selected: !search && !browsing && !filter.playlistID && !filter.mix && !filter.scope && filter.show === show.id,
      count: show.id === 'unwatched' ? sidebar.counts.unwatched : show.id === 'watchLater' ? sidebar.counts.watchLater : null,
      onSelect: () => choose({ show: show.id, playlistID: null, scope: null })
    }));
  }
  const section = (id, label, entries) => {
    if (!entries.length) return;
    const open = !foldedHere.has(id);
    const holdsSelected = entries.some((entry) => entry.selected);
    items.push(button('side-heading.toggle' + (holdsSelected && !open ? '.holds' : ''), {
      dataset: { key: 'section:' + id, scroll: 'nearest' }, 'aria-expanded': String(open),
      onclick: () => { setFolded(profile.id, id, open); redrawSide(); }
    }, h('span.label', label), open ? null : h('span.count', String(entries.length)), icon('chevron')));
    if (open) for (const entry of entries) items.push(sideItem(entry.key, entry.label, entry.icon, entry));
  };
  // With many playlists the menu lists the ones opened last; All Playlists has the
  // rest, and is where several are picked to play as one.
  const shownPlaylists = sidebar.playlists.filter((playlist) => sidebar.shownPlaylists.includes(playlist.id)).map((playlist) => ({
    key: 'playlist:' + playlist.id, label: playlist.name, icon: playlist.kind === 'music' ? 'music' : 'playlist',
    selected: !search && !browsing && filter.playlistID === playlist.id, count: playlist.count,
    onSelect: () => choose({ playlistID: playlist.id })
  }));
  if (sidebar.offersAllPlaylists) {
    shownPlaylists.push({ key: 'playlists:all', label: t('All Playlists'), icon: 'stack', selected: !search && (!!browsing || !!filter.mix),
      count: sidebar.playlists.length, onSelect: openAllPlaylists });
  }
  section('playlists', t('Playlists'), shownPlaylists);
  section('folders', t('Folders'), sidebar.folders.map((folder) => ({
    key: 'folder:' + folder, label: folder, leading: folderIcon(sidebar.folderIcons[folder]),
    selected: !search && !browsing && !filter.playlistID && !filter.mix && !!filter.scope && filter.scope.type === 'folder' && filter.scope.value === folder,
    onSelect: () => choose({ playlistID: null, scope: { type: 'folder', value: folder } })
  })));

  const foot = [];
  // What the home server is busy with: a line while there is something to say. The page is
  // always in Settings.
  const busy = downloads.sideLine(state);
  if (busy) foot.push(sideItem('activity', busy.label, busy.icon, { count: busy.count, onSelect: () => downloads.openActivity((videoID) => actions.play(videoID, null)) }));
  // A newer RSSTube: one quiet line, never in a kid profile.
  const news = updates.toTell(profile);
  if (news) foot.push(sideItem('update', news.label, 'download', { count: news.count, onSelect: () => updates.openUpdate() }));
  if (profile.isKid) {
    // One button says for every gated control whether it's locked. Unlocked, it's
    // filled, so nobody hands the controller back without seeing it.
    foot.push(sideItem('lock', gate.isUnlocked() ? t('Unlocked: Lock Now') : t('Locked'), gate.isUnlocked() ? 'unlock' : 'lock', {
      selected: gate.isUnlocked(), onSelect: () => (gate.isUnlocked() ? gate.lock() : gate.requireParent())
    }));
  }
  foot.push(h('div.side-heading', t('Add')), h('div.side-pair',
    button('side-add', { dataset: { key: 'add' }, onclick: actions.add, 'aria-label': t('Add from YouTube') }, icon('plus'), h('span', t('YouTube'))),
    button('side-add', { dataset: { key: 'phone' }, onclick: actions.phone, 'aria-label': t('Add from Phone') }, icon('phone'), h('span', t('Phone')))));

  side.replaceChildren(
    h('div.side-head', h('div.brand', h('img.mark', { src: 'icon.png', alt: '' }), 'RSSTube'),
      sideIcon('refresh', t('Refresh'), 'refresh', actions.refresh), sideIcon('settings', t('Settings'), 'gear', actions.settings)),
    h('div.side-lists', { dataset: { clip: '' } }, items),
    h('div.side-foot', foot));
}

// Folding a section redraws only the side menu, and the focus stays on its heading.
function redrawSide() {
  const keep = remember();
  drawSide();
  restore(keep);
}

// Which sections are folded, for each profile on this TV. A convenience of this
// screen only, so it lives in the page's storage rather than in the library; where
// that can't be written it lasts until the app closes.
const FOLDED = 'rsstube.folded.';
const folded = new Map(); // profile → its folded sections
function foldedSections(profileID) {
  if (!folded.has(profileID)) {
    let saved = [];
    try { saved = JSON.parse(localStorage.getItem(FOLDED + profileID) || '[]'); } catch { /* none saved */ }
    folded.set(profileID, new Set(Array.isArray(saved) ? saved : []));
  }
  return folded.get(profileID);
}
function setFolded(profileID, id, isFolded) {
  const sections = foldedSections(profileID);
  if (isFolded) sections.add(id); else sections.delete(id);
  try { localStorage.setItem(FOLDED + profileID, JSON.stringify([...sections])); } catch { /* this run only */ }
}

function choose(patch) {
  search = ''; searchAll = false; shown = PAGE; more = {}; editing = false; browsing = null; older = null;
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
  if (current.mix) return plural(current.mix.playlists.length, '{n} Playlist', '{n} Playlists');
  // A folder or a channel is the title; which of its lists shows is in its tabs.
  return current.scopeTitle || SHOWS.find((item) => item.id === filter.show).label;
}

function subtitle() {
  if (search) return current.total ? plural(current.total, '{n} video for “{text}”', '{n} videos for “{text}”', { text: search }) : t('Nothing found for “{text}”', { text: search });
  if (listed()) {
    const playlist = listed();
    return [playlistCount(playlist), playlist.duration ? length(playlist.duration) : null, downloads.playlistNote(playlist)].filter(Boolean).join(' · ');
  }
  return plural(current.total, '{n} video', '{n} videos');
}

function drawContent() {
  const filter = current.filter;
  const head = h('header.content-head', h('div.titles', h('h1', title()), h('p', subtitle())));
  const tools = h('div.tools', { dataset: { row: '' } });
  const options = state.profile.listOptions;
  const plain = ['history', 'watchLater'].includes(filter.show);

  if (search) {
    if (filter.playlistID || filter.mix) {
      tools.append(chip(filter.mix ? t('These Playlists') : t('This Playlist'), null, () => { searchAll = false; render(); }, !searchAll),
        chip(t('All Videos'), null, () => { searchAll = true; render(); }, searchAll));
    }
    tools.append(chip(t('Clear Search'), 'close', () => { search = ''; searchAll = false; render(); }));
  } else if (current.playlist) {
    drawPlaylistTools(tools, current.playlist);
  } else if (current.mix) {
    drawMixTools(tools, current.mix);
  } else {
    // A folder is left from the side menu; a channel shown alone has no place there.
    if (filter.scope && filter.scope.type === 'channel') tools.append(chip(t('Show All Channels'), 'close', () => choose({ scope: null })));
    const pick = (section, labels, key) => {
      const allowed = Object.keys(labels).filter((value) => !options || options[section].includes(value));
      // A kid's section with one option left has nothing to choose.
      if (allowed.length < 2) return;
      tools.append(chip(labels[filter[key]], key === 'grouping' ? 'folder' : key === 'layout' ? 'tv' : 'down', async () => {
        const value = await menu({ title: { grouping: t('Group By'), layout: t('Layout'), sort: t('Sort') }[key],
          items: allowed.map((option) => ({ label: labels[option], value: option, checked: filter[key] === option })), selected: filter[key] });
        if (value) { await library('setFilter', { [key]: value }); render(); }
      }));
    };
    if (!plain) groupChip(tools, options);
    pick('layout', LAYOUTS, 'layout');
    if (!plain) pick('sort', SORTS, 'sort');
    if (filter.show === 'unwatched' && current.total && gate.allowsChanges()) {
      tools.append(chip(t('Mark All as Watched'), 'checkCircle', async () => {
        const message = current.scopeTitle ? plural(current.total, '{n} video in {where}.', '{n} videos in {where}.', { where: current.scopeTitle })
          : plural(current.total, '{n} video in every channel.', '{n} videos in every channel.');
        if (await confirm({ title: t('Mark All as Watched?'), message, ok: t('Mark as Watched') })) {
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
  const tabs = !search && !listed() && filter.scope ? scopeTabs() : null;

  const body = h('div.sections');
  // Shelves are rows of groups: a list without groups (a playlist, a search, Watch
  // Later, History, Group By None) is a grid instead of one long row.
  const layout = filter.layout === 'shelves' && (listed() || search || !current.grouped) ? 'grid' : filter.layout;
  let budget = shown;
  const canFold = !!current.grouped && !current.oneGroup;
  for (const section of current.sections) {
    if (budget <= 0) break;
    // All the group holds; `videos` is what Videos per Group shows of it.
    const count = section.count ?? section.videos.length;
    const element = h('section.section', { dataset: { group: section.key } });
    // Narrowed to one group, the title above already says which.
    if (!current.oneGroup && (section.title || section.channelID || section.folder !== undefined && section.folder !== null)) element.appendChild(groupHead(section, canFold));
    body.appendChild(element);
    if (section.folded) continue;
    const isShelf = layout === 'shelves';
    const limit = isShelf ? SHELF_LIMIT : budget;
    const row = h('div.' + (isShelf ? 'shelf' : layout === 'list' ? 'rows' : 'grid'), isShelf ? { dataset: { row: '' } } : {});
    const videos = section.videos.slice(0, limit);
    videos.forEach((video, index) => row.appendChild(layout === 'list' ? videoRow(video, index) : videoTile(video)));
    // A shelf is as long as Videos per Group says (18 at most), and ends in a tile
    // that opens the whole group alone.
    if (isShelf && count > videos.length) {
      row.appendChild(button('video.more', { dataset: { key: 'more:' + section.key },
        onclick: () => choose({ scope: scopeOf(section) }) },
      h('span', t('Show All {n}', { n: count })), icon('chevron')));
    }
    if (!isShelf) budget -= videos.length;
    element.appendChild(row);
    // A grid or a list grows in place: Show More adds the limit again.
    if (!isShelf && count > section.videos.length && videos.length === section.videos.length) {
      element.appendChild(button('pill.group-more', { dataset: { key: 'more:' + section.key, scroll: 'nearest' },
        onclick() { more[section.key] = (more[section.key] || 0) + 1; focusAfter = { group: section.key, index: section.videos.length }; render(); } },
      t('Show More'), h('span.count', t('{shown} of {n}', { shown: section.videos.length, n: count }))));
    }
  }
  if (budget <= 0 && current.total > shown) {
    body.appendChild(button('pill.more-button', { dataset: { key: 'more' }, onclick() { shown += PAGE; render(); } }, t('Show More')));
  }
  if (!current.sections.length) body.appendChild(emptyState());
  const olderVideos = olderSection(layout);
  if (olderVideos) body.appendChild(olderVideos);
  content.replaceChildren(...[head, tabs, body, hints()].filter(Boolean));
}

// ---- A channel's older videos, on demand

// Under a channel's All Videos: what YouTube still lists of it and the library no
// longer holds, or never did. Asked for a page at a time, shown and not saved.
function olderSection(layout) {
  const filter = current.filter;
  const channelID = !search && !listed() && filter.show === 'all' && filter.scope && filter.scope.type === 'channel' ? filter.scope.value : null;
  if (!channelID) { older = null; return null; }
  if (!older || older.channelID !== channelID) older = { channelID, videos: [], next: null, asked: false, busy: false };
  const box = h('section.section.older', { dataset: { group: 'older' } });
  if (older.videos.length) {
    box.append(h('h2.section-title', icon('clock'), h('span', t('Older Videos')), h('span.count', String(older.videos.length))),
      h('p.section-note', t('From YouTube, not in your library. One you play or save is kept.')));
    const row = h('div.' + (layout === 'list' ? 'rows' : 'grid'));
    older.videos.forEach((video, index) => row.appendChild(layout === 'list' ? videoRow(video, index) : videoTile(video)));
    box.appendChild(row);
  }
  const isDone = older.asked && !older.next;
  if (isDone) box.appendChild(h('p.section-note', older.videos.length ? t('That is every video YouTube lists for this channel.') : t('YouTube lists no older videos for this channel.')));
  else {
    box.appendChild(button('pill.group-more', { dataset: { key: 'older', scroll: 'nearest' }, onclick: loadOlder },
      older.busy ? t('Loading…') : older.asked ? t('More Older Videos') : t('Older Videos'), older.asked ? null : h('span.count', t('From YouTube'))));
  }
  return box;
}

async function loadOlder() {
  const mine = older;
  if (!mine || mine.busy) return;
  mine.busy = true;
  drawContent();
  focus(content.querySelector('[data-key="older"]'));
  const before = mine.videos.length;
  let problemSaid = null;
  // Pages that hold only what the library has give nothing to show: ask on, a little.
  for (let turn = 0; turn < 3 && mine.videos.length === before; turn++) {
    const answer = await library('olderVideos', mine.channelID, mine.next);
    if (older !== mine) return;
    // No connection and a busy YouTube are said as everywhere; anything else is a page that didn't read.
    if (!answer || answer.error) { problemSaid = answer && ['offline', 'busy'].includes(answer.error) ? problem(answer.error) : t('Couldn\'t read this channel\'s older videos. Try again in a while.'); break; }
    const known = new Set(mine.videos.map((video) => video.videoID));
    mine.videos.push(...answer.videos.filter((video) => !known.has(video.videoID)));
    mine.next = answer.next;
    mine.asked = true;
    if (!mine.next) break;
  }
  mine.busy = false;
  if (problemSaid) toast(problemSaid);
  await render();
  if (older !== mine || topLayer() !== layer) return;
  // The focus goes to the first video this brought, as after Show More.
  const added = mine.videos[before] && [...content.querySelectorAll('.older .video')].find((element) => element.dataset.key === mine.videos[before].videoID);
  focus(added || content.querySelector('[data-key="older"]') || content.querySelector('.older .video:last-of-type'));
}

// An older video becomes the library's the moment the person does something with it:
// saved as its channel's, watched, with the age its page gave.
async function keepOlder(video) {
  await library('addVideo', { videoID: video.videoID, title: video.title, authorName: video.channelTitle, authorChannelID: video.channelID,
    duration: video.duration || null, approximateAge: video.publishedAt ? Math.max(1, Math.round((Date.now() - video.publishedAt) / 1000)) : null });
  if (older) older.videos = older.videos.filter((other) => other.videoID !== video.videoID);
}

// Group By, and what belongs to a grouped list: Videos per Group, and Collapse All
// and Expand All, each only when it would change something.
function groupChip(tools, options) {
  const filter = current.filter;
  const allowed = Object.keys(GROUPINGS).filter((value) => !options || options.grouping.includes(value));
  const groups = current.grouped && !current.oneGroup ? current.sections : [];
  // How many a group shows is the parent's in a kid profile; folding is anyone's.
  const perGroup = groups.length && gate.allowsChanges();
  const canFold = groups.some((section) => !section.folded), canOpen = groups.some((section) => section.folded);
  if (allowed.length < 2 && !perGroup && !canFold && !canOpen) return;
  tools.append(chip(GROUPINGS[filter.grouping], 'folder', async () => {
    const value = await menu({ title: t('Group By'), selected: 'grouping:' + filter.grouping, items: [
      ...(allowed.length > 1 ? allowed.map((option) => ({ label: GROUPINGS[option], value: 'grouping:' + option, checked: filter.grouping === option })) : []),
      perGroup ? { heading: t('Videos per Group') } : null,
      ...(perGroup ? Object.keys(PER_GROUP).map((option) => ({ label: PER_GROUP[option], value: 'perGroup:' + option, checked: filter.perGroup === option })) : []),
      canFold || canOpen ? { heading: t('Groups') } : null,
      canFold ? { label: t('Collapse All Groups'), value: 'fold:all', icon: 'up' } : null,
      canOpen ? { label: t('Expand All Groups'), value: 'fold:none', icon: 'down' } : null
    ] });
    if (!value) return;
    const [what, choice] = value.split(':');
    // Each group is at its limit again, except after only changing the limit's size.
    more = {};
    if (what === 'fold') await library('foldAllGroups', choice === 'all');
    else await library('setFilter', { [what]: choice });
    render();
  }));
}

// The channel or the folder a group stands for, as the list can be narrowed to it;
// null for the channels in no folder, which are no folder to narrow to.
const scopeOf = (section) => (section.channelID ? { type: 'channel', value: section.channelID } : section.folder ? { type: 'folder', value: section.folder } : null);

async function foldGroup(key) {
  delete more[key];
  await library('foldGroup', key);
  render();
}

// A group's header: the channel's picture or the folder's icon, the name and how
// many videos it holds. Selecting it shows only that group; X folds it away or opens
// it again. The channels in no folder have nothing to narrow to: selecting folds.
function groupHead(section, canFold) {
  const name = section.title || t('No Folder');
  const parts = [section.channelID ? avatar(section.title, section.channelID, section.avatarURL) : folderIcon(section.icon),
    h('span', name), h('span.count', String(section.count ?? section.videos.length))];
  if (!canFold) return h('h2.section-title', parts);
  const scope = scopeOf(section);
  return h('h2.section-title', button('group-head', { dataset: { key: 'group:' + section.key, group: section.key, scroll: 'nearest', ...(scope ? { narrows: 'yes' } : {}) }, 'aria-expanded': String(!section.folded),
    'aria-label': scope ? t('Show Only {name}', { name }) : section.folded ? t('Expand {name}', { name }) : t('Collapse {name}', { name }),
    onclick: () => (scope ? choose({ scope }) : foldGroup(section.key)) },
  parts, icon('chevron')));
}

// Which of a folder's (or a channel's) lists shows: one of them, so a set of tabs
// where the chosen one is filled and checked, each with how many videos it holds.
function scopeTabs() {
  const options = state.profile.listOptions;
  const counts = current.scopeCounts || {};
  const shows = SHOWS.filter((show) => !options || options.show.includes(show.id));
  if (shows.length < 2) return null;
  return h('div.tabs', { role: 'tablist', dataset: { row: '' } }, shows.map((show) => {
    const isOn = current.filter.show === show.id;
    return button('tab' + (isOn ? '.on' : ''), { role: 'tab', 'aria-selected': String(isOn), dataset: { key: 'tab:' + show.id, scroll: 'nearest' },
      onclick: async () => { if (!isOn) { shown = PAGE; await library('setFilter', { show: show.id }); render(); } } },
    icon(isOn ? 'check' : show.icon), h('span', show.label), typeof counts[show.id] === 'number' ? h('span.count', String(counts[show.id])) : null);
  }));
}

function chip(label, iconName, onSelect, isOn = false) {
  return button('chip' + (isOn ? '.on' : ''), { dataset: { key: 'chip:' + label, scroll: 'nearest' }, onclick: onSelect }, iconName ? icon(iconName) : null, label);
}

// ---- All Playlists, and several played as one

function openAllPlaylists() {
  search = ''; searchAll = false; editing = false;
  browsing = { search: '', picking: null, found: null };
  render().then(() => { content.scrollTop = 0; focus(content.querySelector('.playlist-row') || content.querySelector('[data-f]')); });
}

async function searchPlaylists() {
  const text = await prompt({ title: t('Search Playlists'), value: browsing.search, placeholder: t('Name'), ok: t('Search') });
  if (text === null || !browsing) return;
  browsing.search = text.trim();
  await render();
  focus(content.querySelector('.playlist-row') || content.querySelector('[data-f]'));
}

const shuffleLabel = (shuffles) => (shuffles ? t('Shuffled') : t('In Order'));
const repeatLabel = (mode) => ({ off: t('Repeat Off'), all: t('Repeat All'), one: t('Repeat One') }[mode]);
const nextRepeat = (mode) => ({ off: 'all', all: 'one', one: 'off' }[mode]);
const playlistCount = (playlist) => (playlist.kind === 'music' ? plural(playlist.count, '{n} song', '{n} songs') : plural(playlist.count, '{n} video', '{n} videos'));

// Every playlist by name, in the content area: the menu stays where it is. A row
// opens its playlist. With Select, rows are ticked instead, then Play shows the
// ticked ones as one list and plays it.
function drawAllPlaylists() {
  const found = browsing.found, picking = browsing.picking;
  const all = sidebar.playlists;
  const subtitle = picking ? t('{n} selected', { n: picking.size })
    : browsing.search ? (found.playlists.length ? t('{n} for “{text}”', { n: found.playlists.length, text: browsing.search }) : t('Nothing found for “{text}”', { text: browsing.search }))
      : plural(found.total, '{n} playlist', '{n} playlists');
  const head = h('header.content-head', h('div.titles', h('h1', t('All Playlists')), h('p', subtitle)));
  const tools = h('div.tools', { dataset: { row: '' } });
  if (picking) {
    tools.append(chip(t('Play'), 'play', playPicked, true),
      chip(shuffleLabel(found.shuffles), 'shuffle', async () => { await library('setMixSettings', { shuffles: !found.shuffles }); render(); }, found.shuffles),
      chip(repeatLabel(found.repeatMode), 'repeat', async () => { await library('setMixSettings', { repeatMode: nextRepeat(found.repeatMode) }); render(); }, found.repeatMode !== 'off'));
  }
  tools.append(chip(browsing.search ? t('Search: {text}', { text: browsing.search }) : t('Search'), 'search', searchPlaylists, !!browsing.search));
  if (browsing.search) tools.append(chip(t('Clear Search'), 'close', () => { browsing.search = ''; render(); }));
  // Select starts with the open mix's playlists ticked.
  if (picking) tools.append(chip(t('Done'), 'check', () => { browsing.picking = null; render(); }));
  else if (all.length > 1) tools.append(chip(t('Select'), 'checkCircle', () => { browsing.picking = new Set(found.mix || []); render(); }));
  head.appendChild(tools);

  const body = h('div.sections');
  const rows = h('div.rows');
  for (const playlist of found.playlists) {
    const ticked = picking ? picking.has(playlist.id) : (found.mix ? found.mix.includes(playlist.id) : found.playlistID === playlist.id);
    rows.appendChild(button('playlist-row' + (ticked ? '.ticked' : ''), {
      dataset: { key: 'pick:' + playlist.id, scroll: 'nearest' }, 'aria-pressed': picking ? String(ticked) : null,
      onclick: () => {
        if (!picking) { choose({ playlistID: playlist.id }); return; }
        if (picking.has(playlist.id)) picking.delete(playlist.id); else picking.add(playlist.id);
        render();
      }
    },
    icon(playlist.kind === 'music' ? 'music' : 'playlist'),
    h('span.label', playlist.name, h('small', playlist.kind === 'music' ? `${t('Music')} · ${playlistCount(playlist)}` : playlistCount(playlist))),
    picking ? h('span.tick', ticked ? icon('check') : null) : (ticked ? icon('check') : null)));
  }
  if (found.playlists.length) body.appendChild(h('section.section', rows));
  else {
    const box = h('div.empty', h('h2', t('Nothing Found')), h('p', t('No playlist has these words in its name.')));
    box.append(button('pill.primary', { dataset: { key: 'empty' }, onclick: () => { browsing.search = ''; render(); } }, t('Clear Search')));
    body.appendChild(box);
  }
  content.replaceChildren(head, body, hintBar(picking ? [['A', t('Select')], ['B', t('Done')]] : [['A', t('Open')], ['B', t('Menu')]]));
}

// Shows the ticked playlists as one list and plays it. One ticked opens as itself.
async function playPicked() {
  const picked = sidebar.playlists.filter((playlist) => browsing.picking.has(playlist.id));
  if (!picked.length) { await alert(t('Nothing Selected'), t('Select the playlists to play as one.')); return; }
  if (!picked.some((playlist) => playlist.count)) { await alert(t('Nothing to Play'), t('These playlists have no videos yet.')); return; }
  search = ''; searchAll = false; shown = PAGE; more = {}; editing = false; browsing = null;
  await library('setFilter', { mix: picked.map((playlist) => playlist.id) });
  await render();
  content.scrollTop = 0;
  playListed();
}

// Play: in order it starts at the top; shuffled, at a random video.
function playListed() {
  const playing = listed();
  const videos = current.sections.length ? current.sections[0].videos : [];
  if (!playing || !videos.length) return;
  const start = playing.shuffles ? videos[Math.floor(Math.random() * videos.length)] : videos[0];
  actions.play(start.videoID, current.mix ? { mix: true } : { playlistID: playing.id });
}

// A mix reads like a playlist but is none: Play, and its own Shuffle and Repeat
// (this device's), but no order to edit, nothing to rename or share.
function drawMixTools(tools, mix) {
  if (mix.count) {
    tools.append(chip(t('Play'), 'play', playListed, true),
      chip(shuffleLabel(mix.shuffles), 'shuffle', () => library('setMixSettings', { shuffles: !mix.shuffles }), mix.shuffles),
      chip(repeatLabel(mix.repeatMode), 'repeat', () => library('setMixSettings', { repeatMode: nextRepeat(mix.repeatMode) }), mix.repeatMode !== 'off'));
  }
  tools.append(chip(t('More'), 'more', () => mixMenu(mix)));
}

// Save as Playlist keeps a mix; each of its playlists is a way to that one alone.
async function mixMenu(mix) {
  const choice = await menu({ title: plural(mix.playlists.length, '{n} Playlist', '{n} Playlists'), items: [
    // A change to the library: the parent's in a kid profile.
    mix.count && gate.allowsChanges() ? { label: t('Save as Playlist…'), value: 'save', icon: 'playlistAdd', detail: t('A copy of what plays here, under a name') } : null,
    { label: t('Change Selection'), value: 'select', icon: 'checkCircle' },
    { heading: t('Playlists') },
    ...mix.playlists.map((playlist) => ({ label: playlist.name, value: 'open:' + playlist.id, icon: playlist.kind === 'music' ? 'music' : 'playlist', detail: playlistCount(playlist) }))
  ] });
  if (!choice) return;
  if (choice === 'select') {
    browsing = { search: '', picking: new Set(mix.playlists.map((playlist) => playlist.id)), found: null };
    await render();
    focus(content.querySelector('.playlist-row'));
  } else if (choice.startsWith('open:')) choose({ playlistID: choice.slice(5) });
  else {
    // Music from Music playlists, Videos from video ones; only a mix of both is asked.
    const kind = mix.sharedKind || await pickKind();
    if (!kind) return;
    const name = await prompt({ title: t('Save as Playlist'), placeholder: t('Name'), ok: t('Save'),
      check: async (value) => nameProblem(await library('saveAsPlaylist', value, kind)) });
    if (name !== null) toast(t('Saved as “{name}”.', { name: name.trim() }));
  }
}

function drawPlaylistTools(tools, playlist) {
  if (editing) {
    tools.append(chip(t('Done'), 'check', () => { editing = false; render(); }, true));
    return;
  }
  if (playlist.count) {
    tools.append(chip(t('Play'), 'play', playListed, true));
    tools.append(chip(shuffleLabel(playlist.shuffles), 'shuffle', () => library('setPlaylistSettings', playlist.id, { shuffles: !playlist.shuffles }), playlist.shuffles));
    tools.append(chip(repeatLabel(playlist.repeatMode), 'repeat',
      () => library('setPlaylistSettings', playlist.id, { repeatMode: nextRepeat(playlist.repeatMode) }), playlist.repeatMode !== 'off'));
  }
  // The rest is the parent's in a kid profile: it opens only unlocked.
  tools.append(chip(t('More'), 'more', async () => { if (await gate.requireParent()) playlistMenu(playlist); }));
}

async function playlistMenu(playlist) {
  const choice = await menu({ title: playlist.name, items: [
    !gate.isKid() && playlist.count ? { label: t('Share Playlist'), value: 'share', icon: 'link', detail: t('Copies a link another RSSTube can add') } : null,
    playlist.count > 1 ? { label: t('Edit Order'), value: 'order', icon: 'up' } : null,
    { label: t('Rename'), value: 'rename', icon: 'text' },
    ...downloads.playlistItems(state, playlist),
    { label: t('Plays As'), value: 'kind', icon: playlist.kind === 'music' ? 'music' : 'playlist', detail: playlist.kind === 'music' ? t('Music') : t('Videos') },
    { label: t('Delete Playlist'), value: 'delete', icon: 'trash', danger: true }
  ] });
  if (await downloads.actOn(choice, { playlist })) return;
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
    toast(t('Move a video with {lb} and {rb}, or open its options.', { lb: padName('LB'), rb: padName('RB') }));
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
  const music = isSong(video);
  return [
    video.duration ? h('span.duration', clock(video.duration)) : null,
    // A resume position shows as a bar along the bottom of the picture.
    !music && video.position > 0 && video.duration ? h('span.progress', h('i', { style: `width:${Math.min(100, video.position / video.duration * 100)}%` })) : null,
    // An older video isn't in the library: it has no mark to show.
    !music && video.isWatched && !video.isOlder ? h('span.watched', icon('check')) : null,
    video.watchLater ? h('span.later', icon('bookmark', true)) : null,
    downloads.badge(video)
  ];
}

function meta(video) {
  const parts = [];
  if (!(current.filter.grouping === 'channel' && !listed() && !search && !['history', 'watchLater'].includes(current.filter.show)) || current.filter.scope) parts.push(video.channelTitle);
  if (current.filter.show === 'history' && !listed() && !search) parts.push(ago(video.lastPlayedAt));
  else if (video.publishedAt && !isSong(video)) parts.push(ago(video.publishedAt));
  if (video.isMembersOnly) parts.push(t('Members only'));
  return parts.filter(Boolean).join(' · ');
}

// A video's options for a mouse, shown while it is over the video: a controller has Y
// for them, and a right click works too.
const optionsButton = () => h('span.options', { title: t('Options'), onclick(event) { event.stopPropagation(); dispatch('menu', true); } }, icon('more'));

function videoTile(video) {
  const fresh = !isSong(video) && !video.isWatched;
  return button('video.tile' + (fresh ? '.fresh' : ''), { dataset: { key: video.videoID }, onclick: () => open(video) },
    h('span.thumb', thumbnail(video), badges(video), optionsButton()),
    h('span.title', video.title), h('span.meta', meta(video)));
}

function videoRow(video, index) {
  const fresh = !isSong(video) && !video.isWatched;
  return button('video.line' + (fresh ? '.fresh' : ''), { dataset: { key: video.videoID, scroll: 'nearest' }, onclick: () => open(video) },
    editing ? h('span.position', String(index + 1)) : null,
    h('span.thumb', thumbnail(video), badges(video)),
    h('span.text', h('span.title', video.title), h('span.meta', meta(video))), optionsButton());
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
  else if (current.mix) say(t('No Videos Yet'), t('These playlists have no videos yet.'));
  else if (!state.hasChannels) say(t('No Channels Yet'), t('Add a channel with any YouTube link, a name like @veritasium, or bring your channels from another reader.'), t('Add from YouTube'), actions.add);
  else if (filter.scope) scopeEmpty(say);
  else if (filter.show === 'unwatched') say(t('All Caught Up'), t('New videos from your channels appear here.'), t('Refresh'), actions.refresh);
  else if (filter.show === 'watchLater') say(t('Nothing Saved'), t('Open a video\'s options and choose Watch Later.'));
  else if (filter.show === 'history') say(t('No History Yet'), t('Videos you play appear here.'));
  else say(t('No Videos'), t('Refresh to look for new videos.'), t('Refresh'), actions.refresh);
  return box;
}

// An empty list in a folder or a channel points at the one of its lists that has videos.
function scopeEmpty(say) {
  const filter = current.filter;
  const name = current.scopeTitle;
  const counts = current.scopeCounts || {};
  const options = state.profile.listOptions;
  const toAll = filter.show !== 'all' && counts.all && (!options || options.show.includes('all'))
    ? [t('All Videos'), async () => { await library('setFilter', { show: 'all' }); render(); }] : [];
  if (filter.show === 'unwatched') say(t('All Caught Up'), t('Nothing new in {name}.', { name }), ...toAll);
  else if (filter.show === 'watchLater') say(t('Nothing Saved'), t('Nothing from {name} is in Watch Later.', { name }), ...toAll);
  else if (filter.show === 'history') say(t('No History Yet'), t('Nothing from {name} was played yet.', { name }), ...toAll);
  else say(t('No Videos'), t('Refresh to look for new videos.'), t('Refresh'), actions.refresh);
}

function hints() {
  const head = document.activeElement && document.activeElement.classList.contains('group-head') ? document.activeElement : null;
  const fold = head && (head.getAttribute('aria-expanded') === 'true' ? t('Collapse') : t('Expand'));
  const pairs = editing
    ? [['LB', t('Move Up')], ['RB', t('Move Down')], ['Y', t('Options')], ['B', t('Done')]]
    : head ? (head.dataset.narrows ? [['A', t('Show Only This')], ['X', fold], ['B', t('Menu')]] : [['A', fold], ['B', t('Menu')]])
      : [['A', t('Play')], ['X', t('Watched')], ['Y', t('Options')], ['B', t('Menu')]];
  return hintBar(pairs);
}

// ---- Acting on a video

// Opening a video from a playlist plays the rest after it, and so does Watch Later.
async function open(video, fromStart = false) {
  if (video.isOlder) { await keepOlder(video); actions.play(video.videoID, null, true); return; }
  const filter = current.filter;
  const source = current.playlist && !(search && searchAll) ? { playlistID: current.playlist.id }
    : current.mix && !(search && searchAll) ? { mix: true }
      : (!search && filter.show === 'watchLater' && !filter.playlistID && !filter.mix ? { watchLater: true } : null);
  actions.play(video.videoID, source, fromStart);
}

// An older video isn't in the library yet: what can be done with it puts it there.
async function olderMenu(video) {
  const options = state.profile.listOptions;
  const choice = await menu({ title: video.title, message: video.channelTitle, items: [
    { label: t('Play'), value: 'play', icon: 'play' },
    !options || options.show.includes('watchLater') ? { label: t('Watch Later'), value: 'later', icon: 'bookmark' } : null,
    gate.allowsChanges() ? { label: t('Add to Playlist…'), value: 'playlist', icon: 'playlistAdd' } : null,
    // Nothing that leads out of the app is ever offered to a kid, unlocked or not.
    !gate.isKid() ? { label: t('Copy Link'), value: 'copy', icon: 'link' } : null
  ] });
  if (choice === 'play') open(video);
  else if (choice === 'later') { await keepOlder(video); await library('setWatchLater', video.videoID, true); toast(t('Saved for later.')); }
  else if (choice === 'playlist') { await keepOlder(video); actions.addToPlaylist(video.videoID); }
  else if (choice === 'copy') { await app('copy', `https://www.youtube.com/watch?v=${video.videoID}`); toast(t('Link copied.')); }
}

async function videoMenu(video) {
  if (video.isOlder) return olderMenu(video);
  const filter = current.filter;
  const playlist = current.playlist && !(search && searchAll) ? current.playlist : null;
  // A mix reads like a playlist but is none: nothing in it is moved or removed.
  const inList = !!playlist || (!!current.mix && !(search && searchAll));
  const music = inList && isSong(video);
  const canChange = gate.allowsChanges();
  const options = state.profile.listOptions;
  const allowsLater = !options || options.show.includes('watchLater');
  const items = [
    { label: video.position > 0 && !music ? t('Resume at {time}', { time: clock(video.position) }) : t('Play'), value: 'play', icon: 'play' },
    video.position > 0 && !music ? { label: t('Play from the Beginning'), value: 'restart', icon: 'restart' } : null,
    !music ? { label: video.isWatched ? t('Mark as Unwatched') : t('Mark as Watched'), value: 'watched', icon: 'checkCircle' } : null,
    allowsLater ? { label: video.watchLater ? t('Remove from Watch Later') : t('Watch Later'), value: 'later', icon: 'bookmark' } : null,
    canChange ? { label: t('Add to Playlist…'), value: 'playlist', icon: 'playlistAdd' } : null,
    downloads.videoItem(state, video),
    playlist && canChange ? { heading: playlist.name } : null,
    playlist && canChange && !search ? { label: t('Move to Top'), value: 'top', icon: 'up' } : null,
    playlist && canChange && !search ? { label: t('Move to Bottom'), value: 'bottom', icon: 'down' } : null,
    playlist && canChange ? { label: t('Remove from Playlist'), value: 'remove', icon: 'trash', danger: true } : null,
    video.channelID && !inList ? { heading: video.channelTitle } : null,
    video.channelID && !inList && !(filter.scope && filter.scope.type === 'channel') ? { label: t('Show Only This Channel'), value: 'only', icon: 'eye' } : null,
    video.channelID && !inList ? { label: t('Mark Channel as Watched'), value: 'channelWatched', icon: 'check' } : null,
    video.channelID && !inList && canChange ? { label: t('Move to Folder…'), value: 'folder', icon: 'folder' } : null,
    filter.show === 'history' && !inList && !search && !gate.isKid() ? { label: t('Remove from History'), value: 'forget', icon: 'trash', danger: true } : null,
    // Nothing that leads out of the app is ever offered to a kid, unlocked or not.
    !gate.isKid() ? { label: t('Copy Link'), value: 'copy', icon: 'link' } : null
  ];
  const choice = await menu({ title: video.title, message: video.channelTitle, items });
  if (await downloads.actOn(choice, { video })) return;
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
  if (browsing) return searchPlaylists();
  const text = await prompt({ title: current.filter.playlistID ? t('Search This Playlist') : current.filter.mix ? t('Search These Playlists') : t('Search'), value: search,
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
