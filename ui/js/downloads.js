// Activity on the TV: what the home server is doing, what waits and what it holds,
// and the lines a video's and a playlist's menu get. Shown only to a profile the
// server offers downloads to (`state.mayDownload`): never a kid's, never on this
// device's own library. The folder, the limits and the downloader are set on the
// server's page.

import { h, t, plural, library, icon, thumbnail } from './base.js';
import { page, closePages, menu, confirm, toast } from './dialogs.js';

// The qualities a download can have. Above 1080p a second, sharper file is kept beside
// the one every app plays.
export const QUALITIES = [[4320, t('Best Available')], [2160, '4K'], [1440, '2K'], [1080, '1080p'], [720, '720p'], [480, '480p']];
const qualityOf = (height) => (QUALITIES.find(([value]) => value === height) || [0, t('The Server\'s Own')])[1];
// Said of a file only when it is sharper than usual.
const sharpness = (height) => (height > 2160 ? '8K' : height > 1440 ? '4K' : height > 1080 ? '2K' : null);

// Why one video isn't there yet, or won't be.
const WHY = {
  update: t('Waiting for a downloader update'), full: t('Waiting for room on the server'), later: t('Not out yet, or live now'), offline: t('No connection. Trying again soon.'),
  busy: t('Waiting for YouTube'), workerDisk: t('The downloader\'s disk is full'), gone: t('Private, or not on YouTube any more'), signIn: t('YouTube wants a sign-in for it'),
  members: t('For the channel\'s members only'), unplayable: t('No version that every app plays'), tool: t('It didn\'t work')
};

const size = (bytes) => new Intl.NumberFormat(document.documentElement.lang, bytes >= 1e9 ? { style: 'unit', unit: 'gigabyte', unitDisplay: 'short', maximumFractionDigits: 1 }
  : { style: 'unit', unit: 'megabyte', unitDisplay: 'short', maximumFractionDigits: 0 }).format(bytes / (bytes >= 1e9 ? 1e9 : 1e6));
const time = (at) => new Intl.DateTimeFormat(document.documentElement.lang, { hour: 'numeric', minute: '2-digit' }).format(at);

// Why nothing is being downloaded at all, or null.
function holdsText(holds) {
  if (!holds) return null;
  return { noWorker: t('No downloader is connected. Downloads wait until one is.'), full: t('There is no room for more. Downloads wait.'),
    busy: t('YouTube asked for a break. Downloads go on at {time}.', { time: holds.until ? time(holds.until) : '' }), noFolder: t('The server\'s folder for videos isn\'t there. Downloads wait.'), stopped: t('Downloads are paused.') }[holds.reason] || null;
}

const percent = (video) => (video.total ? `${Math.floor(video.done / video.total * 100)}%` : '…');

// 16 MB/s, as each language writes it.
const speed = (bytes) => new Intl.NumberFormat(document.documentElement.lang, { style: 'unit', unit: 'megabyte-per-second', unitDisplay: 'short', maximumFractionDigits: bytes < 1e7 ? 1 : 0 }).format(bytes / 1e6);

// What the one being downloaded is doing. An older downloader says no step and no speed.
function doing(video) {
  if (video.step === 'asking') return t('Asking YouTube about it');
  if (video.step === 'finishing') return t('Saving');
  // An imported original being made into the file every app plays.
  if (video.step === 'converting') return [t('Converting'), video.total ? t('{done} of {total}', { done: size(video.done), total: size(video.total) }) : null].filter(Boolean).join(' · ');
  return [video.step === 'sharper' ? t('Downloading the sharper version') : t('Downloading'), video.total ? t('{done} of {total}', { done: size(video.done), total: size(video.total) }) : null, video.speed ? speed(video.speed) : null].filter(Boolean).join(' · ');
}

// The short pause between two videos, said so nobody thinks it is stuck.
const pauseText = (list) => (list.nextIn ? t('Next video in {n} s', { n: Math.ceil(list.nextIn / 1000) }) : '');

function stateText(video) {
  if (video.state === 'onServer') return [sharpness(video.height), size(video.size)].filter(Boolean).join(' · ');
  if (video.state === 'missing') return t('file missing');
  if (video.state === 'downloading') return doing(video);
  return WHY[video.reason] || (video.state === 'failed' ? WHY.tool : t('Waiting'));
}

// ---- What a menu offers

export function videoItem(state, video) {
  if (!state.mayDownload || video.isOlder) return null;
  if (!video.isKept) return { label: t('Download to Server'), value: 'download', icon: 'download', detail: video.onServer ? t('It is there already: this keeps it there') : null };
  return { label: t('Remove from Server'), value: 'undownload', icon: 'trash', detail: video.onServer ? t('On the server') : video.download === 'failed' ? t('The download didn\'t work') : t('Waiting') };
}

export function playlistItems(state, playlist) {
  if (!state.mayDownload) return [];
  return [
    playlist.count > playlist.kept ? { label: t('Download to Server'), value: 'download', icon: 'download', detail: plural(playlist.count - playlist.kept, '{n} video', '{n} videos') } : null,
    { label: t('Keep Downloaded'), value: 'keepDownloaded', icon: 'server', checked: playlist.keepsDownloaded, detail: t('Also downloads what is added later') },
    // A server before 0.12.0 has one quality for all.
    playlist.downloadQuality === undefined ? null : { label: t('Download Quality'), value: 'downloadQuality', icon: 'quality', detail: qualityOf(playlist.downloadQuality) }
  ];
}

// Does what one of those lines says. True when the choice was one of them.
export async function actOn(choice, { video, playlist }) {
  if (choice === 'download') {
    const answer = video ? await library('download', [video.videoID]) : await library('downloadPlaylist', playlist.id);
    toast(answer.error ? t('That isn\'t allowed.') : t('On its way to the server'));
  } else if (choice === 'keepDownloaded') {
    await library('setKeepsDownloaded', playlist.id, !playlist.keepsDownloaded);
    toast(playlist.keepsDownloaded ? t('New videos in this playlist aren\'t downloaded any more.') : t('This playlist is kept downloaded.'));
  } else if (choice === 'downloadQuality') {
    const height = await menu({ title: t('Download Quality'), message: t('For this playlist. Above 1080p a second, larger file is kept beside the first. Videos that are already there get it too.'), selected: playlist.downloadQuality,
      items: [[0, t('The Server\'s Own')], ...QUALITIES].map(([value, label]) => ({ label, value, checked: value === playlist.downloadQuality })) });
    if (typeof height === 'number' && height !== playlist.downloadQuality) await library('setDownloadQuality', playlist.id, height);
  } else if (choice === 'undownload') await remove(video);
  else return false;
  return true;
}

async function remove(video) {
  if (video.onServer && !(await confirm({ title: t('Remove from the server?'),
    message: t('“{title}” stays in your library and plays from YouTube. The file is deleted once nobody else keeps it.', { title: video.title }), ok: t('Remove'), danger: true }))) return;
  await library('removeDownloads', [video.videoID]);
}

// "34 of 40 on the server", for a playlist's line under its name.
export const playlistNote = (playlist) => (playlist.kept || playlist.onServer ? t('{n} of {total} on the server', { n: playlist.onServer, total: playlist.count }) : null);

// The mark on a picture: there, or on its way.
export function badge(video) {
  if (video.onServer) return h('span.held', { title: t('On the server') }, icon('server'));
  return ['waiting', 'downloading'].includes(video.download) ? h('span.held.coming', { title: t('On its way to the server') }, icon('download')) : null;
}

// ---- The screen

const lineOf = (video) => [stateText(video), video.channelTitle, video.isKept ? null : t('kept by someone else')].filter(Boolean).join(' · ');
const groupName = (group) => group.name || t('Other Videos');
const groupIcon = (group) => (group.id === null ? 'stack' : group.isMusic ? 'music' : 'playlist');
// Everything but how far the one on its way is: what makes the page another one.
const stateOf = (list) => JSON.stringify(list, (key, value) => (['step', 'done', 'total', 'speed', 'nextIn', 'used'].includes(key) && typeof value !== 'object' ? undefined : value));

// How far it is, written into the rows that are there.
function write(list) {
  const pause = document.querySelector('.page:last-of-type [data-id="pause"]');
  if (pause) pause.textContent = pauseText(list);
  for (const video of list.now) {
    const row = document.querySelector(`.page:last-of-type [data-id="${CSS.escape(video.videoID)}"]`);
    if (!row || !row.querySelector('.row-bar')) continue;
    row.querySelector('.value').textContent = percent(video);
    row.querySelector('small').textContent = lineOf(video);
    row.querySelector('.row-bar i').style.width = video.total ? `${video.done / video.total * 100}%` : '0';
  }
}

// A page of what the server is doing, kept up to date while it is the one on top: asked
// every second while a video is on its way, since only this screen shows how far it is. A
// redraw only when something besides that changed, so nothing moves under the focus.
// `rows(list, api)` makes it, or null when there is nothing left of it.
async function livePage(title, rows) {
  let shown = null, api = null, open = true, timer = null;
  const root = () => document.querySelector('#overlays > :last-child');
  let own = null;
  const ask = () => library('activity').catch(() => ({ error: 'old' }));
  const look = async () => {
    // A menu or another page is open over it: it waits.
    const onTop = () => own && root() === own;
    const list = shown && onTop() ? await ask() : null;
    if (!open) return;
    if (list && !list.error && onTop()) { if (stateOf(list) !== shown) await api.refresh(); else write(list); }
    if (open) timer = setTimeout(look, list && !list.error && (list.nextIn || list.now.length) ? 1000 : 3000);
  };
  timer = setTimeout(look, 1000);
  await page({ title, build: async (given) => {
    api = given;
    own = own || root();
    const list = await ask();
    // The app updates itself, the server when someone does it: it may be older.
    if (list.error) return [{ note: list.error === 'notAllowed' ? t('That isn\'t allowed.') : t('Update RSSTube on your server to see this.') }];
    shown = stateOf(list);
    const made = rows(list, given);
    if (!made) { given.close(); return []; }
    return made;
  } });
  open = false;
  clearTimeout(timer);
}

export async function openActivity(play) {
  const videoRow = (video) => ({ id: video.videoID, label: video.title, leading: h('span.thumb.small', thumbnail(video)), detail: lineOf(video), bar: video.state === 'downloading',
    value: video.state === 'downloading' ? percent(video) : undefined, onSelect: () => videoMenu(video, play) });
  const groupRow = (section) => (group) => ({ id: `${section}:${group.id}`, label: groupName(group), icon: groupIcon(group), next: true, value: String(group.videos.length),
    detail: section === 'waiting' ? t('{n} of {total} on the server', { n: group.there, total: group.total }) : size(group.size), onSelect: () => openGroup(section, group) });
  // A few videos are shown as they are; more, a line for each playlist.
  const groups = (section, list) => (list[section].reduce((sum, group) => sum + group.videos.length, 0) <= 5 ? list[section].flatMap((group) => group.videos).map(videoRow) : list[section].map(groupRow(section)));

  const openGroup = (section, { id, ...first }) => livePage(groupName({ id, ...first }), (list, api) => {
    const group = list[section].find((item) => item.id === id);
    if (!group) return null;
    const own = group.videos.filter((video) => video.isKept).map((video) => video.videoID);
    return [
      { note: [plural(group.videos.length, '{n} video', '{n} videos'), section === 'waiting' ? t('Waiting') : size(group.size)].join(' · ') },
      ...group.videos.map(videoRow),
      own.length ? { heading: '' } : null,
      own.length ? { id: 'remove-all', label: section === 'waiting' ? t('Don\'t Download These') : t('Remove All from Server'), icon: 'trash', danger: true, onSelect: async () => {
        if (!(await confirm({ title: plural(own.length, 'Remove {n} video from the server?', 'Remove {n} videos from the server?'),
          message: t('They stay in your library and play from YouTube. A file is deleted once nobody else keeps it.'), ok: t('Remove'), danger: true }))) return false;
        await library('removeDownloads', own);
        api.close();
        return false;
      } } : null
    ];
  });

  await livePage(t('Activity'), (list) => {
    const waits = list.waiting.length > 0, any = waits || list.now.length || list.attention.length || list.there.length;
    if (!any) return [{ static: true, label: t('Nothing yet'), detail: t('Open a video\'s or a playlist\'s options and choose Download to Server. It then plays from your server, without YouTube.') }];
    const note = waits || list.now.length ? holdsText(list.holds) : null;
    return [
      list.limit ? { note: t('{used} of {limit} used', { used: size(list.used), limit: size(list.limit) }) } : null,
      waits || list.now.length ? { heading: t('Now') } : null,
      ...list.now.map(videoRow),
      note ? { note } : null,
      { note: pauseText(list), id: 'pause' },
      list.mayStop && (waits || list.isStopped) ? { id: 'stop', label: list.isStopped ? t('Resume Downloads') : t('Pause Downloads'), icon: list.isStopped ? 'play' : 'pause',
        detail: list.isStopped ? null : t('The video on its way is finished first.'), onSelect: async () => { await library('stopDownloads', !list.isStopped); } } : null,
      list.attention.length ? { heading: t('Needs Attention') } : null,
      ...list.attention.map(videoRow),
      list.attention.filter((video) => video.isKept).length > 1 ? { id: 'again', label: t('Try All Again'), icon: 'refresh', onSelect: async () => { await library('tryDownloadsAgain'); } } : null,
      waits ? { heading: t('Waiting') } : null,
      ...groups('waiting', list),
      list.there.length ? { heading: t('On the Server') } : null,
      ...groups('there', list)
    ];
  });
}

// One line for the side menu while something is going on, or needs someone: null else.
export function sideLine({ activity, mayDownload }) {
  if (!mayDownload || !activity) return null;
  const left = activity.downloading + activity.waiting;
  if (left) return { label: t('Downloading'), icon: 'download', count: left };
  return activity.failed ? { label: t('Needs Attention'), icon: 'info', count: activity.failed } : null;
}

async function videoMenu(video, play) {
  const inLibrary = video.state === 'onServer' ? await library('videoDTO', video.videoID) : null;
  const choice = await menu({ title: video.title, message: [stateText(video), video.channelTitle].filter(Boolean).join(' · '), items: [
    inLibrary ? { label: t('Play'), value: 'play', icon: 'play' } : null,
    video.isKept && ['failed', 'missing'].includes(video.state) ? { label: t('Try Again'), value: 'again', icon: 'refresh' } : null,
    video.isKept ? { label: t('Remove from Server'), value: 'remove', icon: 'trash', danger: true } : null,
    { label: t('Done'), value: null }
  ] });
  if (choice === 'play') { closePages(); play(video.videoID); return false; }
  if (choice === 'again') await library('download', [video.videoID]);
  if (choice === 'remove') await remove(video);
  return true;
}
