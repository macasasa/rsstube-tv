// Server Downloads: what the server holds and what is still to come, for whoever may
// ask for downloads; and in Settings, for an admin, the folder, the limits and the
// downloader. The server decides everything; here it is said in words.

import { h, t, ask, icon, library, say, plural, sentences, fileSize, language, thumbnail } from './base.js';
import { confirm, alert, prompt, toast } from './dialogs.js';
import { toggle, choice } from './profiles.js';

// Why a file in the import folder stays there.
const REASONS = {
  noID: t('Its name needs the video\'s ID in square brackets, like [jNQXAC9IVRw].'),
  notVideo: t('It isn\'t an MP4 video.'),
  codec: t('Not every app plays it. It has to be H.264 with AAC.'),
  indexLast: t('Its index is at the end, so it can\'t start right away. Save it again with “fast start”.'),
  held: t('The server has this already.'),
  noDetails: t('Waiting for YouTube to say what it is.'),
  noVideo: t('The server doesn\'t have the video it belongs to.'),
  unknownKind: t('The server doesn\'t know this kind of file.'),
  unreadable: t('It can\'t be read.')
};

const FOLDER = {
  none: t('This server has no folder for videos. Where it was installed, name one with RSSTUBE_MEDIA.'),
  missing: t('The folder for videos isn\'t there. Is its disk connected? Nothing is changed until it is back, and videos play from YouTube.'),
  refused: t('The server can\'t write to the folder for videos.')
};

// Why one video isn't there yet, or won't be.
const WHY = {
  update: t('Waiting for a downloader update'), full: t('Waiting for room on the server'), later: t('Not out yet, or live now'), offline: t('No connection. Trying again soon.'),
  busy: t('Waiting for YouTube'), workerDisk: t('The downloader\'s disk is full'), gone: t('Private, or not on YouTube any more'), signIn: t('YouTube wants a sign-in for it'),
  members: t('For the channel\'s members only'), unplayable: t('No version that every app plays'), tool: t('It didn\'t work')
};

const time = (at) => new Intl.DateTimeFormat(language, { hour: 'numeric', minute: '2-digit' }).format(at);

// Why nothing is being downloaded at all, or null.
function holdsText(holds) {
  if (!holds) return null;
  return { noWorker: t('No downloader is connected. Downloads wait until one is.'), full: t('There is no room for more. Downloads wait.'),
    busy: t('YouTube asked for a break. Downloads go on at {time}.', { time: holds.until ? time(holds.until) : '' }), noFolder: FOLDER.missing }[holds.reason] || null;
}

// 16 MB/s, as each language writes it.
const speed = (bytes) => new Intl.NumberFormat(language, { style: 'unit', unit: 'megabyte-per-second', unitDisplay: 'short', maximumFractionDigits: bytes < 1e7 ? 1 : 0 }).format(bytes / 1e6);

// What the one being downloaded is doing. An older downloader says no step and no speed.
function doing(video) {
  if (video.step === 'asking') return t('Asking YouTube about it');
  if (video.step === 'finishing') return t('Saving');
  return [t('Downloading'), video.total ? t('{done} of {total}', { done: fileSize(video.done), total: fileSize(video.total) }) : null, video.speed ? speed(video.speed) : null].filter(Boolean).join(' · ');
}

// The short pause between two videos, said so nobody thinks it is stuck.
const pauseText = (list) => (list.nextIn ? t('Next video in {n} s', { n: Math.ceil(list.nextIn / 1000) }) : '');

function stateText(video) {
  if (video.state === 'onServer') return t('On the server');
  if (video.state === 'missing') return t('file missing');
  if (video.state === 'downloading') return doing(video);
  return WHY[video.reason] || (video.state === 'failed' ? WHY.tool : t('Waiting'));
}

// ---- What a menu offers

// A video's own line in its menu, or null when this profile isn't offered downloads.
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
export async function actOn(action, { video, playlist }) {
  if (action === 'download') {
    const answer = video ? await library('download', [video.videoID]) : await library('downloadPlaylist', playlist.id);
    toast(answer && answer.error ? say(answer) : t('Added to Server Downloads.'));
  } else if (action === 'keepDownloaded') {
    await library('setKeepsDownloaded', playlist.id, !playlist.keepsDownloaded);
    toast(playlist.keepsDownloaded ? t('New videos in this playlist aren\'t downloaded any more.') : t('This playlist is kept downloaded.'));
  } else if (action === 'undownload') await remove(video);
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

// ---- The screen

let timer = null;

const lineOf = (video) => [stateText(video), video.channelTitle, video.size ? fileSize(video.size) : null, video.isKept ? null : t('kept by someone else')].filter(Boolean).join(' · ');
// What makes the page another one: everything but how far the one on its way is.
const stateOf = (list) => JSON.stringify([list.holds, list.used, (list.videos || []).map((video) => [video.videoID, video.state, video.reason, video.isKept])]);

// How far it is, written into the rows that are there: nothing is drawn again, so a
// button stays where the pointer is.
function write(page, list) {
  page.querySelector('.pause').textContent = pauseText(list);
  for (const video of list.videos.filter((video) => video.state === 'downloading')) {
    const row = page.querySelector(`[data-id="${CSS.escape(video.videoID)}"]`);
    row.querySelector('small').textContent = lineOf(video);
    row.querySelector('.percent').textContent = video.total ? `${Math.floor(video.done / video.total * 100)}%` : '';
    const bar = row.querySelector('progress');
    if (video.total) { bar.max = video.total; bar.value = video.done; } else bar.removeAttribute('value');
  }
}

export async function draw(container) {
  clearTimeout(timer);
  const list = await library('downloads');
  if (!list || list.error) { container.replaceChildren(h('div.empty', h('h2', t('Server Downloads')), h('p', say(list || {})))); return; }
  const there = list.videos.filter((video) => video.state === 'onServer').length;
  const page = h('div.settings.downloads',
    h('header.content-head', h('div.titles', h('h1', t('Server Downloads')),
      h('p', [t('{n} of {total} on the server', { n: there, total: list.videos.length }), list.limit ? t('{used} of {limit} used', { used: fileSize(list.used), limit: fileSize(list.limit) }) : null].filter(Boolean).join(' · ')), h('p.pause', { role: 'status' }))));
  const waits = list.videos.some((video) => ['waiting', 'downloading'].includes(video.state));
  if (waits && holdsText(list.holds)) page.append(h('section', h('p.message', holdsText(list.holds))));
  if (!list.videos.length) page.append(h('section', h('p', t('Nothing yet. Open a video\'s or a playlist\'s ⋯ menu and choose Download to Server. It then plays from your server, without YouTube.'))));
  else page.append(h('section.rows', list.videos.map((video) => h('div.row', { dataset: { id: video.videoID } },
    h('span.thumb.small', thumbnail(video)),
    h('span.name', h('span', video.title), h('small', lineOf(video)),
      video.state === 'downloading' ? h('progress') : null),
    video.state === 'downloading' ? h('span.percent') : null,
    video.isKept ? h('div.buttons',
      video.state === 'failed' || video.state === 'missing' ? h('button.small', { type: 'button', onclick: () => library('download', [video.videoID]) }, t('Try Again')) : null,
      h('button.small.danger', { type: 'button', onclick: () => remove(video) }, t('Remove'))) : null))));
  write(page, list);
  container.replaceChildren(page);
  // How far it is comes by asking, every second while one is on its way: only this screen
  // shows it. A page nobody looks at doesn't ask.
  const look = async () => {
    if (!page.isConnected) return;
    const idle = document.hidden || document.querySelector('dialog[open]');
    const next = idle ? null : await library('downloads');
    if (!page.isConnected) return;
    if (next && !next.error) {
      if (stateOf(next) !== stateOf(list)) { if (!document.querySelector('dialog[open]')) return draw(container); } else write(page, next);
    }
    timer = setTimeout(look, next && (next.nextIn || next.videos.some((video) => video.state === 'downloading')) ? 1000 : 3000);
  };
  if (waits) timer = setTimeout(look, 1000);
}

// ---- Settings, for an admin

export async function section(again) {
  const box = h('section', h('h2', t('Server Downloads')));
  const [status, files] = await Promise.all([ask('GET', '/api/admin/downloads'), ask('GET', '/api/admin/media')]);
  if (status.error) { box.append(h('p.message.bad', say(status))); return box; }
  if (status.folder !== 'ready') { box.append(h('p', FOLDER[status.folder] || FOLDER.refused)); if (status.folder === 'none') return box; }
  const set = async (patch) => {
    const answer = await ask('POST', '/api/admin/downloads/settings', patch);
    if (answer.error) await alert(t('That didn\'t work'), { noFolder: FOLDER.missing, invalid: t('Type a whole number.') }[answer.error] || say(answer));
    return !answer.error;
  };
  const gigabytes = async (title, message, value) => {
    const typed = await prompt({ title, message, value: value ? String(value) : '', inputmode: 'numeric', ok: t('Set'), check: (text) => (/^\d{1,6}$/.test(text.trim()) ? null : t('Type a whole number.')) });
    return typed === null ? null : Number(typed);
  };
  const askLimit = () => gigabytes(t('Storage Limit'), t('How many gigabytes may videos take? An hour in full HD is about 1 to 2 GB.'), status.limitGB);
  box.append(
    h('p', t('Videos people choose are kept here as files, so they play without YouTube. Everyone shares one copy.')),
    toggle(t('Downloads'), t('Adds Download to Server to videos and playlists.'), status.on, async (on) => {
      // Nobody's disk fills by surprise: a limit comes first.
      const limit = on && !status.limitGB ? await askLimit() : undefined;
      if (limit === null) return false;
      if (await set({ on, limitGB: limit })) again();
      return false;
    }));
  if (!status.on) { box.append(...importRows(files, again)); return box; }

  // The downloader: a second program, let in once.
  for (const worker of status.waitingWorkers) {
    box.append(h('div.row', h('span.name', h('span', t('“{name}” wants to be your downloader', { name: worker.name })), h('small', t('Code {code}. Its log shows the same one.', { code: worker.code }))),
      h('div.buttons', h('button.small.primary', { type: 'button', async onclick() {
        const answer = await ask('POST', '/api/admin/downloads/approve', { code: worker.code });
        if (answer.error) await alert(t('That didn\'t work'), say(answer));
        // It collects its key a few seconds later.
        setTimeout(again, 4000);
      } }, t('Allow')))));
  }
  for (const worker of status.workers) {
    box.append(h('div.row', h('span.name', h('span', worker.name, h('span.tag', t('downloader'))), h('small', [worker.tool, t('last heard from {time}', { time: ago_(worker.lastSeenAt) })].filter(Boolean).join(' · '))),
      h('div.buttons', h('button.small.danger', { type: 'button', async onclick() {
        if (!(await confirm({ title: t('Remove “{name}”?', { name: worker.name }), message: t('Downloads wait until another downloader is let in.'), ok: t('Remove'), danger: true }))) return;
        await ask('POST', '/api/admin/users/devices/remove', { userID: worker.userID, id: worker.id });
        again();
      } }, t('Remove')))));
  }
  if (!status.workers.length && !status.waitingWorkers.length) box.append(h('p.message', t('No downloader is connected. It is a second program beside the server: on TrueNAS it is in the same YAML. Once it runs, it shows up here to be allowed.')));
  else if (holdsText(status.holds) && status.workers.length) box.append(h('p.message', holdsText(status.holds)));

  box.append(
    h('div.row', h('span.name', h('span', t('Storage Limit')), h('small', sentences(t('{used} of {limit} used.', { used: fileSize(status.used), limit: fileSize(status.limitGB * 1e9) }), status.free === null ? null : t('{free} free on the disk.', { free: fileSize(status.free) })))),
      h('div.buttons', h('button.small', { type: 'button', async onclick() { const limit = await askLimit(); if (limit !== null && await set({ limitGB: limit })) again(); } }, t('Change')))),
    h('div.row', h('span.name', h('span', t('Leave Free')), h('small', t('Downloads stop when less than {size} is free on the disk.', { size: fileSize(status.freeGB * 1e9) }))),
      h('div.buttons', h('button.small', { type: 'button', async onclick() {
        const free = await gigabytes(t('Leave Free'), t('How many gigabytes always stay free on the disk?'), status.freeGB);
        if (free !== null && await set({ freeGB: free })) again();
      } }, t('Change')))),
    choice(t('Quality'), t('The most a download takes. Already downloaded videos stay as they are.'), String(status.height), [['1080', '1080p'], ['720', '720p'], ['480', '480p']], async (height) => { await set({ height: Number(height) }); }),
    choice(t('Play First'), t('The other one is used when the first doesn\'t play.'), status.youtubeFirst ? 'youtube' : 'server', [['server', t('My Server')], ['youtube', 'YouTube']], async (first) => { await set({ youtubeFirst: first === 'youtube' }); }),
    h('p', t('Who may download is set for each user, below. Kid profiles never can, but they play what is here.')),
    ...importRows(files, again));
  return box;
}

const relative = new Intl.RelativeTimeFormat(language, { numeric: 'auto' });
const ago_ = (at) => { const minutes = Math.round((at - Date.now()) / 60000); return Math.abs(minutes) < 60 ? relative.format(minutes, 'minute') : Math.abs(minutes) < 1440 ? relative.format(Math.round(minutes / 60), 'hour') : relative.format(Math.round(minutes / 1440), 'day'); };

// Files put in by hand: what wasn't taken in, and what only an admin removes.
function importRows(files, again) {
  if (files.error || files.folder !== 'ready') return [];
  const imported = files.videos.filter((video) => video.isImported);
  return [
    h('p', t('A video of your own, put in the import folder, is added too.')),
    ...files.refused.map((file) => h('div.row', h('span.name', h('span', file.name), h('small', REASONS[file.reason] || REASONS.unreadable)))),
    ...imported.map((video) => h('div.row',
      h('span.name', h('span', video.title, video.state === 'missing' ? h('span.tag', t('file missing')) : null), h('small', [video.channelTitle, `${video.height}p`, fileSize(video.size)].filter(Boolean).join(' · '))),
      h('div.buttons', h('button.small.danger', { type: 'button', async onclick() {
        if (!(await confirm({ title: t('Remove from the server?'), message: t('“{title}” is deleted from the server. It stays in every library and plays from YouTube.', { title: video.title }), ok: t('Remove'), danger: true }))) return;
        const answer = await ask('POST', '/api/admin/media/remove', { videoID: video.videoID });
        if (answer.error) await alert(t('That didn\'t work'), say(answer));
        again();
      } }, t('Remove')))))
  ];
}

// The mark on a picture: there, or on its way.
export function badge(video) {
  if (video.onServer) return h('span.held', { title: t('On the server') }, icon('server'));
  return ['waiting', 'downloading'].includes(video.download) ? h('span.held.coming', { title: t('On its way to the server') }, icon('download')) : null;
}
