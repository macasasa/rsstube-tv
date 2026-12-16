// Server Downloads on the TV: what the home server holds and what is still to come,
// and the lines a video's and a playlist's menu get. Shown only to a profile the
// server offers downloads to (`state.mayDownload`): never a kid's, never on this
// device's own library. The folder, the limits and the downloader are set on the
// server's page.

import { h, t, plural, library, icon, thumbnail } from './base.js';
import { page, menu, confirm, toast } from './dialogs.js';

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
    busy: t('YouTube asked for a break. Downloads go on at {time}.', { time: holds.until ? time(holds.until) : '' }), noFolder: t('The server\'s folder for videos isn\'t there. Downloads wait.') }[holds.reason] || null;
}

const percent = (video) => (video.total ? `${Math.floor(video.done / video.total * 100)}%` : '…');

// 16 MB/s, as each language writes it.
const speed = (bytes) => new Intl.NumberFormat(document.documentElement.lang, { style: 'unit', unit: 'megabyte-per-second', unitDisplay: 'short', maximumFractionDigits: bytes < 1e7 ? 1 : 0 }).format(bytes / 1e6);

// What the one being downloaded is doing. An older downloader says no step and no speed.
function doing(video) {
  if (video.step === 'asking') return t('Asking YouTube about it');
  if (video.step === 'finishing') return t('Saving');
  return [t('Downloading'), video.total ? t('{done} of {total}', { done: size(video.done), total: size(video.total) }) : null, video.speed ? speed(video.speed) : null].filter(Boolean).join(' · ');
}

// The short pause between two videos, said so nobody thinks it is stuck.
const pauseText = (list) => (list.nextIn ? t('Next video in {n} s', { n: Math.ceil(list.nextIn / 1000) }) : '');

function stateText(video) {
  if (video.state === 'onServer') return size(video.size);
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
    { label: t('Keep Downloaded'), value: 'keepDownloaded', icon: 'server', checked: playlist.keepsDownloaded, detail: t('Also downloads what is added later') }
  ];
}

// Does what one of those lines says. True when the choice was one of them.
export async function actOn(choice, { video, playlist }) {
  if (choice === 'download') {
    const answer = video ? await library('download', [video.videoID]) : await library('downloadPlaylist', playlist.id);
    toast(answer.error ? t('That isn\'t allowed.') : t('Added to Server Downloads.'));
  } else if (choice === 'keepDownloaded') {
    await library('setKeepsDownloaded', playlist.id, !playlist.keepsDownloaded);
    toast(playlist.keepsDownloaded ? t('New videos in this playlist aren\'t downloaded any more.') : t('This playlist is kept downloaded.'));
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

export async function openDownloads(play) {
  let shown = null, api = null;
  const stateOf = (list) => JSON.stringify([list.holds, (list.videos || []).map((video) => [video.videoID, video.state, video.reason, video.isKept])]);
  const lineOf = (video) => [stateText(video), video.channelTitle, video.isKept ? null : t('kept by someone else')].filter(Boolean).join(' · ');
  // How far it is, written into the rows that are there.
  const write = (list) => {
    const pause = document.querySelector('.page [data-id="pause"]');
    if (pause) pause.textContent = pauseText(list);
    for (const video of list.videos || []) {
      const row = video.state === 'downloading' && document.querySelector(`.page [data-id="${CSS.escape(video.videoID)}"]`);
      if (!row || !row.querySelector('.row-bar')) continue;
      row.querySelector('.value').textContent = percent(video);
      row.querySelector('small').textContent = lineOf(video);
      row.querySelector('.row-bar i').style.width = video.total ? `${video.done / video.total * 100}%` : '0';
    }
  };
  // Asked every second while one is on its way: only this screen shows how far it is. A
  // redraw only when something besides that changed, so nothing moves under the focus.
  let timer = null, open = true;
  const look = async () => {
    // A menu is open over it: it waits.
    const covered = () => document.querySelector('#overlays .backdrop');
    const list = api && shown && !covered() ? await library('downloads').catch(() => null) : null;
    if (!open) return;
    if (list && !covered()) { if (stateOf(list) !== shown) await api.refresh(); else write(list); }
    const isMoving = list && (list.nextIn || (list.videos || []).some((video) => video.state === 'downloading'));
    if (open) timer = setTimeout(look, isMoving ? 1000 : 3000);
  };
  timer = setTimeout(look, 1000);
  await page({ title: t('Server Downloads'), build: async (given) => {
    api = given;
    const list = await library('downloads');
    shown = stateOf(list);
    if (list.error) return [{ note: t('That isn\'t allowed.') }];
    const videos = list.videos;
    const there = videos.filter((video) => video.state === 'onServer').length;
    const note = videos.some((video) => ['waiting', 'downloading'].includes(video.state)) ? holdsText(list.holds) : null;
    if (!videos.length) return [{ static: true, label: t('Nothing yet'), detail: t('Open a video\'s or a playlist\'s options and choose Download to Server. It then plays from your server, without YouTube.') }];
    return [
      { note: [t('{n} of {total} on the server', { n: there, total: videos.length }), list.limit ? t('{used} of {limit} used', { used: size(list.used), limit: size(list.limit) }) : null].filter(Boolean).join(' · ') },
      note ? { note } : null,
      { note: pauseText(list), id: 'pause' },
      ...videos.map((video) => ({ id: video.videoID, label: video.title, leading: h('span.thumb.small', thumbnail(video)),
        detail: lineOf(video), bar: video.state === 'downloading',
        value: video.state === 'downloading' ? percent(video) : undefined, onSelect: () => videoMenu(video, play, given) }))
    ];
  } });
  open = false;
  clearTimeout(timer);
}

async function videoMenu(video, play, api) {
  const inLibrary = video.state === 'onServer' ? await library('videoDTO', video.videoID) : null;
  const choice = await menu({ title: video.title, message: [stateText(video), video.channelTitle].filter(Boolean).join(' · '), items: [
    inLibrary ? { label: t('Play'), value: 'play', icon: 'play' } : null,
    video.isKept && ['failed', 'missing'].includes(video.state) ? { label: t('Try Again'), value: 'again', icon: 'refresh' } : null,
    video.isKept ? { label: t('Remove from Server'), value: 'remove', icon: 'trash', danger: true } : null,
    { label: t('Done'), value: null }
  ] });
  if (choice === 'play') { api.close(); play(video.videoID); return false; }
  if (choice === 'again') await library('download', [video.videoID]);
  if (choice === 'remove') await remove(video);
  return true;
}
