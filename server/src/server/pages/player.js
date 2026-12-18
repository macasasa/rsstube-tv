// Watching in a browser, with the library around it. A video the server holds as a
// file plays in the browser's own player; any other, and any whose file fails, in
// YouTube's own embedded player, in a frame. The server says which to try, in order.
//
// The frame is YouTube's page, so this page can't reach into it
// (the TV app can, and blocks the ads there); a browser's own ad blocker can. What
// the page can do is talk to the player by messages, the documented way: it hears
// the time and the end of each video, and sends seek and play.
//
// What the library keeps is the same as on the TV: the place in a video (saved on
// moves of 15 seconds, on pause and on leaving), the video in History once it opens,
// watched at the end when the profile says so, and the next one in a queue. The
// profile's settings also say whether captions start on, and whether the
// description shows under the video.

import { h, t, plural, icon, ago, clock, language, library, rule, youtubeLink } from './base.js';
import { toast } from './dialogs.js';
import * as gate from './gate.js';

// The privacy-enhanced embed: no cookies until the video plays.
const PLAYER = 'https://www.youtube-nocookie.com';
// What the player reports as its state.
const ENDED = 0, PLAYING = 1, PAUSED = 2;

let session = null;

export const isOpen = () => !!session;

// A song plays like in a music app: from the start, with no watched state, no
// history and no place kept. A Music playlist's videos all are; in a mix of both
// kinds each video says which it is.
const keeps = (s) => { const current = s.queue.videos[s.index]; return !(typeof current.isSong === 'boolean' ? current.isSong : s.queue.kind === 'music'); };
// A playlist's name, or how many playlists play as one.
const queueTitle = (s) => s.queue.title || (s.queue.mix ? plural(s.queue.mix.length, '{n} Playlist', '{n} Playlists') : '');

// `source` is what the video was opened from ({playlistID} or {watchLater}): the
// server makes the queue from it.
export async function open(videoID, source, { fromStart = false, state, addToPlaylist, onClose }) {
  const queue = await library('queue', videoID, source || null);
  if (!queue || !Array.isArray(queue.videos) || !queue.videos.length) return;
  // Opened over an open player: it takes the place, and the history entry, of the old one.
  const replaces = !!session;
  if (session) close({ quietly: true, fromHistory: true });
  const s = session = {
    queue, index: queue.index, state, addToPlaylist, onClose,
    repeatMode: queue.repeatMode,
    frame: null, time: 0, duration: 0, paused: false, lastSaved: -1, startAt: 0, passedStart: false, ended: false, heard: false, listenTimer: null
  };
  s.stage = h('div.stage');
  s.title = h('h1.player-title');
  s.meta = h('p.player-meta');
  s.notice = h('div.notice');
  s.buttons = h('div.player-buttons');
  s.upNext = h('ol.up-next');
  s.description = h('section.description');
  // The chapters the description lists, [{title, start, end}], and which plays.
  s.chaptersBox = h('section.chapters', { hidden: true });
  Object.assign(s, { chapters: [], chapter: -1, detailsText: '', chaptersFor: -1 });
  s.root = h('div.player', { role: 'dialog', 'aria-modal': 'true', 'aria-label': t('Player') },
    h('div.player-top', h('button.round', { type: 'button', title: t('Close (Esc)'), 'aria-label': t('Close'), onclick: () => close() }, icon('close'))),
    h('div.player-body',
      h('div.player-main', h('div.frame-box', s.stage, s.notice), h('div.player-info', s.title, s.meta, s.buttons, s.chaptersBox, s.description)),
      s.upNext));
  document.body.appendChild(s.root);
  document.body.classList.add('watching');
  // The browser's Back closes the player rather than leaving the page.
  if (!replaces) history.pushState({ player: true }, '');
  await load(fromStart);
}

const video = () => session.queue.videos[session.index];

// Whether this device plays a sharper file well: its picture is in AV1 or VP9, which not
// every one unpacks, or not fast enough. The file every app plays is the next source then.
async function playsSharp(source) {
  const video = { contentType: source.mediaType, width: source.width, height: source.height, framerate: 60, bitrate: Math.round(source.size * 8 / Math.max(1, source.duration)) };
  const able = await navigator.mediaCapabilities.decodingInfo({ type: 'file', video: { ...video, contentType: source.mediaType.replace(/, mp4a[^"]*/, '') } }).catch(() => null);
  return !!able && able.supported && able.smooth;
}

async function load(fromStart = false) {
  const s = session;
  const current = video();
  const [start, found] = await Promise.all([!keeps(s) || fromStart ? 0 : rule('resumePosition', current.position, current.duration || 0),
    library('sources', current.videoID)]);
  if (session !== s || video() !== current) return;
  // Kinds this page can play; a later server may know more.
  const given = found && Array.isArray(found.sources) ? found.sources : [];
  const sharp = given.find((source) => source.kind === 'serverHigh');
  const takesSharp = !!sharp && await playsSharp(sharp);
  if (session !== s || video() !== current) return;
  s.sources = given.filter((source) => ['server', 'youtube'].includes(source.kind) || (source === sharp && takesSharp));
  if (!s.sources.length) s.sources = [{ kind: 'youtube' }];
  Object.assign(s, { time: Number(start) || 0, duration: current.duration || 0, paused: false, lastSaved: -1, startAt: Number(start) || 0, passedStart: false, ended: false, heard: false, captionsSet: [] });
  s.notice.replaceChildren();
  s.root.classList.remove('failed');
  drawInfo();
  drawUpNext();

  playSource(s);
  if (keeps(s)) library('notePlayed', current.videoID);
  describe(s, current);
  // The title may have been opened from the TV meanwhile: the queue is the truth.
  document.title = `${current.title} · RSSTube`;
}

// Plays the first source left, from `s.startAt`. One that fails is taken off and the
// next carries on at the same place.
function playSource(s) {
  s.source = s.sources[0];
  clearInterval(s.listenTimer);
  stopFile(s);
  Object.assign(s, { frame: null, passedStart: false, heard: false, captionsSet: [] });
  if (s.source.kind !== 'youtube') playFile(s); else playEmbed(s);
  drawInfo();
}

function playEmbed(s) {
  const current = video();
  const settings = s.state.profile.settings;
  const address = `${PLAYER}/embed/${encodeURIComponent(current.videoID)}?` + new URLSearchParams({
    autoplay: '1', rel: '0', iv_load_policy: '3', playsinline: '1', enablejsapi: '1', origin: location.origin, start: String(Math.floor(s.startAt)),
    // Captions on: the embed's own switch. Off has none; it's done once the video plays.
    ...(settings.captionsOn === true ? { cc_load_policy: '1' } : {})
  });
  const frame = h('iframe', { src: address, title: current.title, allow: 'autoplay; encrypted-media; fullscreen; picture-in-picture', allowFullscreen: true,
    // YouTube refuses an embed whose page it can't name (error 153). The page itself
    // sends no referrer anywhere; the player gets the server's address, nothing more.
    referrerPolicy: 'strict-origin-when-cross-origin' });
  frame.addEventListener('load', () => listen(s, frame));
  s.frame = frame;
  s.stage.replaceChildren(frame);
}

// The server's copy, in the browser's own player with its own controls. What it
// reports goes the same way as what YouTube's player says.
function playFile(s) {
  const settings = s.state.profile.settings;
  const film = h('video', { controls: true, autoplay: true, playsInline: true, preload: 'auto', title: video().title });
  const tracks = (s.source.captions || []).map((track) => h('track', { kind: 'captions', srclang: track.languageCode, src: track.webVTT,
    label: new Intl.DisplayNames([language], { type: 'language' }).of(track.languageCode) + (track.kind === 'asr' ? ` (${t('automatic')})` : '') }));
  const isCurrent = () => session === s && s.film === film;
  const report = (info) => { if (isCurrent()) onInfo(info); };
  film.addEventListener('loadedmetadata', async () => {
    if (!isCurrent()) return;
    // The captions go in only now. iOS 27.3 refuses to load a file whose <video> has a
    // <track> when loading starts (MEDIA_ERR_SRC_NOT_SUPPORTED, any MP4, any captions;
    // iOS 27.2 plays it): Safari hands the track to its player with the file, and that
    // fails. A track added after that is the browser's alone, drawn the same way.
    film.append(...tracks);
    if (s.startAt > 0 && s.startAt < film.duration) film.currentTime = s.startAt;
    report({ duration: film.duration });
    // Captions on: the track the server's rule picks, as on the TV. By its element:
    // iOS 27.3 also lists an empty track of the file's own in `textTracks`.
    if (settings.captionsOn === true && tracks.length) {
      const best = await rule('bestTrack', s.source.captions, null);
      if (isCurrent() && best >= 0 && tracks[best]) tracks[best].track.mode = 'showing';
    }
  });
  film.addEventListener('timeupdate', () => report({ currentTime: film.currentTime }));
  film.addEventListener('playing', () => { if (isCurrent()) onState(PLAYING); });
  // A video that reached its end reports a pause first: that one isn't a pause.
  film.addEventListener('pause', () => { if (isCurrent() && !film.ended) onState(PAUSED); });
  film.addEventListener('ended', () => { if (isCurrent()) onState(ENDED); });
  film.addEventListener('error', () => {
    if (!isCurrent()) return;
    if (s.sources.length < 2) { onError(0); return; }
    nextSource(s);
    toast(t('The server\'s copy didn\'t play. Playing from YouTube.'));
  });
  film.src = s.source.url;
  s.film = film;
  s.stage.replaceChildren(film);
  // A browser may refuse to start with sound by itself: its Play button is there.
  film.play().catch(() => {});
}

// What plays now can't: the one after it goes on at the same place.
function nextSource(s) {
  s.startAt = s.passedStart ? s.time : s.startAt;
  s.sources.shift();
  playSource(s);
}

// Stops what plays and lets go of its connection.
function stopFile(s) {
  if (!s.film) return;
  const film = s.film;
  s.film = null;
  film.pause();
  film.removeAttribute('src');
  film.load();
}

// The player answers once it is told someone listens; it is told until it does.
function listen(s, frame) {
  clearInterval(s.listenTimer);
  let tries = 0;
  const hello = () => {
    if (session !== s || s.frame !== frame || s.heard || ++tries > 40) {
      clearInterval(s.listenTimer);
      // Ten seconds and not a word: YouTube can't be reached. The server's copy can.
      if (tries > 40 && session === s && s.frame === frame && s.sources.length > 1) nextSource(s);
      return;
    }
    send(frame, { event: 'listening', id: 1, channel: 'widget' });
  };
  hello();
  s.listenTimer = setInterval(hello, 250);
}

function send(frame, message) {
  if (frame && frame.contentWindow) frame.contentWindow.postMessage(JSON.stringify(message), PLAYER);
}
function command(name, ...args) {
  if (!session) return;
  const { film } = session;
  if (!film) { send(session.frame, { event: 'command', func: name, args, id: 1, channel: 'widget' }); return; }
  if (name === 'seekTo') film.currentTime = args[0];
  else if (name === 'playVideo') film.play().catch(() => {});
  else if (name === 'pauseVideo') film.pause();
}

window.addEventListener('message', (event) => {
  const s = session;
  // Only the player's own frame is listened to.
  if (!s || event.origin !== PLAYER || !s.frame || event.source !== s.frame.contentWindow) return;
  let message;
  try { message = typeof event.data === 'string' ? JSON.parse(event.data) : event.data; } catch { return; }
  if (!message || typeof message !== 'object') return;
  if (!s.heard) {
    s.heard = true;
    clearInterval(s.listenTimer);
    for (const name of ['onReady', 'onStateChange', 'onError']) command('addEventListener', name);
  }
  if (message.event === 'onError') onError(Number(message.info));
  else if (message.event === 'onStateChange') onState(Number(message.info));
  else if ((message.event === 'infoDelivery' || message.event === 'initialDelivery') && message.info && typeof message.info === 'object') onInfo(message.info);
});

function onInfo(info) {
  const s = session;
  if (typeof info.duration === 'number' && info.duration > 0) s.duration = info.duration;
  // With the real length the chapters may read differently (a time past the end).
  if (s.detailsText && Math.abs(s.chaptersFor - s.duration) > 1) loadChapters(s, video());
  if (typeof info.currentTime === 'number') {
    // A fresh player says 0:00 until it has jumped to the resume point: reports from
    // before that are not progress.
    if (s.startAt > 5 && info.currentTime < s.startAt - 5 && !s.passedStart) return;
    if (info.currentTime > 0) s.passedStart = true;
    s.time = info.currentTime;
    followChapter(s);
    if (Math.abs(s.time - s.lastSaved) >= 15) saveProgress(s);
  }
  if (typeof info.playerState === 'number') onState(info.playerState);
  if (info.captions && typeof info.captions === 'object') captionsOff(s, 'captions');
}

// A profile with captions off: YouTube may turn them on for a video, or remember
// them from before. No track is "off", and the CC button still turns them on.
// Sent once the video plays and once the captions report in, whichever is later.
function captionsOff(s, moment) {
  if (s.state.profile.settings.captionsOn !== false || s.captionsSet.includes(moment)) return;
  s.captionsSet.push(moment);
  command('setOption', 'captions', 'track', {});
}

function onState(state) {
  const s = session;
  const wasPaused = s.paused;
  if (state === PLAYING) {
    s.paused = false; s.ended = false;
    captionsOff(s, 'playing');
  }
  else if (state === PAUSED) { s.paused = true; if (!wasPaused) saveProgress(s); }
  else if (state === ENDED) onEnded();
}

function saveProgress(s) {
  if (!keeps(s) || !s.passedStart) return;
  const current = s.queue.videos[s.index];
  s.lastSaved = s.time;
  current.position = s.time;
  library('saveProgress', current.videoID, s.time, s.duration, false);
}

function onEnded() {
  const s = session;
  if (s.ended) return;
  s.ended = true;
  const current = video();
  if (keeps(s)) {
    library('saveProgress', current.videoID, s.duration, s.duration, true);
    if (s.state.profile.settings.markWatchedWhenEnded) current.isWatched = true;
    current.position = 0;
    drawInfo();
  }
  if (s.repeatMode === 'one') { s.ended = false; command('seekTo', 0, true); command('playVideo'); return; }
  next(false);
}

// 101 and 150: the uploader allows the video only on YouTube itself (often
// official music videos). 100: private or gone. 153: the player wasn't told
// where it is. The TV app opens YouTube's own page then; a browser page can't.
function onError(code) {
  const s = session;
  const current = video();
  if (s.sources.length > 1) { nextSource(s); return; }
  const refused = code === 101 || code === 150;
  // In a queue a video that can't play is passed over.
  if (s.queue.videos.length > 1 && step(1) !== null) {
    toast(t('Skipped “{title}”: it can\'t play here.', { title: current.title }));
    next(false);
    return;
  }
  s.root.classList.add('failed');
  s.notice.replaceChildren(h('div.notice-box',
    h('p', refused ? t('The uploader lets this video play only on YouTube itself.') : code === 100 ? t('This video is private or was taken down.') : t('This video can\'t be played here.')),
    refused && !gate.isKid() ? h('a.button.primary', { href: youtubeLink(current.videoID), target: '_blank', rel: 'noopener noreferrer' }, t('Watch on YouTube')) : null));
}

// The place `offset` steps away in the queue, or null past an end without Repeat.
function step(offset) {
  const s = session;
  const total = s.queue.videos.length;
  const target = s.index + offset;
  if (target >= 0 && target < total) return target;
  if (s.repeatMode === 'off' || total <= 1) return null;
  return ((target % total) + total) % total;
}

function moveTo(index) {
  const s = session;
  saveProgress(s);
  s.index = index;
  stopFile(s);
  load();
}

function next(byHand) {
  const target = step(1);
  if (target === null) { if (byHand) toast(t('That was the last video.')); return false; }
  moveTo(target);
  return true;
}

function previous() {
  const target = step(-1);
  if (target === null) { command('seekTo', 0, true); return; }
  moveTo(target);
}

// ---- Drawing

function drawInfo() {
  const s = session;
  const current = video();
  s.title.textContent = current.title;
  const where = s.queue.videos.length > 1 ? t('{n} of {total}', { n: s.index + 1, total: s.queue.videos.length }) + (queueTitle(s) ? ` · ${queueTitle(s)}` : '') : null;
  s.meta.textContent = [current.channelTitle, keeps(s) && current.publishedAt ? ago(current.publishedAt) : null, where, s.source && s.source.kind !== 'youtube' ? t('Playing from My Server') : null].filter(Boolean).join(' · ');
  const options = s.state.profile.listOptions;
  const allowsLater = !options || options.show.includes('watchLater');
  const inQueue = s.queue.videos.length > 1;
  const control = (label, iconName, onclick, { isOn = false, filled = false } = {}) =>
    h('button.chip' + (isOn ? '.on' : ''), { type: 'button', onclick, 'aria-pressed': isOn ? 'true' : null }, icon(iconName, filled), label);
  // replaceChildren would write a null out as the word "null".
  s.buttons.replaceChildren(...[
    inQueue ? control(t('Previous'), 'previous', () => previous()) : null,
    inQueue ? control(t('Next'), 'next', () => next(true)) : null,
    keeps(s) ? control(current.isWatched ? t('Watched') : t('Mark as Watched'), 'check', async () => {
      current.isWatched = !current.isWatched;
      await library('setWatched', [current.videoID], current.isWatched);
      drawInfo();
    }, { isOn: current.isWatched }) : null,
    allowsLater ? control(current.watchLater ? t('Saved for Later') : t('Watch Later'), 'bookmark', async () => {
      current.watchLater = !current.watchLater;
      await library('setWatchLater', current.videoID, current.watchLater);
      drawInfo();
    }, { isOn: current.watchLater, filled: current.watchLater }) : null,
    gate.allowsChanges() ? control(t('Add to Playlist'), 'playlistAdd', (event) => s.addToPlaylist(current.videoID, event.currentTarget)) : null,
    // Nothing that leads out of the app is ever offered to a kid, unlocked or not.
    !gate.isKid() ? h('a.chip', { href: youtubeLink(current.videoID), target: '_blank', rel: 'noopener noreferrer', onclick: () => command('pauseVideo') }, icon('external'), 'YouTube') : null
  ].filter(Boolean));
}

// The description under the video, as the TV shows it beside the picture: its
// times (2:15) are buttons that play from there. The transcript is the TV's; a
// browser shows the description for it too.
async function describe(s, current) {
  const box = s.description;
  box.classList.remove('open');
  Object.assign(s, { chapters: [], chapter: -1, detailsText: '', chaptersFor: -1 });
  drawChapters(s);
  // The description is read either way: its chapters show even when it doesn't.
  const isShown = s.state.profile.settings.details !== 'none';
  box.hidden = !isShown;
  box.replaceChildren(...(isShown ? [h('h2', t('Description')), h('p', t('Loading…'))] : []));
  const filled = await library('fillDetails', current.videoID);
  const text = filled && typeof filled.details === 'string' ? filled.details : '';
  if (session !== s || video() !== current) return;
  s.detailsText = text;
  loadChapters(s, current);
  if (!isShown) return;
  const marks = text ? await rule('timestamps', text) : [];
  if (session !== s || video() !== current) return;
  if (!text) { box.replaceChildren(h('h2', t('Description')), h('p', t('This video has no description.'))); return; }
  const body = h('div.description-body');
  let offset = 0;
  for (const line of text.split('\n')) {
    const paragraph = h('p');
    let from = 0;
    for (const mark of (Array.isArray(marks) ? marks : []).filter((item) => item.index >= offset && item.index < offset + line.length)) {
      const at = mark.index - offset;
      paragraph.append(line.slice(from, at), h('button.stamp', { type: 'button', onclick: () => { command('seekTo', mark.seconds, true); command('playVideo'); } }, line.slice(at, at + mark.length)));
      from = at + mark.length;
    }
    paragraph.append(line.slice(from) || '\u00a0');
    body.appendChild(paragraph);
    offset += line.length + 1;
  }
  // A long one is folded to a few lines until asked for.
  const more = h('button.link', { type: 'button', onclick() {
    const isOpen = box.classList.toggle('open');
    more.textContent = isOpen ? t('Show Less') : t('Show More');
  } }, t('Show More'));
  box.replaceChildren(h('h2', t('Description')), body, more);
  requestAnimationFrame(() => { more.hidden = body.scrollHeight <= body.clientHeight + 2; });
}

// ---- Chapters, as the description lists them (the server reads them: `chapters`)

// Asked once the description is known, and again when the video's real length is:
// a time past the end is no chapter, and the last one ends where the video does.
async function loadChapters(s, current) {
  const [text, duration] = [s.detailsText, s.duration || 0];
  s.chaptersFor = duration;
  const found = text ? await rule('chapters', text, duration) : [];
  if (session !== s || video() !== current || text !== s.detailsText) return;
  s.chapters = Array.isArray(found) ? found : [];
  s.chapter = -1;
  drawChapters(s);
  followChapter(s);
}

// A list under the video: each chapter with its time plays from there.
function drawChapters(s) {
  const box = s.chaptersBox;
  box.hidden = !s.chapters.length;
  box.replaceChildren(...(s.chapters.length ? [h('h2', t('Chapters')), h('ol', s.chapters.map((chapter) => h('li', h('button.chapter', { type: 'button',
    onclick: () => { command('seekTo', chapter.start, true); command('playVideo'); } }, h('span.time', clock(chapter.start)), h('span', chapter.title)))))] : []));
}

// A chapter is the one playing from its start until the next one starts.
function followChapter(s) {
  let found = -1;
  for (let index = 0; index < s.chapters.length && s.chapters[index].start <= s.time; index++) found = index;
  if (found === s.chapter) return;
  s.chapter = found;
  [...s.chaptersBox.querySelectorAll('.chapter')].forEach((row, index) => {
    row.classList.toggle('current', index === found);
    row.setAttribute('aria-current', index === found ? 'true' : 'false');
  });
}

function drawUpNext() {
  const s = session;
  if (s.queue.videos.length < 2) { s.upNext.replaceChildren(); s.upNext.hidden = true; return; }
  s.upNext.hidden = false;
  s.upNext.replaceChildren(h('li.up-next-title', queueTitle(s) || t('Up Next')),
    ...s.queue.videos.map((item, index) => h('li', h('button.up-next-item' + (index === s.index ? '.current' : ''), { type: 'button', onclick: () => { if (index !== s.index) moveTo(index); } },
      h('span.position', String(index + 1)), h('span.up-next-text', h('span.title', item.title), h('span.meta', item.channelTitle))))));
  // The list scrolls to the playing video by itself: scrollIntoView would move the
  // whole player too, and take the top of the video off the screen.
  const playing = s.upNext.querySelector('.current');
  if (playing && s.upNext.scrollHeight > s.upNext.clientHeight) s.upNext.scrollTop = playing.offsetTop - s.upNext.clientHeight / 3;
}

// ---- Leaving

export function close({ quietly = false, fromHistory = false } = {}) {
  const s = session;
  if (!s) return;
  saveProgress(s);
  clearInterval(s.listenTimer);
  stopFile(s);
  session = null;
  s.root.remove();
  document.body.classList.remove('watching');
  document.title = 'RSSTube';
  // The entry pushed when it opened goes too, unless Back already took it.
  if (!fromHistory && history.state && history.state.player) history.back();
  if (!quietly && s.onClose) s.onClose();
}

window.addEventListener('popstate', () => { if (session) close({ fromHistory: true }); });
window.addEventListener('keydown', (event) => {
  if (!session || event.key !== 'Escape' || document.querySelector('dialog[open]')) return;
  event.preventDefault();
  close();
});
// Closing the tab mid-video: the place is kept. `keepalive` lets the request
// finish after the page is gone.
window.addEventListener('pagehide', () => {
  const s = session;
  if (!s || !keeps(s) || !s.passedStart) return;
  const current = video();
  fetch('/api/library/saveProgress', { method: 'POST', keepalive: true, credentials: 'same-origin',
    headers: { 'X-RSSTube-Request': '1', 'Content-Type': 'application/json' }, body: JSON.stringify([current.videoID, s.time, s.duration, false]) });
});
