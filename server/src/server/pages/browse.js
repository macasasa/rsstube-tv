// The library in a browser: the side menu (profile, search, lists, playlists,
// folders) and beside it the videos of whichever is chosen. The same calls and the
// same answers as the TV's main screen; what a list holds and in which order is the
// server's business, the page only draws it.

import { h, icon, clock, length, ago, count, library, thumbnail, avatar, youtubeLink, say } from './base.js';
import { menu, confirm, prompt, toast } from './dialogs.js';
import * as gate from './gate.js';

const SHOWS = [
  { id: 'unwatched', label: 'Unwatched', icon: 'inbox' },
  { id: 'watchLater', label: 'Watch Later', icon: 'bookmark' },
  { id: 'history', label: 'History', icon: 'clock' },
  { id: 'all', label: 'All Videos', icon: 'stack' }
];
const GROUPINGS = { channel: 'Group by Channel', folder: 'Group by Folder', none: 'No Groups' };
const LAYOUTS = { shelves: 'Shelves', grid: 'Grid', list: 'List' };
const SORTS = { newest: 'Newest First', oldest: 'Oldest First' };
// A shelf shows this many videos, then a tile that opens the whole channel.
const SHELF_LIMIT = 24;
const PAGE = 120;

let parts;            // {side, content, play, openSettings, showLibrary, isSettings, closeDrawer, refresh, lockChanged}
let state, sidebar, current;
let search = '';
let searchAll = false;
let shown = PAGE;
let searchInput, searchTimer;

export function setup(given) {
  parts = given;
  // Made once and kept, so a redraw of the side menu never takes the typing away.
  searchInput = h('input.search', { type: 'search', placeholder: 'Search titles and channels', 'aria-label': 'Search', autocomplete: 'off', spellcheck: false,
    oninput() {
      clearTimeout(searchTimer);
      searchTimer = setTimeout(() => { search = searchInput.value.trim(); searchAll = false; shown = PAGE; if (parts.isSettings()) parts.showLibrary(); else render(); }, 250);
    },
    onkeydown(event) { if (event.key === 'Escape' && searchInput.value) { searchInput.value = ''; search = ''; render(); } } });
}

export const currentState = () => state;

// Reads the library again and redraws. With `withContent` false only the side menu
// is drawn (Settings is showing beside it).
export async function render(withContent = !parts.isSettings()) {
  const [nextState, nextSidebar, nextList] = await Promise.all([library('state'), library('sidebar'), library('list', { search, searchAll })]);
  for (const answer of [nextState, nextSidebar, nextList]) {
    if (!answer || answer.error) {
      if (answer && answer.error === 'signIn') return;
      parts.content.replaceChildren(h('div.empty', h('h2', 'The library didn\'t open'), h('p', say(answer || {})),
        h('button.primary', { type: 'button', onclick: () => render() }, 'Try Again')));
      return;
    }
  }
  [state, sidebar, current] = [nextState, nextSidebar, nextList];
  // Locking again (by hand, or after two idle minutes) may close Settings: the app decides.
  gate.setProfile(state.profile, () => parts.lockChanged());
  drawSide();
  if (withContent) drawContent();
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
  const onLibrary = !parts.isSettings();
  const items = [h('div.brand', h('span.mark'), 'RSSTube')];
  items.push(sideItem(profile.name || 'My Profile', 'user', { key: 'profile', leading: avatar(profile.name || 'R', profile.id), onclick: (event) => switchProfile(event.currentTarget) }));
  if (profile.showsSearch) items.push(searchInput);

  items.push(h('div.side-heading', 'Lists'));
  for (const show of SHOWS) {
    // A kid profile only has the lists a parent allowed.
    if (options && !options.show.includes(show.id)) continue;
    items.push(sideItem(show.label, show.icon, {
      key: 'show:' + show.id,
      selected: onLibrary && !search && !filter.playlistID && !filter.scope && filter.show === show.id,
      number: show.id === 'unwatched' ? sidebar.counts.unwatched : show.id === 'watchLater' ? sidebar.counts.watchLater : null,
      onclick: () => choose({ show: show.id, playlistID: null, scope: null })
    }));
  }
  if (sidebar.playlists.length) {
    items.push(h('div.side-heading', 'Playlists'));
    for (const playlist of sidebar.playlists) {
      items.push(sideItem(playlist.name, playlist.kind === 'music' ? 'music' : 'playlist', {
        key: 'playlist:' + playlist.id, selected: onLibrary && !search && filter.playlistID === playlist.id, number: playlist.count,
        onclick: () => choose({ playlistID: playlist.id })
      }));
    }
  }
  if (sidebar.folders.length) {
    items.push(h('div.side-heading', 'Folders'));
    for (const folder of sidebar.folders) {
      items.push(sideItem(folder, 'folder', {
        key: 'folder:' + folder,
        selected: onLibrary && !search && !filter.playlistID && filter.scope && filter.scope.type === 'folder' && filter.scope.value === folder,
        onclick: () => choose({ playlistID: null, scope: { type: 'folder', value: folder } })
      }));
    }
  }
  items.push(h('div.side-spacer'));
  items.push(sideItem('Refresh', 'refresh', { key: 'refresh', onclick: () => parts.refresh(true) }));
  items.push(sideItem('Settings', 'gear', { key: 'settings', selected: !onLibrary, onclick: () => parts.openSettings() }));
  if (profile.isKid) {
    // One button says whether the kid profile is locked. Unlocked, it stands out,
    // so nobody leaves it open without seeing it.
    items.push(sideItem(gate.isUnlocked() ? 'Unlocked: Lock Now' : 'Locked', gate.isUnlocked() ? 'unlock' : 'lock', {
      key: 'lock', selected: gate.isUnlocked(), onclick: () => (gate.isUnlocked() ? gate.lock() : gate.requireParent())
    }));
  }
  const keep = parts.side.scrollTop;
  parts.side.replaceChildren(...items);
  parts.side.scrollTop = keep;
}

async function choose(patch) {
  search = ''; searchAll = false; shown = PAGE;
  searchInput.value = '';
  parts.closeDrawer();
  await library('setFilter', patch);
  if (parts.isSettings()) { parts.showLibrary(); } else { await render(); parts.content.scrollTop = 0; }
  // A followed playlist is read again when it's opened, at most every 10 minutes.
  if (patch.playlistID) library('refreshPlaylist', patch.playlistID, 10 * 60 * 1000);
}

async function switchProfile(anchor) {
  if (state.profiles.length < 2) { toast('There is one profile. Profiles are made in the TV app for now.'); return; }
  const choice = await menu({ title: 'Profiles', anchor, items: state.profiles.map((profile) => ({
    label: profile.name || 'My Profile', value: profile.id, icon: 'user', checked: profile.id === state.profile.id, detail: profile.isKid ? 'Kid profile' : null })) });
  if (!choice || choice === state.profile.id) return;
  // Out of a kid profile only with a parent's say.
  if (!(await gate.requireParent())) return;
  await library('switchProfile', choice);
  search = ''; searchInput.value = '';
  await render();
}

// ---- The videos

const isMusic = () => !!(current && current.playlist && current.playlist.kind === 'music');

function title() {
  const filter = current.filter;
  if (search) return 'Search';
  if (current.playlist) return current.playlist.name;
  const show = SHOWS.find((item) => item.id === filter.show).label;
  return current.scopeTitle ? `${current.scopeTitle} · ${show}` : show;
}

function subtitle() {
  if (search) return current.total ? `${count(current.total, 'video', 'videos')} for “${search}”` : `Nothing found for “${search}”`;
  if (current.playlist) {
    const playlist = current.playlist;
    const number = playlist.kind === 'music' ? count(playlist.count, 'song', 'songs') : count(playlist.count, 'video', 'videos');
    return playlist.duration ? `${number} · ${length(playlist.duration)}` : number;
  }
  return count(current.total, 'video', 'videos');
}

function chip(label, iconName, onclick, isOn = false) {
  return h('button.chip' + (isOn ? '.on' : ''), { type: 'button', onclick, 'aria-pressed': isOn ? 'true' : null }, iconName ? icon(iconName) : null, label);
}

// A drop-down for one of the list's options, with only the choices a kid may have.
function picker(section, labels, key) {
  const options = state.profile.listOptions;
  const allowed = Object.keys(labels).filter((value) => !options || options[section].includes(value));
  if (allowed.length < 2) return null;
  const select = h('select.picker', { 'aria-label': { grouping: 'Group by', layout: 'Layout', sort: 'Sort' }[key],
    async onchange() { await library('setFilter', { [key]: select.value }); render(); } },
  allowed.map((value) => h('option', { value, selected: current.filter[key] === value }, labels[value])));
  return select;
}

function drawContent() {
  const filter = current.filter;
  const head = h('header.content-head', h('div.titles', h('h1', title()), h('p', subtitle())));
  const tools = h('div.tools');
  const plain = ['history', 'watchLater'].includes(filter.show);

  if (search) {
    if (filter.playlistID) {
      tools.append(chip('This Playlist', null, () => { searchAll = false; render(); }, !searchAll),
        chip('All Videos', null, () => { searchAll = true; render(); }, searchAll));
    }
    tools.append(chip('Clear Search', 'close', () => { search = ''; searchAll = false; searchInput.value = ''; render(); }));
  } else if (current.playlist) {
    playlistTools(tools, current.playlist);
  } else {
    if (filter.scope) tools.append(chip('Show All Channels', 'close', () => choose({ scope: null })));
    // A kid's option with one choice left has no drop-down (null), and append
    // would write a null out as the word "null".
    tools.append(...[!plain && picker('grouping', GROUPINGS, 'grouping'), picker('layout', LAYOUTS, 'layout'), !plain && picker('sort', SORTS, 'sort')].filter(Boolean));
    if (filter.show === 'unwatched' && current.total && gate.allowsChanges()) {
      tools.append(chip('Mark All as Watched', 'checkCircle', async () => {
        const where = current.scopeTitle || 'every channel';
        if (await confirm({ title: 'Mark All as Watched?', message: `${count(current.total, 'video', 'videos')} in ${where}.`, ok: 'Mark as Watched' })) {
          await library('markAllWatched', filter.scope);
        }
      }));
    }
    if (filter.show === 'history' && current.total && !gate.isKid()) {
      tools.append(chip('Clear History', 'trash', async () => {
        if (await confirm({ title: 'Clear History?', message: 'Watched marks and resume positions stay.', ok: 'Clear History', danger: true })) await library('clearHistory');
      }));
    }
  }
  head.appendChild(tools);

  const body = h('div.sections');
  // Shelves are rows of groups; a list without groups (a playlist, a search, Watch
  // Later) shows as a grid instead of one long row.
  const grouped = current.sections.some((section) => section.title || section.channelID);
  const layout = filter.layout === 'shelves' && (current.playlist || search || !grouped) ? 'grid' : filter.layout;
  let budget = shown;
  for (const section of current.sections) {
    if (budget <= 0) break;
    const element = h('section.section');
    const isShelf = layout === 'shelves';
    const limit = isShelf ? SHELF_LIMIT : budget;
    if (section.title || section.channelID || (section.folder !== undefined && section.folder !== null)) {
      const all = section.channelID ? { scope: { type: 'channel', value: section.channelID }, grouping: 'none' } : { scope: { type: 'folder', value: section.folder }, grouping: 'channel' };
      element.appendChild(h('h2.section-title',
        section.channelID ? avatar(section.title, section.channelID, section.avatarURL) : icon('folder'),
        h('span', section.title || 'No Folder'), h('span.count', String(section.videos.length)),
        isShelf && section.videos.length > limit ? h('button.link', { type: 'button', onclick: () => choose(all) }, `Show all ${section.videos.length}`) : null));
    }
    const row = h('div.' + (isShelf ? 'shelf' : layout === 'list' ? 'rows' : 'grid'));
    section.videos.slice(0, limit).forEach((video, index) => row.appendChild(videoCard(video, layout === 'list', index)));
    if (!isShelf) budget -= Math.min(section.videos.length, limit);
    element.appendChild(row);
    body.appendChild(element);
  }
  if (budget <= 0 && current.total > shown) {
    body.appendChild(h('button.more-button', { type: 'button', onclick() { shown += PAGE; drawContent(); } }, 'Show More'));
  }
  if (!current.sections.length) body.appendChild(emptyState());
  const keep = parts.content.scrollTop;
  parts.content.replaceChildren(head, body);
  parts.content.scrollTop = keep;
}

function playlistTools(tools, playlist) {
  if (!playlist.count) return;
  tools.append(chip('Play', 'play', () => {
    const videos = current.sections[0].videos;
    // In order, Play starts at the top; shuffled, at a random video.
    const start = playlist.shuffles ? videos[Math.floor(Math.random() * videos.length)] : videos[0];
    parts.play(start.videoID, { playlistID: playlist.id });
  }, true));
  if (gate.allowsChanges()) {
    tools.append(chip(playlist.shuffles ? 'Shuffled' : 'In Order', 'shuffle', () => library('setPlaylistSettings', playlist.id, { shuffles: !playlist.shuffles }), playlist.shuffles));
    const next = { off: 'all', all: 'one', one: 'off' }[playlist.repeatMode];
    tools.append(chip({ off: 'Repeat Off', all: 'Repeat All', one: 'Repeat One' }[playlist.repeatMode], 'repeat',
      () => library('setPlaylistSettings', playlist.id, { repeatMode: next }), playlist.repeatMode !== 'off'));
  }
}

function badges(video) {
  const music = isMusic();
  const progress = !music && video.position > 0 && video.duration ? h('span.progress', h('i')) : null;
  // A resume position shows as a bar along the bottom of the picture.
  if (progress) progress.firstChild.style.width = `${Math.min(100, video.position / video.duration * 100)}%`;
  return [
    video.duration ? h('span.duration', clock(video.duration)) : null,
    progress,
    !music && video.isWatched ? h('span.watched', { title: 'Watched' }, icon('check')) : null
  ];
}

function meta(video) {
  const parts = [];
  const grouped = current.filter.grouping === 'channel' && !current.playlist && !search && !['history', 'watchLater'].includes(current.filter.show);
  if (!grouped || current.filter.scope) parts.push(video.channelTitle);
  if (current.filter.show === 'history' && !current.playlist && !search) parts.push(ago(video.lastPlayedAt));
  else if (video.publishedAt && !isMusic()) parts.push(ago(video.publishedAt));
  if (video.isMembersOnly) parts.push('Members only');
  return parts.filter(Boolean).join(' · ');
}

const allowsWatchLater = () => { const options = state.profile.listOptions; return !options || options.show.includes('watchLater'); };

// A video: its picture and title play it; the two quick buttons on the picture
// mark it watched and save it for later; ⋯ has the rest.
function videoCard(video, isRow, index) {
  const fresh = !isMusic() && !video.isWatched;
  const quick = h('span.quick',
    !isMusic() ? h('button.round', { type: 'button', title: video.isWatched ? 'Mark as Unwatched' : 'Mark as Watched', 'aria-pressed': video.isWatched ? 'true' : 'false',
      onclick: (event) => { event.stopPropagation(); library('setWatched', [video.videoID], !video.isWatched); } }, icon('check')) : null,
    allowsWatchLater() ? h('button.round', { type: 'button', title: video.watchLater ? 'Remove from Watch Later' : 'Watch Later', 'aria-pressed': video.watchLater ? 'true' : 'false',
      onclick: (event) => { event.stopPropagation(); library('setWatchLater', video.videoID, !video.watchLater); } }, icon('bookmark', video.watchLater)) : null);
  const play = () => open(video);
  return h('article.video' + (isRow ? '.line' : '.tile') + (fresh ? '.fresh' : ''), { dataset: { key: video.videoID } },
    isRow && current.playlist ? h('span.position', String(index + 1)) : null,
    h('div.thumb', h('button.thumb-play', { type: 'button', onclick: play, 'aria-label': `Play ${video.title}` }, thumbnail(video.videoID)), badges(video), quick),
    h('div.text',
      h('button.title', { type: 'button', onclick: play, title: video.title }, video.title),
      h('span.meta', meta(video))),
    h('button.round.more', { type: 'button', title: 'More', 'aria-label': 'More', onclick: (event) => videoMenu(video, event.currentTarget) }, icon('more')));
}

function emptyState() {
  const filter = current.filter;
  const box = h('div.empty');
  const tell = (headline, text, label, onclick) => {
    box.append(h('h2', headline), h('p', text));
    if (label) box.append(h('button.primary', { type: 'button', onclick }, label));
  };
  if (search) tell('Nothing Found', 'Search looks through titles and channel names.', 'Clear Search', () => { search = ''; searchInput.value = ''; render(); });
  else if (current.playlist) tell('No Videos Yet', 'Open a video\'s ⋯ menu and choose Add to Playlist.');
  else if (!state.hasChannels) tell('No Channels Yet', 'Add channels in the TV app, or bring them from another reader as an OPML file in Settings.', 'Open Settings', () => parts.openSettings());
  else if (filter.scope) tell('Nothing Here', `Showing only ${current.scopeTitle}.`, 'Show All Channels', () => choose({ scope: null }));
  else if (filter.show === 'unwatched') tell('All Caught Up', 'New videos from your channels appear here.', 'Refresh', () => parts.refresh(true));
  else if (filter.show === 'watchLater') tell('Nothing Saved', 'Save a video with its bookmark button.');
  else if (filter.show === 'history') tell('No History Yet', 'Videos you play appear here.');
  else tell('No Videos', 'Refresh to look for new videos.', 'Refresh', () => parts.refresh(true));
  return box;
}

// ---- Acting on a video

// Opening a video from a playlist plays the rest after it, and so does Watch Later.
function open(video, fromStart = false) {
  const filter = current.filter;
  const source = current.playlist && !(search && searchAll) ? { playlistID: current.playlist.id }
    : (!search && filter.show === 'watchLater' && !filter.playlistID ? { watchLater: true } : null);
  parts.play(video.videoID, source, fromStart);
}

async function videoMenu(video, anchor) {
  const filter = current.filter;
  const playlist = current.playlist && !(search && searchAll) ? current.playlist : null;
  const music = !!playlist && playlist.kind === 'music';
  const canChange = gate.allowsChanges();
  const items = [
    { label: video.position > 0 && !music ? `Resume at ${clock(video.position)}` : 'Play', value: 'play', icon: 'play' },
    video.position > 0 && !music ? { label: 'Play from the Beginning', value: 'restart', icon: 'restart' } : null,
    !music ? { label: video.isWatched ? 'Mark as Unwatched' : 'Mark as Watched', value: 'watched', icon: 'checkCircle' } : null,
    allowsWatchLater() ? { label: video.watchLater ? 'Remove from Watch Later' : 'Watch Later', value: 'later', icon: 'bookmark' } : null,
    canChange ? { label: 'Add to Playlist…', value: 'playlist', icon: 'playlistAdd' } : null,
    playlist && canChange ? { heading: playlist.name } : null,
    playlist && canChange && !search ? { label: 'Move to Top', value: 'top', icon: 'up' } : null,
    playlist && canChange && !search ? { label: 'Move to Bottom', value: 'bottom', icon: 'down' } : null,
    playlist && canChange ? { label: 'Remove from Playlist', value: 'remove', icon: 'trash', danger: true } : null,
    video.channelID && !playlist ? { heading: video.channelTitle } : null,
    video.channelID && !playlist && !(filter.scope && filter.scope.type === 'channel') ? { label: 'Show Only This Channel', value: 'only', icon: 'eye' } : null,
    video.channelID && !playlist && canChange ? { label: 'Mark Channel as Watched', value: 'channelWatched', icon: 'check' } : null,
    filter.show === 'history' && !playlist && !search && !gate.isKid() ? { label: 'Remove from History', value: 'forget', icon: 'trash', danger: true } : null,
    // Nothing that leads out of the app is ever offered to a kid, unlocked or not.
    !gate.isKid() ? { label: 'Open on YouTube', value: 'youtube', icon: 'external' } : null
  ];
  const choice = await menu({ title: video.title, message: video.channelTitle, items, anchor });
  if (choice === 'play') open(video);
  else if (choice === 'restart') open(video, true);
  else if (choice === 'watched') library('setWatched', [video.videoID], !video.isWatched);
  else if (choice === 'later') library('setWatchLater', video.videoID, !video.watchLater);
  else if (choice === 'playlist') addToPlaylist(video.videoID);
  else if (choice === 'top' || choice === 'bottom') library('moveItem', playlist.id, video.videoID, choice);
  else if (choice === 'remove') {
    if (await confirm({ title: `Remove from “${playlist.name}”?`, message: video.title, ok: 'Remove', danger: true })) library('removeItem', playlist.id, video.videoID);
  } else if (choice === 'only') choose({ scope: { type: 'channel', value: video.channelID }, playlistID: null });
  else if (choice === 'channelWatched') library('markAllWatched', { type: 'channel', value: video.channelID });
  else if (choice === 'forget') library('removeFromHistory', video.videoID);
  else if (choice === 'youtube') window.open(youtubeLink(video.videoID), '_blank', 'noopener,noreferrer');
}

// Which playlists hold the video, each a switch, and a new one.
export async function addToPlaylist(videoID, anchor = null) {
  if (!(await gate.requireParent())) return;
  const playlists = await library('playlistPicker', videoID);
  if (!Array.isArray(playlists)) return;
  const choice = await menu({ title: 'Add to Playlist', anchor, items: [
    ...playlists.map((playlist) => ({ label: playlist.name, value: playlist.id, icon: playlist.kind === 'music' ? 'music' : 'playlist', checked: playlist.contains })),
    { label: 'New Playlist…', value: '+new', icon: 'playlistAdd' }
  ] });
  if (!choice) return;
  if (choice === '+new') {
    let made = null;
    await prompt({ title: 'New Playlist', ok: 'Create', placeholder: 'Name', check: async (name) => {
      const answer = await library('createPlaylist', name, 'videos', videoID);
      if (answer && answer.error) return answer.error === 'empty' ? 'Type a name.' : 'There\'s already one with this name.';
      made = answer;
      return null;
    } });
    if (made) toast(`Added to “${made.name}”.`);
    return;
  }
  const picked = playlists.find((playlist) => playlist.id === choice);
  await library('toggleItem', choice, videoID);
  toast(picked.contains ? `Removed from “${picked.name}”.` : `Added to “${picked.name}”.`);
}
