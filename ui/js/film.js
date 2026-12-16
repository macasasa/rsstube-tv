// A video the server holds as a file, in this page's own player. It takes the same
// commands as YouTube's page does (player-preload.js, window.__rsstube) and reports
// with the same messages, so the player around it needs to know no difference:
// resume, chapters, the queue, lyrics and the transcript are the ones there are.
// The main process hands the file over (app/media.js); captions are drawn here.

import { h, app } from './base.js';

// A picture that breaks while it is unpacked is tried again at the same place: after
// a graphics crash the next try is unpacked without the card (app/graphics.js).
const RETRIES = 3;

// Whether this device plays a sharper file well: its picture is in AV1 or VP9, which not
// every one unpacks, or not fast enough. The file every app plays is the next source then.
export async function playsSharp(source) {
  const video = { contentType: source.mediaType, width: source.width, height: source.height, framerate: 60, bitrate: Math.round(source.size * 8 / Math.max(1, source.duration)) };
  const able = await navigator.mediaCapabilities.decodingInfo({ type: 'file', video: { ...video, contentType: source.mediaType.replace(/, mp4a[^"]*/, '') } }).catch(() => null);
  return !!able && able.supported && able.smooth;
}

// `post(message)` hears {type: 'ready' | 'time' | 'ended' | 'lost'}, 'lost' being a
// file that can't be played any more. `language()` is the person's transcript language.
export function createFilm(videoID, source, { start, post, language }) {
  const video = h('video', { autoplay: true, preload: 'auto' });
  const words = h('div.film-captions');
  const element = h('div.film', video, words);
  const tracks = (source.captions || []).map((track, index) => ({ index, languageCode: track.languageCode, kind: track.kind || null, url: track.url, name: nameOf(track.languageCode) }));
  let at = start, retries = 0, isReady = false, wasReady = false, isOver = false;
  let isOn = false, lines = null, shown = null;

  const load = () => {
    isReady = false;
    video.src = `rsstube-media://server/${videoID}/${source.kind === 'serverHigh' ? 'video-high' : 'video'}`;
    video.play().catch(() => { /* said by its error */ });
  };
  const lost = () => { if (!isOver) { stop(); post({ type: 'lost', time: at }); } };

  video.addEventListener('loadedmetadata', () => {
    if (at > 0 && at < video.duration) video.currentTime = at;
    isReady = true;
    // Started again after a crash: the player around it was told before.
    if (!wasReady) post({ type: 'ready', duration: video.duration || 0 });
    wasReady = true;
  });
  video.addEventListener('ended', () => { if (!isOver) post({ type: 'ended' }); });
  video.addEventListener('error', () => {
    if (isOver) return;
    if (video.error && video.error.code === MediaError.MEDIA_ERR_DECODE && retries < RETRIES) { retries++; setTimeout(() => { if (!isOver) load(); }, 400); return; }
    lost();
  });

  const report = () => {
    if (!isReady) return;
    // Until the jump to the start has landed, the place is still the start.
    if (!video.seeking) at = video.currentTime;
    post({ type: 'time', time: at, duration: video.duration || 0, paused: video.paused, buffering: !video.paused && !video.ended && video.readyState < 3,
      captions: isOn, quality: video.videoHeight ? `${video.videoHeight}p` : null });
  };
  const draw = () => {
    const time = video.currentTime;
    const now = isOn && lines ? lines.filter((line) => line.start <= time && time < line.end).slice(-2).map((line) => line.text).join('\n') : '';
    if (now === shown) return;
    shown = now;
    words.replaceChildren(...(now ? [h('p', now)] : []));
  };
  const timers = [setInterval(report, 250), setInterval(draw, 80)];

  function stop() {
    isOver = true;
    timers.forEach(clearInterval);
    video.pause();
    // Lets go of the file: an element that is only dropped may go on reading.
    video.removeAttribute('src');
    video.load();
  }

  const loadCaptions = (index) => (tracks[index] ? app('heldCaptions', tracks[index].url) : Promise.resolve(null));
  async function readCaptions() {
    const index = await app('bestTrack', tracks, language());
    const json = index >= 0 ? await loadCaptions(index) : null;
    lines = (json && await app('parseCaptions', json)) || [];
  }

  const commands = {
    play: () => { video.play().catch(() => {}); },
    pause: () => video.pause(),
    toggle: () => (video.paused ? commands.play() : video.pause()),
    seek: (seconds) => { at = Math.max(0, seconds); if (isReady) video.currentTime = at; },
    time: () => at,
    // Whether captions are on now, as YouTube's page answers: not without any.
    setCaptions: (wanted) => { isOn = !!wanted && tracks.length > 0; if (isOn && !lines) readCaptions(); return isOn; },
    wantCaptions: (wanted) => { if (wanted !== null && wanted !== undefined) commands.setCaptions(wanted); },
    hideCaptions: (isHidden) => { words.hidden = isHidden; return isHidden; },
    // One file, one quality.
    qualities: () => [],
    setQuality: () => null,
    captionTracks: () => tracks,
    loadCaptions,
    description: () => ''
  };
  load();
  return { element, stop, lost, command: async (name, ...values) => (isOver || !commands[name] ? null : commands[name](...values)) };
}

function nameOf(code) {
  try { return new Intl.DisplayNames([document.documentElement.lang || 'en'], { type: 'language' }).of(code); } catch { return code; }
}
