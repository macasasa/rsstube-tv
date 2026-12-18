// Activity: what the server is doing, what waits and what it holds, for whoever may ask
// for downloads; and in Settings, for an admin, the folder, the limits and the
// downloader. The server decides everything; here it is said in words.

import { h, t, ask, icon, library, say, plural, sentences, fileSize, language, thumbnail } from './base.js';
import { menu, confirm, alert, prompt, toast } from './dialogs.js';
import { toggle, choice } from './profiles.js';

// Why a file in the import folder stays there.
const REASONS = {
  noID: t('Its name needs the video\'s ID in square brackets, like [jNQXAC9IVRw].'),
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

const time = (at) => new Intl.DateTimeFormat(language, { hour: 'numeric', minute: '2-digit' }).format(at);

// Why nothing is being downloaded at all, or null.
function holdsText(holds) {
  if (!holds) return null;
  return { noWorker: t('No downloader is connected. Downloads wait until one is.'), full: t('There is no room for more. Downloads wait.'),
    busy: t('YouTube asked for a break. Downloads go on at {time}.', { time: holds.until ? time(holds.until) : '' }), noFolder: FOLDER.missing, stopped: t('Downloads are paused.') }[holds.reason] || null;
}

// 16 MB/s, as each language writes it.
const speed = (bytes) => new Intl.NumberFormat(language, { style: 'unit', unit: 'megabyte-per-second', unitDisplay: 'short', maximumFractionDigits: bytes < 1e7 ? 1 : 0 }).format(bytes / 1e6);

// What the one being downloaded is doing. An older downloader says no step and no speed.
function doing(video) {
  if (video.step === 'asking') return t('Asking YouTube about it');
  if (video.step === 'finishing') return t('Saving');
  // An imported original being made into the file every app plays.
  if (video.step === 'converting') return [t('Converting'), video.total ? t('{done} of {total}', { done: fileSize(video.done), total: fileSize(video.total) }) : null].filter(Boolean).join(' · ');
  return [video.step === 'sharper' ? t('Downloading the sharper version') : t('Downloading'), video.total ? t('{done} of {total}', { done: fileSize(video.done), total: fileSize(video.total) }) : null, video.speed ? speed(video.speed) : null].filter(Boolean).join(' · ');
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
    { label: t('Keep Downloaded'), value: 'keepDownloaded', icon: 'server', checked: playlist.keepsDownloaded, detail: t('Also downloads what is added later') },
    // A server before 0.12.0 has one quality for all.
    playlist.downloadQuality === undefined ? null : { label: t('Download Quality'), value: 'downloadQuality', icon: 'server', detail: qualityOf(playlist.downloadQuality) }
  ];
}

// Does what one of those lines says. True when the choice was one of them.
export async function actOn(action, { video, playlist }) {
  if (action === 'download') {
    const answer = video ? await library('download', [video.videoID]) : await library('downloadPlaylist', playlist.id);
    toast(answer && answer.error ? say(answer) : t('On its way to the server'));
  } else if (action === 'keepDownloaded') {
    await library('setKeepsDownloaded', playlist.id, !playlist.keepsDownloaded);
    toast(playlist.keepsDownloaded ? t('New videos in this playlist aren\'t downloaded any more.') : t('This playlist is kept downloaded.'));
  } else if (action === 'downloadQuality') {
    const height = await menu({ title: t('Download Quality'), message: t('For this playlist. Above 1080p a second, larger file is kept beside the first. Videos that are already there get it too.'), selected: playlist.downloadQuality,
      items: [[0, t('The Server\'s Own')], ...QUALITIES].map(([value, label]) => ({ label, value, checked: value === playlist.downloadQuality })) });
    if (typeof height === 'number' && height !== playlist.downloadQuality) await library('setDownloadQuality', playlist.id, height);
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

// ---- The screen: Activity

let timer = null;
// The groups someone opened, by section and playlist: a page drawn again keeps them open.
const unfolded = new Set();

const lineOf = (video) => [stateText(video), video.channelTitle, sharpness(video.height), video.size ? fileSize(video.size) : null, video.isKept ? null : t('kept by someone else')].filter(Boolean).join(' · ');
const progressKeys = ['step', 'done', 'total', 'speed', 'nextIn', 'used'];
// What makes the page another one: everything but how far the one on its way is.
const stateOf = (list) => JSON.stringify(list, (key, value) => (progressKeys.includes(key) && typeof value !== 'object' ? undefined : value));

// How far it is, written into the rows that are there: nothing is drawn again, so a
// button stays where the pointer is.
function write(page, list) {
  page.querySelector('.pause').textContent = pauseText(list);
  for (const video of list.now) {
    const row = page.querySelector(`[data-id="${CSS.escape(video.videoID)}"]`);
    row.querySelector('small').textContent = lineOf(video);
    row.querySelector('.percent').textContent = video.total ? `${Math.floor(video.done / video.total * 100)}%` : '';
    const bar = row.querySelector('progress');
    if (video.total) { bar.max = video.total; bar.value = video.done; } else bar.removeAttribute('value');
  }
}

const videoRow = (video) => h('div.row', { dataset: { id: video.videoID } },
  h('span.thumb.small', thumbnail(video)),
  h('span.name', h('span', video.title), h('small', lineOf(video)),
    video.state === 'downloading' ? h('progress') : null),
  video.state === 'downloading' ? h('span.percent') : null,
  video.isKept ? h('div.buttons',
    video.state === 'failed' || video.state === 'missing' ? h('button.small', { type: 'button', onclick: () => library('download', [video.videoID]) }, t('Try Again')) : null,
    h('button.small.danger', { type: 'button', onclick: () => remove(video) }, t('Remove'))) : null);

// One line for a playlist, which opens to its videos.
function groupRow(section, group) {
  const key = `${section}:${group.id}`;
  const own = group.videos.filter((video) => video.isKept).map((video) => video.videoID);
  return h('details.group', { open: unfolded.has(key), ontoggle(event) { if (event.target.open) unfolded.add(key); else unfolded.delete(key); } },
    h('summary', icon(group.id === null ? 'stack' : group.isMusic ? 'music' : 'playlist'),
      h('span.name', h('span', group.name || t('Other Videos')), h('small', [plural(group.videos.length, '{n} video', '{n} videos'),
        section === 'waiting' ? t('{n} of {total} on the server', { n: group.there, total: group.total }) : fileSize(group.size)].join(' · '))),
      own.length ? h('button.small.danger', { type: 'button', async onclick(event) {
        event.preventDefault();
        if (await confirm({ title: plural(own.length, 'Remove {n} video from the server?', 'Remove {n} videos from the server?'),
          message: t('They stay in your library and play from YouTube. A file is deleted once nobody else keeps it.'), ok: t('Remove'), danger: true })) await library('removeDownloads', own);
      } }, t('Remove All')) : null,
      icon('chevron')),
    group.videos.map(videoRow));
}

// A few videos are shown as they are; more, a line for each playlist.
const groups = (section, list) => (list[section].reduce((sum, group) => sum + group.videos.length, 0) <= 5
  ? list[section].flatMap((group) => group.videos).map(videoRow) : list[section].map((group) => groupRow(section, group)));

export async function draw(container) {
  clearTimeout(timer);
  const list = await library('activity');
  if (!list || list.error) { container.replaceChildren(h('div.empty', h('h2', t('Activity')), h('p', say(list || {})))); return; }
  const isBusy = list.now.length > 0 || list.waiting.length > 0;
  const part = (title, rows, button = null) => (rows.length ? h('section.rows', h('div.part-head', h('h2', title), button), rows) : null);
  const page = h('div.settings.downloads',
    h('header.content-head', h('div.titles', h('h1', t('Activity')),
      h('p', list.limit ? t('{used} of {limit} used', { used: fileSize(list.used), limit: fileSize(list.limit) }) : null), h('p.pause', { role: 'status' })),
    list.mayStop && (isBusy || list.isStopped) ? h('div.tools', h('button.chip', { type: 'button', title: list.isStopped ? null : t('The video on its way is finished first.'),
      async onclick() { await library('stopDownloads', !list.isStopped); } }, list.isStopped ? t('Resume Downloads') : t('Pause Downloads'))) : null),
    isBusy && holdsText(list.holds) ? h('section', h('p.message', holdsText(list.holds))) : null,
    part(t('Now'), list.now.map(videoRow)),
    part(t('Needs Attention'), list.attention.map(videoRow), list.attention.filter((video) => video.isKept).length > 1
      ? h('button.small', { type: 'button', onclick: () => library('tryDownloadsAgain') }, t('Try All Again')) : null),
    part(t('Waiting'), groups('waiting', list)),
    part(t('On the Server'), groups('there', list)));
  if (!isBusy && !list.attention.length && !list.there.length) page.append(h('section', h('p', t('Nothing yet. Open a video\'s or a playlist\'s ⋯ menu and choose Download to Server. It then plays from your server, without YouTube.'))));
  write(page, list);
  const isSamePage = container.firstElementChild && container.firstElementChild.classList.contains('downloads');
  const scrolled = [container.scrollTop, window.scrollY];
  container.replaceChildren(page);
  if (isSamePage) { container.scrollTop = scrolled[0]; window.scrollTo(0, scrolled[1]); }
  // How far it is comes by asking, every second while one is on its way: only this screen
  // shows it. A page nobody looks at doesn't ask.
  const look = async () => {
    if (!page.isConnected) return;
    const idle = document.hidden || document.querySelector('dialog[open]');
    const next = idle ? null : await library('activity');
    if (!page.isConnected) return;
    if (next && !next.error) {
      if (stateOf(next) !== stateOf(list)) { if (!document.querySelector('dialog[open]')) return draw(container); } else write(page, next);
    }
    timer = setTimeout(look, next && !next.error && (next.nextIn || next.now.length) ? 1000 : 3000);
  };
  if (isBusy) timer = setTimeout(look, 1000);
}

// One line for the side menu while something is going on, or needs someone: null else.
export function sideLine({ activity, mayDownload }) {
  if (!mayDownload || !activity) return null;
  const left = activity.downloading + activity.waiting;
  if (left) return { label: t('Downloading'), icon: 'download', number: left };
  return activity.failed ? { label: t('Needs Attention'), icon: 'info', number: activity.failed } : null;
}

// ---- Settings, for an admin

// Settings, Downloads: whether, how much room, which quality, and videos of one's own.
export async function settings(again) {
  const [status, files] = await Promise.all([ask('GET', '/api/admin/downloads'), ask('GET', '/api/admin/media')]);
  if (status.error) return h('section', h('p.message.bad', say(status)));
  const away = status.folder === 'ready' ? null : h('section', h('p.message', FOLDER[status.folder] || FOLDER.refused));
  if (status.folder === 'none') return away;
  const set = async (patch) => {
    const answer = await ask('POST', '/api/admin/downloads/settings', patch);
    if (answer.error) await alert(t('That didn\'t work'), { noFolder: FOLDER.missing, invalid: t('Type a whole number.') }[answer.error] || say(answer));
    return !answer.error;
  };
  const gigabytes = async (title, message, value) => {
    const typed = await prompt({ title, message, value: value ? String(value) : '', inputmode: 'numeric', ok: t('Set'), check: (text) => (/^\d{1,6}$/.test(text.trim()) ? null : t('Type a whole number.')) });
    return typed === null ? null : Number(typed);
  };
  const askLimit = () => gigabytes(t('Storage Limit'), t('How many gigabytes may videos take? An hour in full HD is about 1 to 2 GB, in 4K about 5 to 12.'), status.limitGB);
  const main = h('section',
    toggle(t('Downloads'), t('Adds Download to Server to videos and playlists.'), status.on, async (on) => {
      // Nobody's disk fills by surprise: a limit comes first.
      const limit = on && !status.limitGB ? await askLimit() : undefined;
      if (limit === null) return false;
      if (await set({ on, limitGB: limit })) again();
      return false;
    }));
  const under = h('p.under', t('Videos people choose are kept here as files, so they play without YouTube. Everyone shares one copy.'));
  const part = (title, ...rows) => [h('h2.group-title', title), h('section', rows)];
  const own = part(t('Your Own Videos'), importRows(files, again));
  if (!status.on) return [away, main, under, own];

  // The downloader: a second program, let in once.
  for (const worker of status.waitingWorkers) {
    main.append(h('div.row', h('span.name', h('span', t('“{name}” wants to be your downloader', { name: worker.name })), h('small', t('Code {code}. Its log shows the same one.', { code: worker.code }))),
      h('div.buttons', h('button.small.primary', { type: 'button', async onclick() {
        const answer = await ask('POST', '/api/admin/downloads/approve', { code: worker.code });
        if (answer.error) await alert(t('That didn\'t work'), say(answer));
        // It collects its key a few seconds later.
        setTimeout(again, 4000);
      } }, t('Allow')))));
  }
  // Said as what it does for the house; which program that is, only to whoever looks.
  for (const worker of status.workers) {
    const isThere = status.holds === null || status.holds.reason !== 'noWorker';
    main.append(h('details.row.worker',
      h('summary', h('span.name', h('span', t('Downloader')), h('small', isThere ? t('Working. This is the program on your server that fetches the videos.') : t('Not answering. Is it running where the server was installed?'))), icon('chevron')),
      h('div.row', h('span.name', h('small', [worker.name, worker.tool, t('last heard from {time}', { time: ago_(worker.lastSeenAt) })].filter(Boolean).join(' · '))),
        h('div.buttons', h('button.small.danger', { type: 'button', async onclick() {
          if (!(await confirm({ title: t('Remove “{name}”?', { name: worker.name }), message: t('Downloads wait until another downloader is let in.'), ok: t('Remove'), danger: true }))) return;
          await ask('POST', '/api/admin/users/devices/remove', { userID: worker.userID, id: worker.id });
          again();
        } }, t('Remove'))))));
  }
  if (!status.workers.length && !status.waitingWorkers.length) main.append(h('p.message', t('No downloader is connected. It is a second program beside the server: on TrueNAS it is in the same YAML. Once it runs, it shows up here to be allowed.')));
  else if (status.workers.length && status.holds && status.holds.reason !== 'noWorker' && holdsText(status.holds)) main.append(h('p.message', holdsText(status.holds)));

  return [away, main, under,
    part(t('Video'),
      choice(t('Quality'), t('The most a download takes; a playlist can have its own. Above 1080p a second, larger file is kept beside the first, for devices that play it. Already downloaded videos stay as they are.'), String(status.height), QUALITIES.map(([value, label]) => [String(value), label]), async (height) => { await set({ height: Number(height) }); }),
      choice(t('Play First'), t('The other one is used when the first doesn\'t play.'), status.youtubeFirst ? 'youtube' : 'server', [['server', t('My Server')], ['youtube', 'YouTube']], async (first) => { await set({ youtubeFirst: first === 'youtube' }); })),
    part(t('Storage'),
      h('div.row', h('span.name', h('span', t('Storage Limit')), h('small', sentences(t('{used} of {limit} used.', { used: fileSize(status.used), limit: fileSize(status.limitGB * 1e9) }), status.free === null ? null : t('{free} free on the disk.', { free: fileSize(status.free) })))),
        h('div.buttons', h('button.small', { type: 'button', async onclick() { const limit = await askLimit(); if (limit !== null && await set({ limitGB: limit })) again(); } }, t('Change')))),
      h('div.row', h('span.name', h('span', t('Leave Free')), h('small', t('Downloads stop when less than {size} is free on the disk.', { size: fileSize(status.freeGB * 1e9) }))),
        h('div.buttons', h('button.small', { type: 'button', async onclick() {
          const free = await gigabytes(t('Leave Free'), t('How many gigabytes always stay free on the disk?'), status.freeGB);
          if (free !== null && await set({ freeGB: free })) again();
        } }, t('Change')))),
      h('div.row', h('span.name', h('span', t('Where the Files Are')), h('small', t('In the folder for videos, under “library”, by channel and year. On TrueNAS that is media/library in the dataset. Look and copy, but remove videos only here.'))))),
    h('p.under', t('Who may download is set for each user, in Users. Kid profiles never can, but they play what is here.')),
    own];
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
