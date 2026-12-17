// The player: the picture filling the screen, with the app's own controls over it,
// made for a controller. The picture is the server's copy of the video where there is
// one (film.js), else YouTube's embed, whose page shows only the picture and captions
// (player-preload.js); everything else is drawn here.
//
// A queue (a playlist, or Watch Later) plays one video after another. Each video is
// a fresh page: unlike on a phone there is no Picture in Picture window to keep
// alive across the change, so the simple way is also the robust one.

import { h, button, icon, t, plural, clock, library, app, debug } from './base.js';
import { pushLayer, popLayer, focus, onPointer } from './nav.js';
import { menu, toast } from './dialogs.js';
import * as gate from './gate.js';
import { createFilm, playsSharp } from './film.js';

const REFERRER = 'https://work.myhappy.rsstube/';
const SLEEP_CHOICES = [5, 10, 15, 30, 45, 60];
const QUALITY_HEIGHTS = { hd2160: 2160, hd1440: 1440, hd1080: 1080, hd720: 720, large: 480, medium: 360 };
const QUALITY_NAMES = { hd2160: '2160p', hd1440: '1440p', hd1080: '1080p', hd720: '720p', large: '480p', medium: '360p' };

let session = null;

export const isOpen = () => !!session;

// Opens `videoID`; `source` ({playlistID} or {watchLater}) makes the rest of that
// list play after it.
// `onMove(videoID, layer)`: the queue went on to another video. `onClose(videoID)`:
// the player is gone, and that video was the one playing.
export async function open(videoID, source, { fromStart = false, state, onClose, onMove, addToPlaylist }) {
  if (session) await close();
  const queue = await library('queue', videoID, source);
  if (!queue.videos.length) return;
  session = {
    queue, index: queue.index, state, onClose, onMove, addToPlaylist,
    time: 0, duration: 0, paused: false, ready: false, usesWatchPage: false, failed: false,
    lastSaved: -1, sleep: null,
    // The chapters the description lists, [{title, start, end}], and which plays.
    chapters: [], chapter: -1,
    // Where the video can play from, in the order to try, and what plays now: `film`
    // for the server's copy, `view` for YouTube's page.
    sources: [], fallback: [], film: null, view: null,
    details: null, transcript: null, lyrics: undefined, panel: state.profile.settings.details === 'none' ? null : state.profile.settings.details,
    // Put away with Y for a full-width picture, until this player closes. The
    // profile's choice of panel is untouched.
    panelHidden: false,
    // Lyrics over the picture: the lines being followed, and whether YouTube's own
    // captions are hidden under them on this page.
    sing: null, captionsHidden: false, clock: null, frame: null,
    repeatMode: queue.repeatMode, hideTimer: null, reloads: 0
  };
  build();
  session.layer = pushLayer({ root: session.root, onAction, onBack: () => close(), initial: () => session.root.querySelector('.play-button') });
  app('keepAwake', true);
  // Handing the controller back in a kid profile: playing a video locks it again.
  gate.lock();
  load(fromStart);
}

export async function close() {
  if (!session) return;
  const closing = session;
  const playing = closing.queue.videos[closing.index].videoID;
  session = null;
  saveProgress(closing, true);
  clearTimeout(closing.hideTimer);
  clearInterval(closing.clockTimer);
  clearTimeout(closing.readyTimer);
  cancelAnimationFrame(closing.frame);
  if (closing.film) closing.film.stop();
  popLayer(closing.layer);
  closing.root.remove();
  app('keepAwake', false);
  if (closing.onClose) closing.onClose(playing);
}

const video = () => session.queue.videos[session.index];
// A song plays like in a music app: from the start, and nothing is kept. A Music
// playlist's videos all are; in a mix of both kinds each video says which it is.
const isSongIn = (s) => { const current = s.queue.videos[s.index]; return typeof current.isSong === 'boolean' ? current.isSong : s.queue.kind === 'music'; };
const keeps = (s) => !isSongIn(s);
// A playlist's name, or how many playlists play as one.
const queueTitle = (s) => s.queue.title || (s.queue.mix ? plural(s.queue.mix.length, '{n} Playlist', '{n} Playlists') : '');

// ---- Building the screen

function build() {
  const s = session;
  s.stage = h('div.player-stage');
  s.spinner = h('div.spinner');
  s.notice = h('div.player-notice');
  // Where each chapter starts shows as a mark on the bar.
  s.marksBox = h('span.chapter-marks');
  s.bar = h('div.seek', { dataset: { f: '', scroll: 'nearest' }, tabIndex: 0 }, h('i.buffer'), h('i.fill'), s.marksBox, h('i.knob'));
  s.chapterName = h('p.player-chapter');
  s.elapsed = h('span');
  s.remaining = h('span');
  s.title = h('h1');
  s.subtitle = h('p');
  s.badge = h('span.skip-badge');
  s.buttons = h('div.player-buttons', { dataset: { row: '' } });
  s.panelElement = h('aside.details');
  s.karaoke = h('div.karaoke');
  s.overlay = h('div.player-overlay',
    h('div.player-top', h('button.player-close', { type: 'button', tabIndex: -1, title: t('Back'), 'aria-label': t('Back'), onclick: () => close() }, icon('chevron')), h('div', s.title, s.subtitle)),
    h('div.player-bottom', s.chapterName, h('div.times', s.elapsed, s.bar, s.remaining), s.buttons));
  s.root = h('div.player', s.stage, s.karaoke, s.spinner, s.badge, s.notice, s.overlay, s.panelElement);
  document.getElementById('overlays').appendChild(s.root);
  // A click on the picture is play or pause, as everywhere.
  const toggle = () => { command('toggle'); wake(); };
  s.stage.addEventListener('click', toggle);
  // Awake, the controls' layer lies over the picture.
  s.overlay.addEventListener('click', (event) => { if (event.target === s.overlay) toggle(); });
  s.bar.addEventListener('click', (event) => {
    const box = s.bar.getBoundingClientRect();
    if (s.duration) seek(((event.clientX - box.left) / box.width) * s.duration);
  });
  s.clockTimer = setInterval(sleepTick, 1000);
  // Moving into the panel from the controls lands on its question while there is one:
  // by position alone the nearest control is a line in the middle of the text.
  s.panelElement.addEventListener('focusin', (event) => {
    const answer = s.panelElement.querySelector('.offer [data-f]');
    if (answer && !s.restoresFocus && !s.panelElement.contains(event.relatedTarget) && !event.target.closest('.offer')) focus(answer);
  });
  // Over the picture the question sits centred above the controls: coming up from them
  // lands on whichever answer is nearer, so it starts on Turn On, as beside the picture.
  s.karaoke.addEventListener('focusin', (event) => {
    const answer = s.karaoke.querySelector('.offer [data-f]');
    if (answer && event.target !== answer && !s.karaoke.contains(event.relatedTarget)) focus(answer);
  });
  drawButtons();
  drawPanel();
}

function control(id, iconName, label, onSelect, { isOn = false, isDimmed = false, text = null } = {}) {
  return button('control' + (isOn ? '.on' : '') + (isDimmed ? '.dim' : '') + (id === 'play' ? '.play-button' : ''),
    { title: label, 'aria-label': label, dataset: { id, scroll: 'nearest' }, onclick: () => { onSelect(); wake(); } },
    icon(iconName), text ? h('small', text) : null);
}

function drawButtons() {
  const s = session;
  if (!s) return;
  const focused = document.activeElement && s.buttons.contains(document.activeElement) ? document.activeElement.dataset.id : null;
  const current = video();
  const inQueue = s.queue.videos.length > 1;
  const wraps = s.repeatMode !== 'off' && inQueue;
  const options = s.state.profile.listOptions;
  const allowsLater = !options || options.show.includes('watchLater');
  const items = [
    inQueue ? control('previous', 'previous', t('Previous Video'), previous, { isDimmed: !wraps && s.index === 0 && s.time <= 3 }) : null,
    control('restart', 'restart', t('Restart from Beginning'), () => seek(0)),
    control('back', 'back10', t('Back 10 Seconds'), () => skip(false)),
    control('play', s.paused ? 'play' : 'pause', s.paused ? t('Play') : t('Pause'), () => command('toggle')),
    control('forward', 'forward10', t('Forward 10 Seconds'), () => skip(true)),
    inQueue ? control('next', 'next', t('Next Video'), () => next(true), { isDimmed: !wraps && s.index === s.queue.videos.length - 1 }) : null,
    h('span.gap'),
    // Lyrics on the picture take the captions' place: those are hidden under them.
    s.captionsHidden ? null : control('captions', 'captions', s.captions ? t('Turn Captions Off') : t('Turn Captions On'), toggleCaptions, { isOn: !!s.captions }),
    // The server's copy has the one quality it was kept in.
    s.film ? null : control('quality', 'quality', t('Quality'), pickQuality, { text: s.quality || null, isOn: !!s.state.device.quality }),
    keeps(s) && allowsLater ? control('later', 'bookmark', current.watchLater ? t('Remove from Watch Later') : t('Watch Later'), toggleLater, { isOn: current.watchLater }) : null,
    keeps(s) ? control('watched', 'checkCircle', current.isWatched ? t('Mark as Unwatched') : t('Mark as Watched'), toggleWatched, { isOn: current.isWatched }) : null,
    gate.allowsChanges() ? control('playlist', 'playlistAdd', t('Add to Playlist…'), () => s.addToPlaylist(current.videoID)) : null,
    control('sleep', 'moon', t('Sleep Timer'), pickSleep, { isOn: !!s.sleep, text: sleepLabel() }),
    s.chapters.length ? control('chapters', 'chapters', t('Chapters'), pickChapter) : null,
    control('details', 'text', isMusic() ? t('Lyrics') : t('Description or Transcript'), pickPanel, { isOn: !!s.panel && !s.panelHidden }),
    control('reload', 'reload', t('Reload Player'), () => load(false, true))
  ];
  s.buttons.replaceChildren(...items.filter(Boolean));
  if (focused) { const again = s.buttons.querySelector(`[data-id="${focused}"]`) || s.buttons.querySelector('.play-button'); again.focus({ preventScroll: true }); }
}

function drawHeader() {
  const s = session;
  const current = video();
  s.title.textContent = current.title;
  const parts = [current.channelTitle];
  if (s.queue.videos.length > 1) parts.push(t('{n} of {total}', { n: s.index + 1, total: s.queue.videos.length }) + (queueTitle(s) ? ` · ${queueTitle(s)}` : ''));
  if (s.film) parts.push(t('Playing from My Server'));
  s.subtitle.textContent = parts.filter(Boolean).join(' · ');
}

// The controls show on any input and step aside after a few seconds of playing.
function wake() {
  const s = session;
  if (!s) return;
  s.root.classList.add('awake');
  clearTimeout(s.hideTimer);
  s.hideTimer = setTimeout(() => {
    if (!session || session !== s) return;
    // Paused, or busy in the side panel: they stay.
    if (s.paused || s.failed || (s.panel && s.panelElement.contains(document.activeElement)) || s.karaoke.contains(document.activeElement)) { wake(); return; }
    s.root.classList.remove('awake');
  }, 4500);
}

// A mouse brings them up by moving, as everywhere.
onPointer(wake);

const isAwake = () => session.root.classList.contains('awake');

// ---- Loading a video

async function load(fromStart = false, isReload = false) {
  const s = session;
  const current = video();
  const start = isReload ? Math.max(0, Math.floor(s.time) - 2)
    : (!keeps(s) || fromStart ? 0 : await app('resumePosition', current.position, current.duration || 0));
  if (session !== s || video() !== current) return;
  if (!isReload) {
    const found = current.onServer ? await library('sources', current.videoID).catch(() => null) : null;
    if (session !== s || video() !== current) return;
    // Kinds this app can play; a later server may know more.
    const given = (found && found.sources) || [];
    const sharp = given.find((source) => source.kind === 'serverHigh');
    // A quality chosen on this device is the most it plays.
    const takesSharp = !!sharp && (!s.state.device.quality || QUALITY_HEIGHTS[s.state.device.quality] > 1080) && await playsSharp(sharp);
    if (session !== s || video() !== current) return;
    const held = given.filter((source) => source.kind === 'server' || (source === sharp && takesSharp));
    // The admin may want YouTube first: the copy is then what a failure goes to.
    const youtubeFirst = !!given.length && given[0].kind === 'youtube';
    s.sources = youtubeFirst ? [] : held;
    s.fallback = youtubeFirst ? held : [];
    s.usesWatchPage = false;
    s.details = null;
    s.chapters = [];
    s.chapter = -1;
    s.transcript = null;
    s.lyrics = undefined;
    s.reloads = 0;
  }
  // A fresh page: its captions show until the lyrics hide them again.
  Object.assign(s, { captionsHidden: false, clock: null, ready: false, failed: false, time: start, duration: current.duration || 0, paused: false, ended: false, lastSaved: -1, startAt: start, passedStart: false });
  s.notice.replaceChildren();
  s.root.classList.add('loading');
  // Neither is ever reused: each load gets a fresh one.
  if (s.view) s.view.remove();
  if (s.film) s.film.stop();
  s.view = s.film = null;
  clearTimeout(s.readyTimer);
  if (s.sources.length) showFilm(s, current, start); else showPage(s, current, start);
  drawHeader();
  drawButtons();
  drawTime();
  wake();
  if (keeps(s)) library('notePlayed', current.videoID);
  if (!isReload) loadDetails();
}

// The server's copy. One that can't be played hands over to YouTube at the same place.
function showFilm(s, current, start) {
  const film = createFilm(current.videoID, s.sources[0], { start, language: () => s.state.device.transcriptLanguage,
    post: (message) => {
      if (session !== s || s.film !== film) return;
      if (message.type === 'lost') leaveFilm(message.time); else onMessage(message);
    } });
  s.film = film;
  s.stage.replaceChildren(film.element);
  // A server that takes the question and never answers it.
  s.readyTimer = setTimeout(() => { if (session === s && s.film === film && !s.ready) film.lost(); }, 12_000);
}

function leaveFilm(time) {
  const s = session;
  s.sources = s.sources.slice(1);
  s.time = time;
  load(false, true);
  toast(t('The server\'s copy didn\'t play. Playing from YouTube.'));
}

// The main process says it at once when the server can't give the file any more.
window.host.onMedia((videoID) => { const s = session; if (s && s.film && video().videoID === videoID) s.film.lost(); });

// YouTube's own page.
function showPage(s, current, start) {
  const url = s.usesWatchPage
    ? `https://www.youtube.com/watch?v=${current.videoID}` + (start > 0 ? `&t=${start}s` : '')
    : `https://www.youtube-nocookie.com/embed/${current.videoID}?autoplay=1&rel=0&iv_load_policy=3&fs=0&start=${start}`;
  const view = document.createElement('webview');
  view.setAttribute('partition', 'persist:player');
  view.setAttribute('httpreferrer', REFERRER);
  view.setAttribute('tabindex', '-1');
  view.src = url;
  view.addEventListener('ipc-message', (event) => { if (session === s && s.view === view && event.channel === 'player') onMessage(event.args[0]); });
  view.addEventListener('did-fail-load', (event) => { if (session === s && s.view === view && event.isMainFrame && event.errorCode !== -3) fail(t('No connection. Check the network and try again.')); });
  view.addEventListener('render-process-gone', () => { if (session === s && s.view === view) recover(); });
  s.view = view;
  s.stage.replaceChildren(view);
  // A page that never produces a video is rebuilt once, then says so.
  s.readyTimer = setTimeout(() => { if (session === s && s.view === view && !s.ready && !s.failed) recover(); }, 25_000);
}

// YouTube can't play it: the server's copy, when it wasn't tried first.
function fallBack(s) {
  if (s.film || !s.fallback.length) return false;
  [s.sources, s.fallback] = [s.fallback, []];
  load(false, true);
  return true;
}

function recover() {
  const s = session;
  if (s.reloads >= 2) { fail(t('The player didn\'t load. Choose Reload Player to try again.')); return; }
  s.reloads++;
  load(false, true);
}

function fail(message) {
  const s = session;
  if (fallBack(s)) return;
  s.failed = true;
  s.root.classList.remove('loading');
  s.notice.replaceChildren(h('p', message));
  wake();
}

function command(name, ...values) {
  const s = session;
  if (s && s.film) return s.film.command(name, ...values);
  if (!s || !s.view) return Promise.resolve(null);
  const call = `window.__rsstube && window.__rsstube.${name}(${values.map((value) => JSON.stringify(value)).join(',')})`;
  return s.view.executeJavaScript(call).catch(() => null);
}

// ---- What the page reports

function onMessage(message) {
  const s = session;
  if (!s) return;
  if (message.type === 'ready') {
    // --debug-refuse-embed acts as a video whose uploader disabled embedding.
    if (debug['refuse-embed'] && !s.film && !s.usesWatchPage) { onPlayerError({ message: 'debug' }); return; }
    s.ready = true;
    // The video's real length: a lyrics record is picked by it.
    if (message.duration > 0) s.duration = message.duration;
    // With the real length the chapters may read differently (a time past the end).
    if (s.details && s.chaptersFor !== s.duration) loadChapters();
    clearTimeout(s.readyTimer);
    s.root.classList.remove('loading');
    command('wantCaptions', s.state.profile.settings.captionsOn);
    if (s.state.device.quality) command('setQuality', s.state.device.quality);
    command('play');
    if (s.panel === 'transcript') loadTranscript();
    syncCaptions();
    // A video that came without a description: the player's page has it.
    if (s.details === '') describeFromPage();
  } else if (message.type === 'time') {
    onTime(message);
  } else if (message.type === 'ended') {
    onEnded();
  } else if (message.type === 'error') {
    onPlayerError(message);
  }
}

function onTime(message) {
  const s = session;
  // A fresh page says 0:00 until the jump to the resume point: reports from before
  // the video is where it was started are not progress.
  if (s.startAt > 5 && message.time < s.startAt - 5 && !s.passedStart) return;
  s.passedStart = true;
  const wasPaused = s.paused;
  const hadCaptions = s.captions, hadQuality = s.quality;
  Object.assign(s, { time: message.time, duration: message.duration || s.duration, paused: message.paused, captions: message.captions, quality: message.quality });
  s.clock = { at: performance.now(), runs: !message.paused && !message.buffering };
  s.root.classList.toggle('loading', message.buffering);
  drawTime();
  if (wasPaused !== s.paused || hadCaptions !== s.captions || hadQuality !== s.quality) { drawButtons(); wake(); }
  // Saved on moves of 15 seconds or more, and on pause.
  if (Math.abs(s.time - s.lastSaved) >= 15 || (s.paused && !wasPaused)) saveProgress(s, false);
}

function saveProgress(s, closing) {
  if (!keeps(s) || !s.passedStart || !s.ready) return;
  const current = s.queue.videos[s.index];
  s.lastSaved = s.time;
  current.position = s.time;
  library('saveProgress', current.videoID, s.time, s.duration, false);
  if (closing) return;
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
  }
  // The sleep timer's End of Video: nothing plays after this one.
  if (s.sleep && s.sleep.end) { s.sleep = null; s.paused = true; drawButtons(); wake(); return; }
  if (s.repeatMode === 'one') { s.ended = false; seek(0); command('play'); return; }
  if (!next(false)) { s.paused = true; drawButtons(); wake(); }
}

// The embed refusing ("Playback on other websites has been disabled by the video
// owner", often official music videos): the video plays from YouTube's own page.
function onPlayerError(message) {
  const s = session;
  if (!s.usesWatchPage) {
    s.usesWatchPage = true;
    load(false, true);
    return;
  }
  const current = video();
  const reason = message.status === 'LOGIN_REQUIRED' ? t('YouTube wants a sign-in for this video, and RSSTube has no account.')
    : current.isMembersOnly ? t('This video is for the channel\'s members.') : (message.message || t('This video can\'t be played.'));
  if (fallBack(s)) return;
  // In a queue a video that can't play is passed over.
  if (s.queue.videos.length > 1 && step(1) !== null) {
    toast(t('Skipped “{title}”', { title: current.title }));
    next(false);
    return;
  }
  fail(reason);
}

// ---- Time, seeking and the queue

function drawTime() {
  const s = session;
  const fraction = s.duration > 0 ? Math.min(1, s.time / s.duration) : 0;
  s.bar.style.setProperty('--at', (fraction * 100).toFixed(2) + '%');
  s.elapsed.textContent = clock(s.time);
  s.remaining.textContent = s.duration > 0 ? '-' + clock(s.duration - s.time) : '';
  followChapter();
}

// ---- Chapters, as the description lists them (the server reads them: `chapters`)

// Asked once the description is known, and again when the video's real length is:
// a time past the end is no chapter, and the last one ends where the video does.
async function loadChapters() {
  const s = session;
  const current = video();
  const [text, duration] = [s.details || '', s.duration || 0];
  const found = text ? await app('chapters', text, duration) : [];
  if (session !== s || video() !== current || text !== (s.details || '')) return;
  s.chapters = Array.isArray(found) ? found : [];
  s.chaptersFor = duration;
  s.chapter = -1;
  drawChapterMarks();
  followChapter();
  drawButtons();
  if (s.panel === 'transcript') drawPanel();
}

function drawChapterMarks() {
  const s = session;
  s.marksBox.replaceChildren(...(s.duration > 0 ? s.chapters.filter((chapter) => chapter.start > 0 && chapter.start < s.duration)
    .map((chapter) => h('i', { style: `left:${(chapter.start / s.duration * 100).toFixed(2)}%` })) : []));
}

// A chapter is the one playing from its start until the next one starts.
function chapterAt(time) {
  const chapters = session.chapters;
  let found = -1;
  for (let index = 0; index < chapters.length && chapters[index].start <= time; index++) found = index;
  return found;
}

function followChapter() {
  const s = session;
  const found = chapterAt(s.time);
  if (found === s.chapter) return;
  s.chapter = found;
  s.chapterName.textContent = found < 0 ? '' : s.chapters[found].title;
  // In the transcript the chapter that plays is the heading that stands out.
  for (const heading of s.panelElement.querySelectorAll('.chapter-head')) heading.classList.toggle('current', Number(heading.dataset.chapter) === found);
}

async function pickChapter() {
  const s = session;
  const playing = chapterAt(s.time);
  const choice = await menu({ title: t('Chapters'), selected: playing < 0 ? 0 : playing,
    items: s.chapters.map((chapter, index) => ({ label: chapter.title, detail: clock(chapter.start), value: index, checked: index === playing })) });
  if (choice === null || session !== s) return;
  seek(s.chapters[choice].start);
  command('play');
}

function seek(seconds) {
  const s = session;
  const target = Math.max(0, s.duration > 0 ? Math.min(seconds, s.duration - 1) : seconds);
  s.time = target;
  s.clock = { at: performance.now(), runs: !s.paused };
  s.ended = false;
  s.passedStart = true;
  command('seek', target);
  drawTime();
  wake();
}

async function skip(forward) {
  const s = session;
  const burst = await app('skipTap', forward);
  if (session !== s) return;
  seek(s.time + burst.seconds);
  // The running total of a burst, so it's clear how far it went.
  s.badge.textContent = (burst.total > 0 ? '+' : '−') + clock(Math.abs(burst.total));
  s.badge.classList.add('shown');
  clearTimeout(s.badgeTimer);
  s.badgeTimer = setTimeout(() => s.badge.classList.remove('shown'), 900);
}

// The place `offset` steps away in the queue, or null past an end without Repeat.
function step(offset) {
  const s = session;
  const count = s.queue.videos.length;
  const target = s.index + offset;
  if (target >= 0 && target < count) return target;
  if (s.repeatMode === 'off' || count <= 1) return null;
  return ((target % count) + count) % count;
}

function moveTo(index) {
  const s = session;
  saveProgress(s, false);
  s.index = index;
  s.passedStart = false;
  load();
  if (s.onMove) s.onMove(video().videoID, s.layer);
}

function next(byHand) {
  const target = step(1);
  if (target === null) { if (byHand) toast(t('That was the last video.')); return false; }
  moveTo(target);
  return true;
}

// Previous works like a music app: a few seconds in it starts the video over,
// right at the start it goes to the one before.
function previous() {
  const s = session;
  const target = step(-1);
  if (target === null || s.time > 3) { seek(0); return; }
  moveTo(target);
}

// ---- Buttons

async function toggleCaptions() {
  const s = session;
  const isOn = !s.captions;
  s.captions = await command('setCaptions', isOn);
  // The choice lasts across videos, per profile.
  s.state.profile.settings.captionsOn = isOn;
  library('setSettings', s.state.profile.id, { captionsOn: isOn });
  if (isOn && !s.captions) toast(t('This video has no captions.'));
  drawButtons();
}

async function pickQuality() {
  const s = session;
  const available = (await command('qualities')) || [];
  const chosen = s.state.device.quality;
  const choice = await menu({ title: t('Quality'), message: s.quality ? t('Playing in {quality}.', { quality: s.quality }) : null, selected: chosen || 'auto', items: [
    { label: t('Auto'), value: 'auto', checked: !chosen },
    ...available.filter((item) => item.quality !== 'auto').map((item) => ({ label: item.label || QUALITY_NAMES[item.quality] || item.quality, value: item.quality, checked: chosen === item.quality }))
  ] });
  if (!choice) return;
  // A choice for this screen, kept for every video; a video without it gets the nearest lower one.
  s.state.device.quality = choice === 'auto' ? null : choice;
  library('setDevice', { quality: s.state.device.quality });
  command('setQuality', s.state.device.quality);
  drawButtons();
}

function toggleLater() {
  const current = video();
  current.watchLater = !current.watchLater;
  library('setWatchLater', current.videoID, current.watchLater);
  toast(current.watchLater ? t('Saved to Watch Later.') : t('Removed from Watch Later.'));
  drawButtons();
}

function toggleWatched() {
  const current = video();
  current.isWatched = !current.isWatched;
  library('setWatched', [current.videoID], current.isWatched);
  drawButtons();
}

function sleepLabel() {
  const s = session;
  if (!s.sleep) return null;
  return s.sleep.end ? t('End') : t('{n} min', { n: Math.max(1, Math.ceil((s.sleep.at - Date.now()) / 60000)) });
}

async function pickSleep() {
  const s = session;
  const choice = await menu({ title: t('Sleep Timer'), selected: s.sleep ? (s.sleep.end ? 'end' : undefined) : 'off', items: [
    s.sleep ? { label: t('Turn Off'), value: 'off' } : null,
    { label: t('End of Video'), value: 'end', checked: !!(s.sleep && s.sleep.end) },
    ...SLEEP_CHOICES.map((minutes) => ({ label: minutes === 60 ? t('1 hour') : t('{n} minutes', { n: minutes }), value: minutes }))
  ] });
  if (choice === null) return;
  s.sleep = choice === 'off' ? null : choice === 'end' ? { end: true } : { at: Date.now() + choice * 60_000 };
  drawButtons();
}

function sleepTick() {
  const s = session;
  if (!s || !s.sleep) return;
  if (s.sleep.at && Date.now() >= s.sleep.at) {
    s.sleep = null;
    command('pause');
    toast(t('Sleep timer: paused.'));
    drawButtons();
    wake();
  } else if (s.sleep.at) {
    const label = s.buttons.querySelector('[data-id="sleep"] small');
    if (label && label.textContent !== sleepLabel()) label.textContent = sleepLabel();
  }
}

// ---- Under the player: the description, or the captions as text in step

// One menu for what shows with the picture and where its words come from: a
// controller reaches every choice from the controls, never by moving through the text.
async function pickPanel() {
  const s = session;
  const music = isMusic();
  const state = s.panel === 'transcript' && s.transcript && s.transcript.state === 'ready' ? s.transcript : null;
  const shown = !s.panel ? 'none' : s.panel === 'description' ? 'description' : music ? placement() : 'transcript';
  // LRCLIB is asked only once the person says so; choosing it here is saying so.
  const turnsOn = music && !s.state.profile.isKid && s.state.profile.settings.lyricsLookup !== true;
  const sources = [...(state ? sourceItems(state) : []),
    turnsOn ? { label: 'LRCLIB', detail: t('Off. Choose it to get lyrics from lrclib.net: it\'s sent the song\'s title and artist.'), value: 'lookup' } : null].filter(Boolean);
  const retries = s.panel === 'transcript' && s.transcript && (s.transcript.state === 'failed' || s.transcript.state === 'unavailable');
  const choice = await menu({ title: music ? t('Lyrics') : t('Description or Transcript'), selected: shown, items: [
    { label: t('Nothing'), value: 'none', checked: shown === 'none' },
    { label: t('Description'), value: 'description', checked: shown === 'description' },
    ...(music ? [
      { label: t('Lyrics on the Picture'), detail: t('At the bottom, as in karaoke'), value: 'picture', checked: shown === 'picture' },
      { label: t('Lyrics Beside the Picture'), detail: t('Every line, to read and choose from'), value: 'side', checked: shown === 'side' }
    ] : [{ label: t('Transcript'), value: 'transcript', checked: shown === 'transcript' }]),
    retries ? { label: t('Try Again'), value: 'retry' } : null,
    sources.length > 1 || turnsOn ? { heading: music ? t('Lyrics From') : t('Language') } : null,
    ...(sources.length > 1 || turnsOn ? sources : [])
  ] });
  if (choice === null || choice === undefined || session !== s) return;
  if (choice === 'retry') { if (s.transcript.state === 'unavailable') s.lyrics = undefined; loadTranscript(); return; }
  if (String(choice).startsWith('from:')) { chooseSource(state, choice.slice(5)); return; }
  const panel = choice === 'picture' || choice === 'side' || choice === 'lookup' ? 'transcript' : choice;
  const patch = { details: panel };
  if (choice === 'picture' || choice === 'side') s.state.profile.settings.lyricsPlacement = patch.lyricsPlacement = choice;
  s.panel = panel === 'none' ? null : panel;
  s.panelHidden = false;
  s.state.profile.settings.details = panel;
  library('setSettings', s.state.profile.id, patch);
  if (choice === 'lookup') { answerLyricsOffer(true); drawButtons(); return; }
  // Before the video is there nothing can be read from its page: it's loaded when it is.
  if (s.panel === 'transcript' && !s.transcript && s.ready) loadTranscript();
  drawPanel();
  drawButtons();
}

// The picture at full width without giving the panel up: it comes back as it was.
function togglePanel() {
  const s = session;
  s.panelHidden = !s.panelHidden;
  if (s.panelHidden) {
    if (s.panelElement.contains(document.activeElement) || s.karaoke.contains(document.activeElement)) focus(s.root.querySelector('.play-button'));
    toast(t('Hidden. Press Y to show it again.'));
  }
  drawPanel();
  drawButtons();
}

async function loadDetails() {
  const s = session;
  const current = video();
  const filled = await library('fillDetails', current.videoID);
  if (session !== s || video() !== current) return;
  s.details = (filled && filled.details) || '';
  if (!s.details && s.ready) describeFromPage();
  s.marks = await app('timestamps', s.details);
  if (session !== s || video() !== current) return;
  drawPanel();
  loadChapters();
}

async function describeFromPage() {
  const s = session;
  // The server's copy has no page to read.
  if (s.film) return;
  const current = video();
  // The page's data arrives a moment after the video element does.
  for (let attempt = 0; attempt < 4 && !s.details; attempt++) {
    const text = await command('description');
    if (session !== s || video() !== current) return;
    if (text) { s.details = text; s.marks = await app('timestamps', text); drawPanel(); loadChapters(); return; }
    await new Promise((resolve) => setTimeout(resolve, 1500));
  }
}

// ---- Lyrics from LRCLIB, in a Music playlist of a profile that turned them on

const wantsLyrics = () => isSongIn(session) && session.state.profile.settings.lyricsLookup === true;
// Not asked yet: the panel offers it once, never to a kid profile.
const offersLyrics = () => isSongIn(session) && session.state.profile.settings.lyricsLookup === null && !session.state.profile.isKid;

// What the library has for this video, asked once per play: {state: 'found' | 'none'
// | 'unavailable', …}, or null when lyrics aren't wanted here.
async function libraryLyrics() {
  const s = session;
  const current = video();
  if (!wantsLyrics()) return null;
  if (s.lyrics === undefined) {
    const answer = await app('lyrics', current.videoID, current.fromPlaylistID || s.queue.playlistID, s.duration);
    if (session !== s || video() !== current) return null;
    s.lyrics = answer || { state: 'none' };
  }
  return s.lyrics;
}

function answerLyricsOffer(isOn) {
  const s = session;
  s.state.profile.settings.lyricsLookup = isOn;
  library('setSettings', s.state.profile.id, { lyricsLookup: isOn });
  focus(s.root.querySelector('.play-button'));
  if (isOn && s.ready) loadTranscript(); else drawPanel();
}

// The video's caption tracks. A request made while the player loads can go
// unanswered: asked three times.
async function captionTracks(s, current) {
  for (let attempt = 0; attempt < 3; attempt++) {
    const tracks = (await command('captionTracks')) || [];
    if (session !== s || video() !== current || tracks.length) return tracks;
    if (attempt < 2) await new Promise((resolve) => setTimeout(resolve, 1500));
  }
  return [];
}

// Lyrics are timed for a recording, and the video is often not that recording. Its
// captions are timed to the video itself, so the lyrics are fitted to them once.
async function fitLyrics(s, current, found, tracks) {
  let allRead = true;
  for (const index of tracks.length ? await app('lyricsTracks', tracks) : []) {
    const json = await command('loadCaptions', index);
    if (session !== s || video() !== current) return found;
    if (!json) { allRead = false; continue; }
    const fitted = await app('fitLyrics', current.videoID, json);
    if (fitted) return fitted;
  }
  // Captions that didn't load are asked again on the next play; ones that said nothing aren't.
  if (allRead) app('lyricsChecked', current.videoID, tracks.length > 0);
  return { ...found, needsTiming: false };
}

// A song's instrumental breaks become rows of their own, where the server says they
// are (`songBreaks`): three dots that fill until the next line. `state.words` stays
// the lines as they came; `state.lines` is what shows.
async function addBreaks(state) {
  const s = session;
  const current = video();
  if (!isMusic() || !state.isTimed) return;
  const rows = await app('songBreaks', state.words);
  // Something else shows by now, or the song has no break at all.
  if (session !== s || video() !== current || s.transcript !== state || !Array.isArray(rows) || !rows.some((row) => row.isBreak)) return;
  state.lines = rows;
  drawPanel();
}

// A break's three dots, and how far through it the song is: each fills in turn.
const breakDots = () => h('span.dots', { 'aria-label': t('Instrumental') }, h('i'), h('i'), h('i'));
function fillDots(element, line, time) {
  const through = line.end > line.start ? Math.min(1, Math.max(0, (time - line.start) / (line.end - line.start))) : 1;
  const dots = element.querySelectorAll('.dots i');
  dots.forEach((dot, index) => dot.style.setProperty('--fill', (Math.min(1, Math.max(0, through * dots.length - index)) * 100).toFixed(1) + '%'));
}

// `pick`: 'library' or a caption track's index, chosen in the panel's menu; null
// leaves the choice to the rules.
async function loadTranscript(pick = null) {
  const s = session;
  const current = video();
  const stale = () => session !== s || video() !== current;
  s.transcript = { state: 'loading' };
  drawPanel();
  const answer = await libraryLyrics();
  if (stale()) return;
  let found = answer && answer.state === 'found' ? answer : null;
  const prefersYouTube = pick !== null ? pick !== 'library' : (found ? found.prefersYouTube : null);
  const showLyrics = (tracks) => { s.transcript = { state: 'ready', source: 'library', lines: found.lines, words: found.lines, isTimed: found.isTimed, tracks, track: null, library: found, current: -1 }; drawPanel(); addBreaks(s.transcript); };
  // Timed lyrics are shown at once: the captions are only needed to fit them.
  const early = found && (await app('lyricsSource', found, null, prefersYouTube)) === 'library';
  if (stale()) return;
  if (early) showLyrics([]);

  const tracks = await captionTracks(s, current);
  if (stale()) return;
  if (found && found.needsTiming) {
    const fitted = await fitLyrics(s, current, found, tracks);
    if (stale()) return;
    s.lyrics = found = fitted;
  }
  const source = await app('lyricsSource', found, tracks.length > 0, prefersYouTube);
  if (stale()) return;
  if (source === 'library') {
    if (!early || tracks.length || s.transcript.words !== found.lines) showLyrics(tracks);
    return;
  }
  if (source === 'captions') {
    const track = (typeof pick === 'number' && tracks.find((item) => item.index === pick)) || tracks[await app('bestTrack', tracks, s.state.device.transcriptLanguage)];
    for (let attempt = 0; attempt < 2; attempt++) {
      const json = await command('loadCaptions', track.index);
      if (stale()) return;
      const lines = json ? await app('parseCaptions', json) : null;
      if (stale()) return;
      if (lines) { s.transcript = { state: 'ready', source: 'captions', lines, words: lines, isTimed: true, tracks, track, library: found, current: -1 }; drawPanel(); addBreaks(s.transcript); return; }
      await new Promise((resolve) => setTimeout(resolve, 1500));
      if (stale()) return;
    }
    s.transcript = { state: 'failed' };
  } else {
    s.transcript = { state: answer ? (answer.state === 'unavailable' ? 'unavailable' : 'noLyrics') : 'none' };
  }
  drawPanel();
}

// Where the text is from: the library first, with the song it matched, then the
// video's caption tracks.
function sourceItems(state) {
  const found = state.library;
  const prefix = found || isMusic() ? 'YouTube: ' : '';
  return [
    found ? { label: 'LRCLIB', detail: [found.track, found.artist].filter(Boolean).join(' · ') || null, value: 'from:library', checked: state.source === 'library' } : null,
    ...state.tracks.map((track) => ({ label: prefix + track.name + (track.kind === 'asr' && !/auto/i.test(track.name) ? ` · ${t('generated')}` : ''), value: 'from:' + track.index,
      checked: state.source === 'captions' && track.index === state.track.index }))
  ].filter(Boolean);
}

// The pick is kept for the video, and a track's language for the device.
function chooseSource(state, value) {
  const s = session;
  const found = state.library;
  const choice = value === 'library' ? 'library' : Number(value);
  if (found) {
    s.lyrics = { ...found, prefersYouTube: choice !== 'library' };
    app('preferCaptions', video().videoID, choice !== 'library');
  }
  const picked = choice !== 'library' && state.tracks.find((track) => track.index === choice);
  if (picked) {
    s.state.device.transcriptLanguage = picked.languageCode;
    library('setDevice', { transcriptLanguage: picked.languageCode });
  }
  loadTranscript(choice);
}

// The name of where the text came from, above it beside the picture. With more than
// one source it opens the menu that switches them, the same one as the Lyrics button.
function sourceControl(state) {
  const found = state.library;
  const name = state.source === 'library'
    ? (!found.isTimed ? t('LRCLIB, not timed') : found.isFitted ? t('LRCLIB, fitted') : 'LRCLIB')
    : (found || state.tracks.length < 2 ? `YouTube: ${state.track.name}` : state.track.name);
  if (state.tracks.length + (found ? 1 : 0) < 2) return h('small.dim', name);
  return button('pill.small', { dataset: { key: 'source' }, onclick: pickPanel }, name);
}

const isMusic = () => isSongIn(session);
const placement = () => (session.state.profile.settings.lyricsPlacement === 'side' ? 'side' : 'picture');

// A song's lyrics go over the picture unless the profile put them beside it. Words
// without times can't follow the song: they're text to read, beside it.
function showsOnPicture() {
  const s = session;
  if (!isMusic() || s.panel !== 'transcript' || placement() !== 'picture') return false;
  return !(s.transcript && s.transcript.state === 'ready' && !s.transcript.isTimed);
}

const messageFor = (state) => ({ none: t('This video has no captions.'), failed: t('The captions didn\'t load.'),
  noLyrics: t('No lyrics found for this song.'), unavailable: t('The lyrics library didn\'t answer.') }[state.state] || null);

// A third party is only asked once the person said so: offered once, above the text.
function lyricsOffer() {
  if (!offersLyrics()) return null;
  return h('div.offer',
    h('p', t('Get lyrics from lrclib.net, a free lyrics library? RSSTube sends it the song\'s title and artist, and nothing about you.')),
    h('div.buttons', { dataset: { row: '' } },
      button('pill.small.primary', { dataset: { key: 'lyrics-on' }, onclick: () => answerLyricsOffer(true) }, t('Turn On')),
      button('pill.small', { dataset: { key: 'lyrics-off' }, onclick: () => answerLyricsOffer(false) }, t('Not Now'))));
}

function drawPanel() {
  const s = session;
  if (!s) return;
  const panel = s.panelElement;
  const onPicture = showsOnPicture();
  drawKaraoke(onPicture && !s.panelHidden);
  const isShown = !!s.panel && !s.panelHidden && !onPicture;
  s.root.classList.toggle('with-panel', isShown);
  if (s.transcript) s.transcript.elements = null;
  if (!isShown) { panel.replaceChildren(); return; }
  if (s.panel === 'description') {
    const body = h('div.details-body', { dataset: { row: 'trap' } });
    const text = s.details;
    if (text === null) body.append(h('p.dim', t('Loading…')));
    else if (!text) body.append(h('p.dim', t('This video has no description.')));
    else body.append(...describe(text, s.marks || []));
    panel.replaceChildren(h('h2', t('Description')), body);
    return;
  }
  const heading = isMusic() ? t('Lyrics') : t('Transcript');
  const offer = lyricsOffer();
  const state = s.transcript || { state: 'loading' };
  if (state.state !== 'ready') {
    const retries = state.state === 'failed' || state.state === 'unavailable';
    // replaceChildren would write a missing part out as the word "null".
    panel.replaceChildren(...[h('h2', heading), offer, h('p.dim', messageFor(state) || t('Loading…')),
      retries ? button('pill', { onclick: () => { if (state.state === 'unavailable') s.lyrics = undefined; loadTranscript(); } }, t('Try Again')) : null].filter(Boolean));
    return;
  }
  // A redraw (lyrics fitted, the sources known) keeps the place of whoever is reading.
  const focused = panel.contains(document.activeElement) ? document.activeElement.dataset : null;
  const body = h('div.details-body.lines', { dataset: { row: 'trap' } });
  // Each chapter is a heading with its time, before the first line said in it.
  // Lyrics have none: a song's description lists other things.
  const chapters = state.isTimed && !isMusic() ? s.chapters : [];
  let headed = 0;
  const head = (upTo) => {
    for (; headed < chapters.length && chapters[headed].start <= upTo; headed++) {
      const chapter = chapters[headed];
      body.appendChild(button('chapter-head' + (headed === s.chapter ? '.current' : ''), { dataset: { scroll: 'center', key: 'chapter:' + headed, chapter: headed },
        onclick: () => { seek(chapter.start); command('play'); } }, h('span.time', clock(chapter.start)), chapter.title));
    }
  };
  state.elements = state.lines.map((line, index) => {
    head(line.start);
    // An instrumental break: three dots, and choosing them plays from its start.
    if (line.isBreak) return body.appendChild(button('line.break', { dataset: { scroll: 'center', index }, onclick: () => { seek(line.start); command('play'); } }, breakDots()));
    // A gap between verses, in lyrics that came without times.
    if (!line.text) return body.appendChild(h('div.verse-gap'));
    // The text works as a progress bar: choosing a line plays from it. Lyrics without
    // times are text to read: every line at full strength, and choosing one does nothing.
    const element = button(state.isTimed ? 'line' : 'line.plain', { dataset: { scroll: 'center', index },
      onclick: state.isTimed ? () => { seek(line.start); command('play'); } : null }, line.text);
    return body.appendChild(element);
  });
  // Chapters after the last thing said.
  head(Infinity);
  panel.replaceChildren(...[h('h2', heading, sourceControl(state)), offer, body].filter(Boolean));
  if (focused) {
    const again = focused.index !== undefined ? state.elements[Number(focused.index)] : focused.key ? panel.querySelector(`[data-key="${focused.key}"]`) : null;
    s.restoresFocus = true;
    if (again && again.matches('[data-f]')) again.focus({ preventScroll: true });
    s.restoresFocus = false;
  }
  state.current = -1;
  followTranscript();
  startClock();
}

// Over the picture, as in karaoke: the line being sung, and the next one smaller
// under it. Only the lines' transform and opacity change, so the slide is smooth.
function drawKaraoke(isOn) {
  const s = session;
  const box = s.karaoke;
  const focusedKey = box.contains(document.activeElement) ? document.activeElement.dataset.key : null;
  const state = s.transcript;
  const lines = isOn && state && state.state === 'ready' ? state.lines.filter((line) => line.text || line.isBreak) : [];
  s.sing = null;
  if (!isOn) {
    box.replaceChildren();
  } else {
    // A note on why there's nothing to sing shows with the controls, not over the video.
    const note = state && state.state !== 'ready' ? messageFor(state) : null;
    const track = lines.length ? h('div.karaoke-track', ...lines.map((line) => (line.isBreak ? h('p.sung', breakDots()) : h('p.sung', line.text)))) : null;
    box.replaceChildren(...[lyricsOffer(), note ? h('p.karaoke-note', note) : null, track ? h('div.karaoke-window', track) : null].filter(Boolean));
    if (track) s.sing = { lines, elements: [...track.children], track, anchor: null, mode: null };
  }
  box.classList.toggle('singing', !!s.sing);
  if (focusedKey) {
    const again = box.querySelector(`[data-key="${focusedKey}"]`);
    focus(again || s.root.querySelector('.play-button'));
  }
  syncCaptions();
  if (s.sing) { followKaraoke(); startClock(); }
}

// YouTube's captions are hidden while the lyrics show over them, on this page only.
function syncCaptions() {
  const s = session;
  const hides = !!s.sing && s.ready;
  if (hides === s.captionsHidden) return;
  s.captionsHidden = hides;
  command('hideCaptions', hides);
  drawButtons();
}

// The page reports the time four times a second, and a moment late. Lines changing
// on those reports land up to a quarter second after the singer: in between, the
// time runs on here from the last report, and every report sets it right again.
function now() {
  const s = session;
  if (!s.clock || !s.clock.runs) return s.time;
  return s.time + Math.min(1, (performance.now() - s.clock.at) / 1000);
}
// A line shows a touch early: the eye needs a moment to start reading it.
const LEAD = 0.15;
// After a line ends it stays current a few seconds: an instrumental break has none.
const LINGER = 4;

function startClock() {
  const s = session;
  if (!s || s.frame) return;
  const tick = () => {
    s.frame = null;
    if (session !== s) return;
    const sings = followKaraoke();
    const reads = followTranscript();
    if (sings || reads) s.frame = requestAnimationFrame(tick);
  };
  s.frame = requestAnimationFrame(tick);
}

// The line being sung sits at a fixed place; before the first line and in a long
// break the next one waits there, dimmer, so it's ready to read. Returns whether
// there is anything to follow.
function followKaraoke() {
  const s = session;
  const sing = s.sing;
  if (!sing || !sing.track.isConnected) return false;
  const time = now() + LEAD;
  let found = -1;
  for (let index = 0; index < sing.lines.length && sing.lines[index].start <= time; index++) found = index;
  const singing = found >= 0 && time <= sing.lines[found].end + LINGER;
  // After the last line: nothing.
  const anchor = singing ? found : found + 1 < sing.lines.length ? found + 1 : -1;
  const mode = singing ? 'current' : 'waiting';
  if (singing && sing.lines[found].isBreak) fillDots(sing.elements[found], sing.lines[found], time);
  if (anchor === sing.anchor && mode === sing.mode) return true;
  sing.anchor = anchor;
  sing.mode = mode;
  sing.elements.forEach((element, index) => {
    element.className = 'sung' + (anchor < 0 ? '' : index === anchor ? ' ' + mode : index === anchor - 1 ? ' past' : index === anchor + 1 ? ' next' : '');
  });
  if (anchor >= 0) {
    // The line's bottom rests a line's height above the window's: room for the next one.
    const element = sing.elements[anchor];
    const rem = parseFloat(getComputedStyle(document.documentElement).fontSize);
    const rest = sing.track.parentElement.clientHeight - 3.4 * rem;
    sing.track.style.transform = `translateY(${Math.round(rest - element.offsetTop - element.offsetHeight)}px)`;
  }
  return true;
}

// Beside the picture, the current line is marked and kept in view. Returns whether
// there is anything to follow.
function followTranscript() {
  const s = session;
  const state = s.transcript;
  if (s.panelHidden || !state || state.state !== 'ready' || !state.elements || !state.isTimed) return false;
  const time = now() + LEAD;
  let found = -1;
  for (let index = 0; index < state.lines.length && state.lines[index].start <= time; index++) found = index;
  if (found >= 0 && time > state.lines[found].end + LINGER) found = -1;
  if (found >= 0 && state.lines[found].isBreak && state.elements[found]) fillDots(state.elements[found], state.lines[found], time);
  if (found === state.current) return true;
  if (state.current >= 0 && state.elements[state.current]) state.elements[state.current].classList.remove('current');
  state.current = found;
  if (found < 0) return true;
  const element = state.elements[found];
  element.classList.add('current');
  // The text follows the video, unless someone is moving through it themselves.
  if (!s.panelElement.contains(document.activeElement)) element.scrollIntoView({ block: 'center', behavior: 'smooth' });
  return true;
}

// A description with its chapter times as buttons that seek. Links are shown as
// text: nothing in the player leads out of the app.
function describe(text, marks) {
  const nodes = [];
  let offset = 0;
  for (const line of text.split('\n')) {
    const paragraph = h('p');
    let from = 0;
    for (const mark of marks.filter((item) => item.index >= offset && item.index < offset + line.length)) {
      const at = mark.index - offset;
      paragraph.append(line.slice(from, at),
        button('stamp', { dataset: { scroll: 'nearest' }, onclick: () => { seek(mark.seconds); command('play'); } }, line.slice(at, at + mark.length)));
      from = at + mark.length;
    }
    paragraph.append(line.slice(from) || '\u00a0');
    nodes.push(paragraph);
    offset += line.length + 1;
  }
  return nodes;
}

// ---- Input

function onAction(action) {
  const s = session;
  if (!s) return false;
  const awake = isAwake();
  const onBar = document.activeElement === s.bar;
  const inPanel = s.panelElement.contains(document.activeElement) || s.karaoke.contains(document.activeElement);
  if (action === 'play') { command('toggle'); wake(); return true; }
  if (action === 'rewind') { skip(false); return true; }
  if (action === 'forward') { skip(true); return true; }
  if (action === 'previous') { if (s.queue.videos.length > 1) previous(); else seek(0); return true; }
  if (action === 'next') { if (s.queue.videos.length > 1) next(true); return true; }
  // Y puts the panel away and brings it back; with none chosen yet, it asks which.
  if (action === 'menu') { if (s.panel) togglePanel(); else pickPanel(); wake(); return true; }
  if (inPanel) { wake(); if (action === 'back') { focus(s.root.querySelector('.play-button')); return true; } return false; }
  // With the controls out of the way, the directions are the remote's skip keys
  // and OK is play or pause.
  if (!awake) {
    if (action === 'left') { skip(false); return true; }
    if (action === 'right') { skip(true); return true; }
    if (action === 'ok') { command('toggle'); wake(); focus(s.root.querySelector('.play-button')); return true; }
    if (action === 'up' || action === 'down') { wake(); focus(s.root.querySelector('.play-button')); return true; }
    return false;
  }
  wake();
  if (onBar && action === 'left') { skip(false); return true; }
  if (onBar && action === 'right') { skip(true); return true; }
  if (onBar && action === 'ok') { command('toggle'); return true; }
  // Back first puts the controls away while a video plays; again, it leaves.
  if (action === 'back' && !s.paused && !s.failed && s.ready) { s.root.classList.remove('awake'); return true; }
  return false;
}

// For the checks in scripts/: what the player is doing right now.
export function snapshot() {
  const s = session;
  return s ? { videoID: video().videoID, index: s.index, time: s.time, duration: s.duration, paused: s.paused, ready: s.ready,
    failed: s.failed, usesWatchPage: s.usesWatchPage, from: s.film ? 'server' : 'youtube', quality: s.quality || null, captions: !!s.captions,
    transcript: s.transcript ? (s.transcript.state === 'ready' ? s.transcript.lines.length : s.transcript.state) : null,
    breaks: s.transcript && s.transcript.state === 'ready' ? s.transcript.lines.filter((line) => line.isBreak).map((line) => [Math.round(line.start), Math.round(line.end)]) : [],
    source: s.transcript && s.transcript.state === 'ready' ? s.transcript.source : null,
    onPicture: !!s.sing, captionsHidden: s.captionsHidden,
    sung: s.sing && s.sing.anchor >= 0 ? { index: s.sing.anchor, mode: s.sing.mode, start: s.sing.lines[s.sing.anchor].start, words: s.sing.lines[s.sing.anchor].text.split(' ').slice(0, 3).join(' ') } : null,
    now: now(),
    lyrics: s.lyrics ? { state: s.lyrics.state, isTimed: s.lyrics.isTimed, isFitted: s.lyrics.isFitted, track: s.lyrics.track, artist: s.lyrics.artist } : null,
    details: s.details === null ? null : s.details.length,
    chapters: s.chapters.map((chapter) => chapter.title), chapter: s.chapter >= 0 ? s.chapters[s.chapter].title : null } : null;
}
export const debugCommand = (name, ...values) => command(name, ...values);
export const debugActions = { skip, seek, next, previous };
