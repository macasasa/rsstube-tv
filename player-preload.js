'use strict';
// Runs inside the player's page (YouTube's embed, or its watch page as a fallback)
// before any of YouTube's scripts. It does layers two and three of the ad blocking,
// leaves only the picture and captions on screen, and is the bridge between the page
// and the app: it reports what the video is doing and takes the app's commands.

const { ipcRenderer } = require('electron');

const post = (type, detail = {}) => { try { ipcRenderer.sendToHost('player', { type, ...detail }); } catch { /* page is going away */ } };

// ---- Layer two: the player never learns when to show ads.
// YouTube's player reads its ad schedule from `adPlacements` and friends in its
// config JSON. Deleting those keys before it reads them means no ad is scheduled.
// This is uBlock Origin's json-prune.
(() => {
  const KEYS = ['adPlacements', 'adSlots', 'playerAds', 'adBreakHeartbeatParams', 'adParams'];
  const prune = (value) => {
    try {
      if (value && typeof value === 'object') {
        const removed = KEYS.filter((key) => key in value);
        for (const key of removed) delete value[key];
        if (removed.length) post('pruned', { keys: removed });
        if (value.playerResponse) prune(value.playerResponse);
        if (Array.isArray(value)) value.forEach((item) => item && item.playerResponse && prune(item.playerResponse));
      }
    } catch { /* never break the page over an ad */ }
    return value;
  };
  const parse = JSON.parse;
  JSON.parse = function () { return prune(parse.apply(this, arguments)); };
  const json = Response.prototype.json;
  Response.prototype.json = function () { return json.apply(this, arguments).then(prune); };
  for (const name of ['ytInitialPlayerResponse', 'playerResponse']) {
    let stored;
    try {
      Object.defineProperty(window, name, { configurable: true, get() { return stored; }, set(value) { stored = prune(value); } });
    } catch { /* already defined */ }
  }
})();

// ---- What's on screen: the video and its captions, nothing else.
// Everything is hidden by visibility, which YouTube's stacking order can't beat; the
// app draws its own controls over the page, made for a controller.
const CSS = `
html, body { background: #000 !important; overflow: hidden !important; }
body * { visibility: hidden !important; }
.html5-video-player, .html5-video-container, video.html5-main-video,
.ytp-caption-window-container, .ytp-caption-window-container *,
.caption-window, .caption-window * { visibility: visible !important; }
.html5-video-player { position: fixed !important; inset: 0 !important; width: 100vw !important; height: 100vh !important;
  z-index: 2147483647 !important; background: #000 !important; }
.html5-video-container { width: 100% !important; height: 100% !important; }
video.html5-main-video { width: 100vw !important; height: 100vh !important; left: 0 !important; top: 0 !important;
  object-fit: contain !important; }
.video-ads, .ytp-ad-module, .ytp-ad-overlay-container, .ytp-ad-image-overlay, .ytp-ad-player-overlay,
.ytp-paid-content-overlay, .ytp-ce-element, .ytp-pause-overlay, .ytp-endscreen-content, .ytp-cards-teaser,
.ytp-suggested-action, .ytp-featured-product { display: none !important; }
`;

function addStyle() {
  if (document.getElementById('rsstube-style') || !document.documentElement) return;
  const style = document.createElement('style');
  style.id = 'rsstube-style';
  style.textContent = CSS;
  document.documentElement.appendChild(style);
}

// ---- The bridge
const playerElement = () => document.querySelector('.html5-video-player');
const videoElement = () => document.querySelector('video.html5-main-video') || document.querySelector('video');
const expectedID = () => new URLSearchParams(location.search).get('v') || (location.pathname.match(/\/embed\/([\w-]{11})/) || [])[1] || null;

let isReady = false;
let mutedForAd = false;
let reportedError = false;
let reportedEnd = false;
let wantsCaptions = null;
let appliedOnce = false;
let lastNudge = Date.now();

function playerResponse() {
  const player = playerElement();
  if (!player || !player.getPlayerResponse) return null;
  try {
    const response = player.getPlayerResponse();
    // Right after a load it can still be the last video's.
    return response && response.videoDetails && response.videoDetails.videoId === expectedID() ? response : null;
  } catch { return null; }
}

function captionsOn() {
  const player = playerElement();
  try { return !!(player && player.isSubtitlesOn && player.isSubtitlesOn()); } catch { return false; }
}

function qualityLabel() {
  const player = playerElement();
  try {
    const current = player.getPlaybackQuality();
    const data = (player.getAvailableQualityData && player.getAvailableQualityData()) || [];
    const found = data.find((item) => item.quality === current);
    return found ? found.qualityLabel : null;
  } catch { return null; }
}

// Layer three: if an ad starts anyway, mute it, jump to its end and press Skip.
function handleAd() {
  const player = playerElement();
  const video = videoElement();
  const showing = !!player && player.classList.contains('ad-showing');
  if (showing && video) {
    if (!video.muted) { video.muted = true; mutedForAd = true; }
    if (Number.isFinite(video.duration) && video.duration > 0) video.currentTime = video.duration;
    document.querySelectorAll('.ytp-ad-skip-button, .ytp-ad-skip-button-modern, .ytp-skip-ad-button').forEach((button) => button.click());
    post('ad');
  } else if (mutedForAd && video) {
    video.muted = false;
    if (player && player.unMute) player.unMute();
    mutedForAd = false;
  }
  return showing;
}

// The embed refusing to play: its error screen, or the player's own answer
// ("Playback on other websites has been disabled by the video owner").
function checkError() {
  if (reportedError) return;
  const screen = document.querySelector('.ytp-error, .ytp-embed-error');
  let reason = screen ? (screen.textContent || '').trim() : null;
  const response = playerResponse();
  const status = response && response.playabilityStatus;
  if (!reason && status && ['UNPLAYABLE', 'ERROR', 'LOGIN_REQUIRED'].includes(status.status)) reason = status.reason || status.status;
  // YouTube's newer refusal draws no error screen and gives no player response; the
  // player's own record of the video says it isn't playable ("auth", for one).
  if (!reason) {
    const player = playerElement();
    let data = null;
    try { data = player && player.getVideoData && player.getVideoData(); } catch { /* not ready */ }
    if (data && data.video_id === expectedID() && (data.errorCode || data.isPlayable === false) && videoElement() && videoElement().readyState === 0) {
      reason = String(data.errorCode || 'unplayable');
    }
  }
  if (!reason) return;
  reportedError = true;
  post('error', { message: reason.slice(0, 300), status: status ? status.status : null });
}

function tick() {
  addStyle();
  const video = videoElement();
  const player = playerElement();
  if (!video || !player) { checkError(); return; }
  const ad = handleAd();
  checkError();
  // YouTube doesn't honour `autoplay=1` for every video: some sit at the big play
  // button. A player that's there and hasn't started is started, and asked again
  // every two seconds until it does.
  if (!isReady && !ad && video.readyState === 0 && player.playVideo && Date.now() - lastNudge > 2000) {
    lastNudge = Date.now();
    try { player.playVideo(); } catch { /* not ready for commands yet */ }
  }
  if (!isReady && video.readyState >= 1 && !ad) {
    isReady = true;
    post('ready', { duration: video.duration || 0 });
  }
  if (!isReady || ad) return;
  // The profile's captions choice, once per video: the track list isn't known earlier.
  if (!appliedOnce && !video.paused && video.currentTime > 0.3) {
    appliedOnce = true;
    if (wantsCaptions !== null && wantsCaptions !== captionsOn() && player.toggleSubtitles) player.toggleSubtitles();
  }
  post('time', {
    time: video.currentTime || 0,
    duration: Number.isFinite(video.duration) ? video.duration : 0,
    paused: video.paused,
    buffering: !video.paused && video.readyState < 3,
    captions: captionsOn(),
    quality: qualityLabel()
  });
}

window.addEventListener('DOMContentLoaded', () => {
  addStyle();
  setInterval(tick, 250);
});

document.addEventListener('ended', (event) => {
  const player = playerElement();
  if (!(event.target instanceof HTMLVideoElement) || (player && player.classList.contains('ad-showing')) || reportedEnd) return;
  reportedEnd = true;
  post('ended');
}, true);

// What the app can ask of the page. YouTube ignores direct `currentTime` changes on
// its stream, so seeking and pausing go through its own player.
window.__rsstube = {
  play() { const player = playerElement(); if (player && player.playVideo) player.playVideo(); else if (videoElement()) videoElement().play(); },
  pause() { const player = playerElement(); if (player && player.pauseVideo) player.pauseVideo(); else if (videoElement()) videoElement().pause(); },
  toggle() { const video = videoElement(); if (!video) return; if (video.paused) this.play(); else this.pause(); },
  seek(seconds) {
    const player = playerElement();
    reportedEnd = false;
    if (player && player.seekTo) player.seekTo(Math.max(0, seconds), true);
    else if (videoElement()) videoElement().currentTime = Math.max(0, seconds);
  },
  time() { const video = videoElement(); return video ? video.currentTime : 0; },
  setCaptions(isOn) {
    wantsCaptions = isOn;
    const player = playerElement();
    if (isOn !== null && player && player.toggleSubtitles && isOn !== captionsOn()) player.toggleSubtitles();
    return captionsOn();
  },
  wantCaptions(isOn) { wantsCaptions = isOn; },
  // While the app shows a song's lyrics over the picture, YouTube's captions would be
  // a second, clashing line of text: they're hidden, not turned off, so the
  // profile's captions choice is untouched.
  hideCaptions(isHidden) {
    let style = document.getElementById('rsstube-no-captions');
    if (isHidden && !style && document.documentElement) {
      style = document.createElement('style');
      style.id = 'rsstube-no-captions';
      style.textContent = '.ytp-caption-window-container, .caption-window { display: none !important; }';
      document.documentElement.appendChild(style);
    } else if (!isHidden && style) style.remove();
    return isHidden;
  },
  // [{quality: 'hd1080', label: '1080p'}], best first.
  qualities() {
    const player = playerElement();
    try {
      const data = (player.getAvailableQualityData && player.getAvailableQualityData()) || [];
      return data.map((item) => ({ quality: item.quality, label: item.qualityLabel }));
    } catch { return []; }
  },
  // A quality the video lacks falls back to the nearest lower one; null is Auto.
  setQuality(quality) {
    const player = playerElement();
    if (!player || !player.setPlaybackQualityRange) return;
    if (!quality) { player.setPlaybackQualityRange('auto', 'auto'); return; }
    const levels = (player.getAvailableQualityLevels && player.getAvailableQualityLevels()) || [];
    const order = ['highres', 'hd2880', 'hd2160', 'hd1440', 'hd1080', 'hd720', 'large', 'medium', 'small', 'tiny'];
    const target = order.slice(Math.max(0, order.indexOf(quality))).find((level) => levels.includes(level));
    if (target) player.setPlaybackQualityRange(target, target);
  },
  // The page reads the caption tracks and fetches their text itself: YouTube leaves
  // a caption request from outside its player unanswered.
  captionTracks() {
    const response = playerResponse();
    const tracks = (((response || {}).captions || {}).playerCaptionsTracklistRenderer || {}).captionTracks || [];
    return tracks.map((track, index) => ({ index, languageCode: track.languageCode, kind: track.kind || null,
      name: (track.name && (track.name.simpleText || (track.name.runs || []).map((run) => run.text).join(''))) || track.languageCode }));
  },
  async loadCaptions(index) {
    const response = playerResponse();
    const tracks = (((response || {}).captions || {}).playerCaptionsTracklistRenderer || {}).captionTracks || [];
    const track = tracks[index];
    if (!track || !track.baseUrl) return null;
    try {
      const answer = await fetch(track.baseUrl + '&fmt=json3', { credentials: 'include' });
      const text = await answer.text();
      return text ? JSON.parse(text) : null;
    } catch { return null; }
  },
  description() {
    const response = playerResponse();
    return response && response.videoDetails ? (response.videoDetails.shortDescription || '') : '';
  }
};
