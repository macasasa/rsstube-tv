// The library in a browser: the side menu (profile, search, lists, playlists,
// folders) and beside it the videos of whichever is chosen. The same calls and the
// same answers as the TV's main screen; what a list holds and in which order is the
// server's business, the page only draws it.

import { h, t, icon, mark, clock, length, ago, plural, library, thumbnail, avatar, profileAvatar, youtubeLink, say, folderIcon, loadFolderIcons } from './base.js';
import { menu, confirm, prompt, alert, toast, copyText } from './dialogs.js';
import { addFromYouTube, addToPlaylist, moveToFolder, pickStarters, pickKind, nameProblem } from './add.js';
import { unsubscribe, editFolder, removeFolder } from './channels.js';
import * as gate from './gate.js';
import * as updates from './updates.js';
import * as media from './media.js';

const SHOWS = [
  { id: 'unwatched', label: t('Unwatched'), icon: 'inbox' },
  { id: 'watchLater', label: t('Watch Later'), icon: 'bookmark' },
  { id: 'history', label: t('History'), icon: 'clock' },
  { id: 'all', label: t('All Videos'), icon: 'stack' }
];
const GROUPINGS = { channel: t('Group by Channel'), folder: t('Group by Folder'), none: t('No Groups') };
const LAYOUTS = { shelves: t('Shelves'), grid: t('Grid'), list: t('List') };
const SORTS = { newest: t('Newest First'), oldest: t('Oldest First') };
const PER_GROUP = { 5: t('5 per Group'), 10: t('10 per Group'), 25: t('25 per Group'), all: t('All Videos per Group') };
// A shelf shows this many videos, then a tile that opens the whole channel.
const SHELF_LIMIT = 24;
const PAGE = 120;

let parts;            // {side, content, play, openPage, showLibrary, page, closeDrawer, refresh, lockChanged}
let state, sidebar, current;
let search = '';
let searchAll = false;
let shown = PAGE;
// How often Show More was pressed in each group. Never saved: another list or
// grouping, or folding the group, shows each group at its limit again.
let more = {};
let searchInput, searchTimer;
let editing = false;  // a playlist's order is being changed
// All Playlists, in the content area beside the menu: {search, picking, found}, where
// `picking` is the playlists ticked to play as one (null while only looking) and
// `found` what the server answered. Null while a list shows.
let browsing = null;

export function setup(given) {
  parts = given;
  // Made once and kept, so a redraw of the side menu never takes the typing away.
  searchInput = h('input.search', { type: 'search', placeholder: t('Search titles and channels'), 'aria-label': t('Search'), autocomplete: 'off', spellcheck: false,
    oninput() {
      clearTimeout(searchTimer);
      searchTimer = setTimeout(() => { search = searchInput.value.trim(); searchAll = false; shown = PAGE; if (parts.page()) parts.showLibrary(); else render(); }, 250);
    },
    onkeydown(event) { if (event.key === 'Escape' && searchInput.value) { searchInput.value = ''; search = ''; render(); } } });
}

export const currentState = () => state;

// Reads the library again and redraws. With `withContent` false only the side menu
// is drawn (a page such as Settings is showing beside it).
export async function render(withContent = !parts.page()) {
  // The layout is a guess from the list before: when it changed, ask once more.
  const columns = gridColumns();
  await loadFolderIcons();
  let [nextState, nextSidebar, nextList] = await Promise.all([library('state'), library('sidebar'), library('list', { search, searchAll, columns, more })]);
  if (nextList && !nextList.error && gridColumns(nextList) !== columns) nextList = await library('list', { search, searchAll, columns: gridColumns(nextList), more });
  for (const answer of [nextState, nextSidebar, nextList]) {
    if (!answer || answer.error) {
      if (answer && answer.error === 'signIn') return;
      parts.content.replaceChildren(h('div.empty', h('h2', t('The library didn\'t open')), h('p', say(answer || {})),
        h('button.primary', { type: 'button', onclick: () => render() }, t('Try Again'))));
      return;
    }
  }
  [state, sidebar, current] = [nextState, nextSidebar, nextList];
  if (browsing) {
    const found = await library('allPlaylists', browsing.search);
    if (!browsing) return;
    if (!found || found.error) browsing = null; else browsing.found = found;
  }
  // A playlist deleted meanwhile is no longer ticked.
  if (browsing && browsing.picking) browsing.picking = new Set(sidebar.playlists.map((playlist) => playlist.id).filter((id) => browsing.picking.has(id)));
  askedColumns = gridColumns();
  // Locking again (by hand, or after two idle minutes) may close Settings: the app decides.
  gate.setProfile(state.profile, () => parts.lockChanged());
  drawSide();
  if (withContent && browsing) drawAllPlaylists(); else if (withContent) drawContent();
}

// ---- The side menu

function sideItem(label, iconName, { selected = false, number = null, onclick, leading = null, key }) {
  return h('button.side-item' + (selected ? '.selected' : ''), { type: 'button', dataset: { key }, onclick, 'aria-current': selected ? 'page' : null },
    leading || icon(iconName), h('span.label', label), number ? h('span.count', String(number)) : null);
}

function drawSide() {
  const filter = sidebar.filter;
  const profile = state.profile;
  const options = profile.listOptions;
  const page = parts.page();
  const onLibrary = !page && !browsing;
  const items = [h('div.brand', mark(), 'RSSTube')];
  items.push(sideItem(profile.name || t('My Profile'), 'user', { key: 'profile', leading: profileAvatar(profile, profile.name || 'R'), onclick: (event) => switchProfile(event.currentTarget) }));
  if (profile.showsSearch) items.push(searchInput);

  items.push(h('div.side-heading', t('Lists')));
  for (const show of SHOWS) {
    // A kid profile only has the lists a parent allowed.
    if (options && !options.show.includes(show.id)) continue;
    items.push(sideItem(show.label, show.icon, {
      key: 'show:' + show.id,
      selected: onLibrary && !search && !filter.playlistID && !filter.mix && !filter.scope && filter.show === show.id,
      number: show.id === 'unwatched' ? sidebar.counts.unwatched : show.id === 'watchLater' ? sidebar.counts.watchLater : null,
      onclick: () => choose({ show: show.id, playlistID: null, scope: null })
    }));
  }
  if (sidebar.playlists.length) {
    items.push(h('div.side-heading', t('Playlists')));
    // With many playlists the menu lists the ones opened last; All Playlists has the
    // rest, and is where several are picked to play as one.
    for (const playlist of sidebar.playlists.filter((playlist) => sidebar.shownPlaylists.includes(playlist.id))) {
      items.push(sideItem(playlist.name, playlist.kind === 'music' ? 'music' : 'playlist', {
        key: 'playlist:' + playlist.id, selected: onLibrary && !search && filter.playlistID === playlist.id, number: playlist.count,
        onclick: () => choose({ playlistID: playlist.id })
      }));
    }
    if (sidebar.offersAllPlaylists) {
      items.push(sideItem(t('All Playlists'), 'stack', { key: 'playlists:all', selected: !page && !search && (!!browsing || !!filter.mix),
        number: sidebar.playlists.length, onclick: openAllPlaylists }));
    }
  }
  if (sidebar.folders.length) {
    items.push(h('div.side-heading', t('Folders')));
    for (const folder of sidebar.folders) {
      items.push(sideItem(folder, 'folder', {
        key: 'folder:' + folder, leading: folderIcon(sidebar.folderIcons[folder]),
        selected: onLibrary && !search && !filter.playlistID && !filter.mix && filter.scope && filter.scope.type === 'folder' && filter.scope.value === folder,
        onclick: () => choose({ playlistID: null, scope: { type: 'folder', value: folder } })
      }));
    }
  }
  items.push(h('div.side-spacer'));
  // A newer server, for an admin: one quiet line until it is waved away. Not in a
  // locked kid profile, where nothing asks for a parent.
  const news = updates.toTell();
  if (news && gate.allowsChanges()) {
    items.push(sideItem(t('Update Available'), 'info', { key: 'update', number: news.version, onclick: () => { parts.closeDrawer(); updates.show(() => render(false)); } }));
  }
  items.push(sideItem(t('Add from YouTube'), 'plus', { key: 'add', onclick: () => { parts.closeDrawer(); addFromYouTube(); } }));
  items.push(sideItem(t('Refresh'), 'refresh', { key: 'refresh', onclick: () => parts.refresh(true) }));
  // What the server is busy with: a line while there is something to say, or it is open.
  // The page is always in Settings.
  const busy = media.sideLine(state) || (page === 'activity' ? { label: t('Activity'), icon: 'server', number: null } : null);
  if (busy) items.push(sideItem(busy.label, busy.icon, { key: 'activity', number: busy.number, selected: page === 'activity', onclick: () => parts.openPage('activity') }));
  items.push(sideItem(t('Channels'), 'user', { key: 'channels', selected: page === 'channels', onclick: () => parts.openPage('channels') }));
  items.push(sideItem(t('Settings'), 'gear', { key: 'settings', selected: page === 'settings', onclick: () => parts.openPage('settings') }));
  if (profile.isKid) {
    // One button says whether the kid profile is locked. Unlocked, it stands out,
    // so nobody leaves it open without seeing it.
    items.push(sideItem(gate.isUnlocked() ? t('Unlocked: Lock Now') : t('Locked'), gate.isUnlocked() ? 'unlock' : 'lock', {
      key: 'lock', selected: gate.isUnlocked(), onclick: () => (gate.isUnlocked() ? gate.lock() : gate.requireParent())
    }));
  }
  const keep = parts.side.scrollTop;
  parts.side.replaceChildren(...items);
  parts.side.scrollTop = keep;
}

// How many cards a row of the grid holds in this window, which decides where a
// group's limit ends (10 in three columns shows 12, so no row ends half empty).
// Measured on a grid of the real styles; one for the layouts that aren't a grid.
function gridColumns(list = current) {
  if (!list || !list.filter || list.filter.layout !== 'grid') return 1;
  const probe = h('div.grid', { style: 'visibility:hidden' });
  (parts.content.querySelector('.sections') || parts.content).appendChild(probe);
  const columns = getComputedStyle(probe).gridTemplateColumns.split(' ').filter(Boolean).length;
  probe.remove();
  return Math.max(1, columns);
}

// A window made wider or narrower holds another number of columns.
let resizeTimer, askedColumns = 1;
window.addEventListener('resize', () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => { if (current && current.grouped && !parts.page() && gridColumns() !== askedColumns) render(); }, 200);
});

// Shows a list: a show, a playlist, a channel or a folder.
export async function choose(patch) {
  search = ''; searchAll = false; shown = PAGE; more = {}; editing = false; browsing = null;
  searchInput.value = '';
  parts.closeDrawer();
  await library('setFilter', patch);
  if (parts.page()) { parts.showLibrary(); } else { await render(); parts.content.scrollTop = 0; }
  // A followed playlist is read again when it's opened, at most every 10 minutes.
  if (patch.playlistID) library('refreshPlaylist', patch.playlistID, 10 * 60 * 1000);
}

async function switchProfile(anchor) {
  if (state.profiles.length < 2) { parts.openPage('profiles'); return; }
  const choice = await menu({ title: t('Profiles'), anchor, items: [
    ...state.profiles.map((profile) => ({
      label: profile.name || t('My Profile'), value: profile.id, icon: 'user', checked: profile.id === state.profile.id, detail: profile.isKid ? t('Kid profile') : null })),
    { label: t('Manage Profiles…'), value: '+manage', icon: 'gear' }] });
  if (!choice || choice === state.profile.id) return;
  if (choice === '+manage') { parts.openPage('profiles'); return; }
  // Out of a kid profile only with a parent's say.
  if (!(await gate.requireParent())) return;
  await library('switchProfile', choice);
  search = ''; searchInput.value = '';
  await render();
}

// ---- The videos

// A playlist, or several shown as one (a mix): the list that reads like a playlist.
const listed = () => (current && (current.playlist || current.mix)) || null;
const isMusic = () => !!listed() && listed().kind === 'music';
// A song starts at 0:00 and has no watched mark. In a mix of both kinds each video
// says which it is; elsewhere the playlist decides for all of them.
const isSong = (video) => (typeof video.isSong === 'boolean' ? video.isSong : isMusic());

function title() {
  const filter = current.filter;
  if (search) return t('Search');
  if (current.playlist) return current.playlist.name;
  if (current.mix) return `${current.mix.playlists.length} Playlists`;
  const show = SHOWS.find((item) => item.id === filter.show).label;
  return current.scopeTitle ? `${current.scopeTitle} · ${show}` : show;
}

function subtitle() {
  if (search) return current.total ? plural(current.total, '{n} video for “{text}”', '{n} videos for “{text}”', { text: search }) : t('Nothing found for “{text}”', { text: search });
  if (listed()) {
    const playlist = listed();
    const number = playlistCount(playlist);
    return [number, playlist.duration ? length(playlist.duration) : null, media.playlistNote(playlist)].filter(Boolean).join(' · ');
  }
  return plural(current.total, '{n} video', '{n} videos');
}

function chip(label, iconName, onclick, isOn = false) {
  return h('button.chip' + (isOn ? '.on' : ''), { type: 'button', onclick, 'aria-pressed': isOn ? 'true' : null }, iconName ? icon(iconName) : null, label);
}

// A drop-down for one of the list's options, with only the choices a kid may have.
function picker(section, labels, key) {
  const options = state.profile.listOptions;
  const allowed = Object.keys(labels).filter((value) => !options || options[section].includes(value));
  if (allowed.length < 2) return null;
  const select = h('select.picker', { 'aria-label': { grouping: t('Group By'), layout: t('Layout'), sort: t('Sort') }[key],
    async onchange() { await library('setFilter', { [key]: select.value }); render(); } },
  allowed.map((value) => h('option', { value, selected: current.filter[key] === value }, labels[value])));
  return select;
}

// Videos per Group, only while the list has groups. How many a group shows is the
// parent's in a kid profile.
function perGroupPicker() {
  if (!current.grouped || current.oneGroup || !gate.allowsChanges()) return null;
  const select = h('select.picker', { 'aria-label': t('Videos per Group'),
    async onchange() { await library('setFilter', { perGroup: select.value }); render(); } },
  Object.keys(PER_GROUP).map((value) => h('option', { value, selected: current.filter.perGroup === value }, PER_GROUP[value])));
  return select;
}

function drawContent() {
  const filter = current.filter;
  const head = h('header.content-head', h('div.titles', h('h1', title()), h('p', subtitle())));
  const tools = h('div.tools');
  const plain = ['history', 'watchLater'].includes(filter.show);

  if (search) {
    if (filter.playlistID || filter.mix) {
      tools.append(chip(filter.mix ? t('These Playlists') : t('This Playlist'), null, () => { searchAll = false; render(); }, !searchAll),
        chip(t('All Videos'), null, () => { searchAll = true; render(); }, searchAll));
    }
    tools.append(chip(t('Clear Search'), 'close', () => { search = ''; searchAll = false; searchInput.value = ''; render(); }));
  } else if (current.playlist) {
    playlistTools(tools, current.playlist);
  } else if (current.mix) {
    mixTools(tools, current.mix);
  } else {
    if (filter.scope) tools.append(chip(t('Show All Channels'), 'close', () => choose({ scope: null })));
    if (filter.scope && gate.allowsChanges()) tools.append(...scopeTools(filter.scope));
    // A kid's option with one choice left has no drop-down (null), and append
    // would write a null out as the word "null".
    tools.append(...[!plain && picker('grouping', GROUPINGS, 'grouping'), !plain && perGroupPicker(), picker('layout', LAYOUTS, 'layout'), !plain && picker('sort', SORTS, 'sort')].filter(Boolean));
    // Collapse All and Expand All, each only when it would change something.
    const groups = current.grouped && !current.oneGroup ? current.sections : [];
    const foldAll = (folded) => async () => { more = {}; await library('foldAllGroups', folded); render(); };
    if (groups.some((section) => !section.folded)) tools.append(chip(t('Collapse All'), 'up', foldAll(true)));
    if (groups.some((section) => section.folded)) tools.append(chip(t('Expand All'), 'down', foldAll(false)));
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

  const body = h('div.sections');
  // Shelves are rows of groups; a list without groups (a playlist, a search, Watch
  // Later) shows as a grid instead of one long row.
  const grouped = current.sections.some((section) => section.title || section.channelID);
  const layout = editing ? 'list' : filter.layout === 'shelves' && (listed() || search || !grouped) ? 'grid' : filter.layout;
  let budget = shown;
  const canFold = !!current.grouped && !current.oneGroup;
  for (const section of current.sections) {
    if (budget <= 0) break;
    // All the group holds; `videos` is what Videos per Group shows of it.
    const total = section.count ?? section.videos.length;
    const element = h('section.section');
    const isShelf = layout === 'shelves';
    const videos = section.videos.slice(0, isShelf ? SHELF_LIMIT : budget);
    // Narrowed to one group, the title above already says which.
    if (!current.oneGroup && (section.title || section.channelID || (section.folder !== undefined && section.folder !== null))) {
      // The channel or the folder the group stands for; none for the channels in no folder.
      const scope = section.channelID ? { type: 'channel', value: section.channelID } : section.folder ? { type: 'folder', value: section.folder } : null;
      const title = section.title || t('No Folder');
      const picture = section.channelID ? avatar(section.title, section.channelID, section.avatarURL) : folderIcon(section.icon);
      const name = [h('span', title), h('span.count', String(total))];
      const fold = async () => { delete more[section.key]; await library('foldGroup', section.key); render(); };
      element.appendChild(h('h2.section-title',
        // The picture shows only that group; the rest of the header folds it away, or opens it again.
        canFold && scope ? h('button.narrow', { type: 'button', title: t('Show Only {name}', { name: title }), 'aria-label': t('Show Only {name}', { name: title }), onclick: () => choose({ scope }) }, picture) : picture,
        canFold ? h('button.fold', { type: 'button', 'aria-expanded': String(!section.folded), onclick: fold }, name, icon('down')) : name,
        isShelf && !section.folded && total > videos.length && scope ? h('button.link', { type: 'button', onclick: () => choose({ scope }) }, t('Show All {n}', { n: total })) : null));
    }
    body.appendChild(element);
    if (section.folded) continue;
    const row = h('div.' + (isShelf ? 'shelf' : layout === 'list' ? 'rows' : 'grid'));
    videos.forEach((video, index) => row.appendChild(videoCard(video, layout === 'list', index)));
    if (!isShelf) budget -= videos.length;
    element.appendChild(row);
    // A grid or a list grows in place: Show More adds the limit again.
    if (!isShelf && total > section.videos.length && videos.length === section.videos.length) {
      element.appendChild(h('button.group-more', { type: 'button', onclick() { more[section.key] = (more[section.key] || 0) + 1; render(); } },
        t('Show More'), h('span.count', t('{shown} of {n}', { shown: section.videos.length, n: total }))));
    }
  }
  if (budget <= 0 && current.total > shown) {
    body.appendChild(h('button.more-button', { type: 'button', onclick() { shown += PAGE; drawContent(); } }, t('Show More')));
  }
  if (!current.sections.length) body.appendChild(emptyState());
  const keep = parts.content.scrollTop;
  parts.content.replaceChildren(head, body);
  parts.content.scrollTop = keep;
}

// What can be done to the channel or folder the list is narrowed to.
function scopeTools(scope) {
  if (scope.type === 'channel') {
    const channel = { channelID: scope.value, title: current.scopeTitle || null };
    return [chip(t('Move to Folder'), 'folder', (event) => moveToFolder(scope.value, event.currentTarget)),
      chip(t('Unsubscribe'), 'trash', async () => { if (await unsubscribe(channel)) choose({ scope: null }); })];
  }
  return [chip(t('Edit Folder'), 'pencil', async () => { const name = await editFolder(scope.value, sidebar.folderIcons[scope.value]); if (name) choose({ scope: { type: 'folder', value: name } }); }),
    chip(t('Remove Folder'), 'trash', async () => { if (await removeFolder(scope.value)) choose({ scope: null }); })];
}

// ---- All Playlists, and several played as one

function openAllPlaylists() {
  search = ''; searchAll = false; editing = false; searchInput.value = '';
  browsing = { search: '', picking: null, found: null };
  parts.closeDrawer();
  if (parts.page()) parts.showLibrary(); else render().then(() => { parts.content.scrollTop = 0; });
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
  const subtitle = picking ? t('{n} selected', { n: picking.size })
    : browsing.search ? (found.playlists.length ? t('{n} for “{text}”', { n: found.playlists.length, text: browsing.search }) : t('Nothing found for “{text}”', { text: browsing.search }))
      : plural(found.total, '{n} playlist', '{n} playlists');
  const head = h('header.content-head', h('div.titles', h('h1', t('All Playlists')), h('p', subtitle)));
  const tools = h('div.tools');
  // Typing narrows the list: every word, in any order. Ticks stay on rows it hides.
  let timer;
  const input = h('input.search.playlist-search', { type: 'search', placeholder: t('Search playlists'), 'aria-label': t('Search playlists'), autocomplete: 'off', spellcheck: false, value: browsing.search,
    oninput() {
      clearTimeout(timer);
      timer = setTimeout(async () => { if (!browsing) return; browsing.search = input.value.trim(); await render(); const again = parts.content.querySelector('.playlist-search'); if (again) { again.focus(); again.setSelectionRange(again.value.length, again.value.length); } }, 250);
    } });
  tools.append(input);
  if (picking) {
    tools.append(chip(t('Play'), 'play', playPicked, true),
      chip(shuffleLabel(found.shuffles), 'shuffle', async () => { await library('setMixSettings', { shuffles: !found.shuffles }); render(); }, found.shuffles),
      chip(repeatLabel(found.repeatMode), 'repeat', async () => { await library('setMixSettings', { repeatMode: nextRepeat(found.repeatMode) }); render(); }, found.repeatMode !== 'off'),
      chip(t('Done'), 'check', () => { browsing.picking = null; render(); }));
  // Select starts with the open mix's playlists ticked.
  } else if (sidebar.playlists.length > 1) {
    tools.append(chip(t('Select'), 'checkCircle', () => { browsing.picking = new Set(found.mix || []); render(); }));
  }
  head.appendChild(tools);

  const body = h('div.sections');
  const rows = h('div.rows.playlist-rows');
  for (const playlist of found.playlists) {
    const ticked = picking ? picking.has(playlist.id) : (found.mix ? found.mix.includes(playlist.id) : found.playlistID === playlist.id);
    rows.appendChild(h('button.playlist-row' + (ticked ? '.ticked' : ''), { type: 'button', role: picking ? 'checkbox' : null, 'aria-checked': picking ? String(ticked) : null,
      onclick: () => {
        if (!picking) { choose({ playlistID: playlist.id }); return; }
        if (picking.has(playlist.id)) picking.delete(playlist.id); else picking.add(playlist.id);
        render();
      } },
    icon(playlist.kind === 'music' ? 'music' : 'playlist'),
    h('span.label', playlist.name, h('small', playlist.kind === 'music' ? `${t('Music')} · ${playlistCount(playlist)}` : playlistCount(playlist))),
    picking ? h('span.tick', ticked ? icon('check') : null) : (ticked ? icon('check') : null)));
  }
  if (found.playlists.length) body.appendChild(h('section.section', rows));
  else body.appendChild(h('div.empty', h('h2', t('Nothing Found')), h('p', t('No playlist has these words in its name.'))));
  const keep = parts.content.scrollTop;
  parts.content.replaceChildren(head, body);
  parts.content.scrollTop = keep;
}

// Shows the ticked playlists as one list and plays it. One ticked opens as itself.
async function playPicked() {
  const picked = sidebar.playlists.filter((playlist) => browsing.picking.has(playlist.id));
  if (!picked.length) { await alert(t('Nothing Selected'), t('Select the playlists to play as one.')); return; }
  if (!picked.some((playlist) => playlist.count)) { await alert(t('Nothing to Play'), t('These playlists have no videos yet.')); return; }
  search = ''; searchAll = false; shown = PAGE; more = {}; editing = false; browsing = null;
  await library('setFilter', { mix: picked.map((playlist) => playlist.id) });
  await render();
  parts.content.scrollTop = 0;
  playListed();
}

// Play: in order it starts at the top; shuffled, at a random video.
function playListed() {
  const playing = listed();
  const videos = current.sections.length ? current.sections[0].videos : [];
  if (!playing || !videos.length) return;
  const start = playing.shuffles ? videos[Math.floor(Math.random() * videos.length)] : videos[0];
  parts.play(start.videoID, current.mix ? { mix: true } : { playlistID: playing.id });
}

// A mix reads like a playlist but is none: Play, and its own Shuffle and Repeat
// (this device's), but no order to edit, nothing to rename or share.
function mixTools(tools, mix) {
  if (mix.count) {
    tools.append(chip(t('Play'), 'play', playListed, true),
      chip(shuffleLabel(mix.shuffles), 'shuffle', () => library('setMixSettings', { shuffles: !mix.shuffles }), mix.shuffles),
      chip(repeatLabel(mix.repeatMode), 'repeat', () => library('setMixSettings', { repeatMode: nextRepeat(mix.repeatMode) }), mix.repeatMode !== 'off'));
  }
  tools.append(chip(t('More'), 'more', (event) => mixMenu(mix, event.currentTarget)));
}

// Save as Playlist keeps a mix; each of its playlists is a way to that one alone.
async function mixMenu(mix, anchor) {
  const choice = await menu({ title: `${mix.playlists.length} Playlists`, anchor, items: [
    // A change to the library: the parent's in a kid profile.
    mix.count && gate.allowsChanges() ? { label: t('Save as Playlist…'), value: 'save', icon: 'playlistAdd', detail: t('A copy of what plays here, under a name') } : null,
    { label: t('Change Selection'), value: 'select', icon: 'checkCircle' },
    { heading: t('Playlists') },
    ...mix.playlists.map((playlist) => ({ label: playlist.name, value: 'open:' + playlist.id, icon: playlist.kind === 'music' ? 'music' : 'playlist', detail: playlistCount(playlist) }))
  ] });
  if (!choice) return;
  if (choice === 'select') {
    browsing = { search: '', picking: new Set(mix.playlists.map((playlist) => playlist.id)), found: null };
    render();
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

function playlistTools(tools, playlist) {
  if (editing) {
    tools.append(chip(t('Done'), 'check', () => { editing = false; render(); }, true));
    return;
  }
  // The rest is the parent's in a kid profile: it opens only unlocked.
  const more = chip(t('More'), 'more', async (event) => { const anchor = event.currentTarget; if (await gate.requireParent()) playlistMenu(playlist, anchor); });
  if (!playlist.count) { tools.append(more); return; }
  tools.append(chip(t('Play'), 'play', playListed, true));
  if (gate.allowsChanges()) {
    tools.append(chip(playlist.shuffles ? t('Shuffled') : t('In Order'), 'shuffle', () => library('setPlaylistSettings', playlist.id, { shuffles: !playlist.shuffles }), playlist.shuffles));
    const next = { off: 'all', all: 'one', one: 'off' }[playlist.repeatMode];
    tools.append(chip({ off: t('Repeat Off'), all: t('Repeat All'), one: t('Repeat One') }[playlist.repeatMode], 'repeat',
      () => library('setPlaylistSettings', playlist.id, { repeatMode: next }), playlist.repeatMode !== 'off'));
  }
  tools.append(more);
}

async function playlistMenu(playlist, anchor) {
  const choice = await menu({ title: playlist.name, anchor, items: [
    !gate.isKid() && playlist.count ? { label: t('Share Playlist'), value: 'share', icon: 'link', detail: t('A link another RSSTube can add') } : null,
    playlist.count > 1 ? { label: t('Edit Order'), value: 'order', icon: 'up' } : null,
    { label: t('Rename'), value: 'rename', icon: 'pencil' },
    ...media.playlistItems(state, playlist),
    { label: t('Plays As'), value: 'kind', icon: playlist.kind === 'music' ? 'music' : 'playlist', detail: playlist.kind === 'music' ? t('Music') : t('Videos') },
    { label: t('Delete Playlist'), value: 'delete', icon: 'trash', danger: true }
  ] });
  if (await media.actOn(choice, { playlist })) return;
  if (choice === 'share') {
    const result = await library('shareLink', playlist.id);
    if (!result || result.error) return;
    if (result.count < result.total) toast(t('The link carries the first {n} of {total} videos.', { n: result.count, total: result.total }));
    await copyText(result.link, { title: t('Share Playlist'), done: t('Link copied. Paste it into Add from YouTube in any RSSTube.') });
  } else if (choice === 'order') {
    editing = true;
    await render();
  } else if (choice === 'rename') {
    await prompt({ title: t('Rename Playlist'), value: playlist.name, ok: t('Rename'), check: async (value) => nameProblem(await library('renamePlaylist', playlist.id, value)) });
  } else if (choice === 'kind') {
    const kind = await pickKind(playlist.kind);
    if (kind && kind !== playlist.kind) library('setPlaylistSettings', playlist.id, { kind });
  } else if (choice === 'delete') {
    if (await confirm({ title: t('Delete “{name}”?', { name: playlist.name }), message: t('Its videos stay in your library.'), ok: t('Delete Playlist'), danger: true })) {
      await library('deletePlaylist', playlist.id);
      choose({ playlistID: null, show: 'unwatched', scope: null });
    }
  }
}

function badges(video) {
  const music = isSong(video);
  const progress = !music && video.position > 0 && video.duration ? h('span.progress', h('i')) : null;
  // A resume position shows as a bar along the bottom of the picture.
  if (progress) progress.firstChild.style.width = `${Math.min(100, video.position / video.duration * 100)}%`;
  return [
    video.duration ? h('span.duration', clock(video.duration)) : null,
    media.badge(video),
    progress,
    !music && video.isWatched ? h('span.watched', { title: t('Watched') }, icon('check')) : null
  ];
}

function meta(video) {
  const parts = [];
  const grouped = current.filter.grouping === 'channel' && !listed() && !search && !['history', 'watchLater'].includes(current.filter.show);
  if (!grouped || current.filter.scope) parts.push(video.channelTitle);
  if (current.filter.show === 'history' && !listed() && !search) parts.push(ago(video.lastPlayedAt));
  else if (video.publishedAt && !isSong(video)) parts.push(ago(video.publishedAt));
  if (video.isMembersOnly) parts.push(t('Members only'));
  return parts.filter(Boolean).join(' · ');
}

const allowsWatchLater = () => { const options = state.profile.listOptions; return !options || options.show.includes('watchLater'); };

// A video: its picture and title play it; the two quick buttons on the picture
// mark it watched and save it for later; ⋯ has the rest.
function videoCard(video, isRow, index) {
  const fresh = !isSong(video) && !video.isWatched;
  const quick = h('span.quick',
    !isSong(video) ? h('button.round', { type: 'button', title: video.isWatched ? t('Mark as Unwatched') : t('Mark as Watched'), 'aria-pressed': video.isWatched ? 'true' : 'false',
      onclick: (event) => { event.stopPropagation(); library('setWatched', [video.videoID], !video.isWatched); } }, icon('check')) : null,
    allowsWatchLater() ? h('button.round', { type: 'button', title: video.watchLater ? t('Remove from Watch Later') : t('Watch Later'), 'aria-pressed': video.watchLater ? 'true' : 'false',
      onclick: (event) => { event.stopPropagation(); library('setWatchLater', video.videoID, !video.watchLater); } }, icon('bookmark', video.watchLater)) : null);
  const play = () => open(video);
  if (editing) {
    // Changing the order: a video moves one place at a time, or to an end.
    // A move that can't happen stays, greyed out, so the buttons line up in columns.
    const move = (to, iconName, label, can) => h('button.round', { type: 'button', title: label, 'aria-label': label, disabled: !can,
      onclick: () => library('moveItem', current.playlist.id, video.videoID, to) }, icon(iconName));
    const last = index === current.sections[0].videos.length - 1;
    return h('article.video.line.editing', { dataset: { key: video.videoID } },
      h('span.position', String(index + 1)),
      h('div.thumb', thumbnail(video)),
      h('div.text', h('span.title', video.title), h('span.meta', meta(video))),
      h('span.moves', move('top', 'top', t('Move to Top'), index > 0), move('up', 'up', t('Move Up'), index > 0), move('down', 'down', t('Move Down'), !last)));
  }
  return h('article.video' + (isRow ? '.line' : '.tile') + (fresh ? '.fresh' : ''), { dataset: { key: video.videoID } },
    isRow && current.playlist ? h('span.position', String(index + 1)) : null,
    h('div.thumb', h('button.thumb-play', { type: 'button', onclick: play, 'aria-label': t('Play {title}', { title: video.title }) }, thumbnail(video)), badges(video), quick),
    h('div.text',
      h('button.title', { type: 'button', onclick: play, title: video.title }, video.title),
      h('span.meta', meta(video))),
    h('button.round.more', { type: 'button', title: t('More'), 'aria-label': t('More'), onclick: (event) => videoMenu(video, event.currentTarget) }, icon('more')));
}

function emptyState() {
  const filter = current.filter;
  const box = h('div.empty');
  const tell = (headline, text, label, onclick) => {
    box.append(h('h2', headline), h('p', text));
    if (label) box.append(h('button.primary', { type: 'button', onclick }, label));
  };
  if (search) tell(t('Nothing Found'), t('Search looks through titles and channel names.'), t('Clear Search'), () => { search = ''; searchInput.value = ''; render(); });
  else if (current.playlist) tell(t('No Videos Yet'), t('Open a video\'s ⋯ menu and choose Add to Playlist.'));
  else if (current.mix) tell(t('No Videos Yet'), t('These playlists have no videos yet.'));
  else if (!state.hasChannels) {
    tell(t('No Channels Yet'), t('Add a channel with any YouTube link or a name like @veritasium, start with a few well-known ones, or bring yours from another reader as an OPML file in Settings.'), t('Add from YouTube'), () => addFromYouTube());
    box.append(h('button', { type: 'button', onclick: () => pickStarters() }, t('Pick Starter Channels')));
  }
  else if (filter.scope) tell(t('Nothing Here'), t('Showing only {name}.', { name: current.scopeTitle }), t('Show All Channels'), () => choose({ scope: null }));
  else if (filter.show === 'unwatched') tell(t('All Caught Up'), t('New videos from your channels appear here.'), t('Refresh'), () => parts.refresh(true));
  else if (filter.show === 'watchLater') tell(t('Nothing Saved'), t('Save a video with its bookmark button.'));
  else if (filter.show === 'history') tell(t('No History Yet'), t('Videos you play appear here.'));
  else tell(t('No Videos'), t('Refresh to look for new videos.'), t('Refresh'), () => parts.refresh(true));
  return box;
}

// ---- Acting on a video

// Opening a video from a playlist plays the rest after it, and so does Watch Later.
function open(video, fromStart = false) {
  const filter = current.filter;
  const source = current.playlist && !(search && searchAll) ? { playlistID: current.playlist.id }
    : current.mix && !(search && searchAll) ? { mix: true }
      : (!search && filter.show === 'watchLater' && !filter.playlistID && !filter.mix ? { watchLater: true } : null);
  parts.play(video.videoID, source, fromStart);
}

async function videoMenu(video, anchor) {
  const filter = current.filter;
  const playlist = current.playlist && !(search && searchAll) ? current.playlist : null;
  // A mix reads like a playlist but is none: nothing in it is moved or removed.
  const inList = !!playlist || (!!current.mix && !(search && searchAll));
  const music = inList && isSong(video);
  const canChange = gate.allowsChanges();
  const items = [
    { label: video.position > 0 && !music ? t('Resume at {time}', { time: clock(video.position) }) : t('Play'), value: 'play', icon: 'play' },
    video.position > 0 && !music ? { label: t('Play from the Beginning'), value: 'restart', icon: 'restart' } : null,
    !music ? { label: video.isWatched ? t('Mark as Unwatched') : t('Mark as Watched'), value: 'watched', icon: 'checkCircle' } : null,
    allowsWatchLater() ? { label: video.watchLater ? t('Remove from Watch Later') : t('Watch Later'), value: 'later', icon: 'bookmark' } : null,
    canChange ? { label: t('Add to Playlist…'), value: 'playlist', icon: 'playlistAdd' } : null,
    media.videoItem(state, video),
    playlist && canChange ? { heading: playlist.name } : null,
    playlist && canChange && !search ? { label: t('Move to Top'), value: 'top', icon: 'up' } : null,
    playlist && canChange && !search ? { label: t('Move to Bottom'), value: 'bottom', icon: 'down' } : null,
    playlist && canChange ? { label: t('Remove from Playlist'), value: 'remove', icon: 'trash', danger: true } : null,
    video.channelID && !inList ? { heading: video.channelTitle } : null,
    video.channelID && !inList && !(filter.scope && filter.scope.type === 'channel') ? { label: t('Show Only This Channel'), value: 'only', icon: 'eye' } : null,
    video.channelID && !inList && canChange ? { label: t('Mark Channel as Watched'), value: 'channelWatched', icon: 'check' } : null,
    video.channelID && !inList && canChange ? { label: t('Move to Folder…'), value: 'folder', icon: 'folder' } : null,
    filter.show === 'history' && !inList && !search && !gate.isKid() ? { label: t('Remove from History'), value: 'forget', icon: 'trash', danger: true } : null,
    // Nothing that leads out of the app is ever offered to a kid, unlocked or not.
    !gate.isKid() ? { label: t('Open on YouTube'), value: 'youtube', icon: 'external' } : null
  ];
  const choice = await menu({ title: video.title, message: video.channelTitle, items, anchor });
  if (await media.actOn(choice, { video })) return;
  if (choice === 'play') open(video);
  else if (choice === 'restart') open(video, true);
  else if (choice === 'watched') library('setWatched', [video.videoID], !video.isWatched);
  else if (choice === 'later') library('setWatchLater', video.videoID, !video.watchLater);
  else if (choice === 'playlist') addToPlaylist(video.videoID, anchor);
  else if (choice === 'top' || choice === 'bottom') library('moveItem', playlist.id, video.videoID, choice);
  else if (choice === 'remove') {
    if (await confirm({ title: t('Remove from “{name}”?', { name: playlist.name }), message: video.title, ok: t('Remove'), danger: true })) library('removeItem', playlist.id, video.videoID);
  } else if (choice === 'only') choose({ scope: { type: 'channel', value: video.channelID }, playlistID: null });
  else if (choice === 'channelWatched') library('markAllWatched', { type: 'channel', value: video.channelID });
  else if (choice === 'folder') moveToFolder(video.channelID, anchor);
  else if (choice === 'forget') library('removeFromHistory', video.videoID);
  else if (choice === 'youtube') window.open(youtubeLink(video.videoID), '_blank', 'noopener,noreferrer');
}

export { addToPlaylist };
