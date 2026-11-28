'use strict';
// A playlist sent from one RSSTube to another, iPhone and iPad included: everything
// travels in the link itself (`https://myhappy.work/rsstube/playlist/#v=1&d=…`), so
// receiving it needs no server and no account. `d` is JSON, raw-deflated and
// base64url-encoded. The format is the iOS app's; the two must read each other's links.
//
// A link is read as a stranger's text: only up to MAX_LINK, inflated only up to
// MAX_PAYLOAD, and every ID in it is checked.

const zlib = require('zlib');

const MAX_VIDEOS = 500;
const MAX_LINK = 200_000;
const MAX_PAYLOAD = 1_000_000;
const MAX_TEXT = 300;
const WEB_PAGE = 'https://myhappy.work/rsstube/playlist/';
const STARTS = ['rsstube://playlist', 'myhappy.work/rsstube/playlist', 'www.myhappy.work/rsstube/playlist'];
const ID = /^[A-Za-z0-9_-]+$/;

// Text that is meant as one of these links, read or not: a damaged one is told
// apart from "Not a YouTube link".
function isLink(text) {
  const lowered = String(text || '').trim().toLowerCase().replace(/^https?:\/\//, '');
  return STARTS.some((start) => lowered.startsWith(start));
}

// Trimmed, single-line and not endless; null when nothing is left.
function clean(text) {
  if (typeof text !== 'string') return null;
  const line = text.split(/\r?\n/).join(' ').trim();
  return line ? [...line].slice(0, MAX_TEXT).join('') : null;
}

// Only a list that can be followed: a mix or an account's list never is.
function followableListID(id) {
  if (typeof id !== 'string' || id.length < 10 || id.length > 64 || !ID.test(id)) return null;
  if (id.startsWith('RD') || id.startsWith('UU')) return null;
  return id;
}

function parameters(link) {
  const lowered = link.toLowerCase();
  if (lowered.startsWith('rsstube://')) {
    const query = link.includes('?') ? link.slice(link.indexOf('?') + 1) : '';
    return new URLSearchParams(query);
  }
  if (!link.includes('#')) return null;
  return new URLSearchParams(link.slice(link.indexOf('#') + 1));
}

// {title, kind: 'videos'|'music', listID, videos: [{videoID,title,authorName,authorChannelID,duration}]}
// or null when the text isn't such a link, is damaged, or names no usable video.
function read(text) {
  const link = String(text || '').trim();
  if (!isLink(link) || Buffer.byteLength(link) > MAX_LINK) return null;
  const params = parameters(link);
  if (!params || params.get('v') !== '1' || !params.get('d')) return null;
  let payload;
  try {
    const deflated = Buffer.from(params.get('d').replace(/-/g, '+').replace(/_/g, '/'), 'base64');
    // maxOutputLength makes a crafted link fail instead of allocating.
    const json = zlib.inflateRawSync(deflated, { maxOutputLength: MAX_PAYLOAD });
    payload = JSON.parse(json.toString('utf8'));
  } catch {
    return null;
  }
  if (!payload || !Array.isArray(payload.v)) return null;
  const seen = new Set();
  const videos = [];
  for (const item of payload.v) {
    if (!item || typeof item.i !== 'string' || item.i.length !== 11 || !ID.test(item.i) || seen.has(item.i)) continue;
    seen.add(item.i);
    const channel = typeof item.c === 'string' && item.c.length === 24 && item.c.startsWith('UC') && ID.test(item.c) ? item.c : null;
    const duration = typeof item.d === 'number' && Number.isFinite(item.d) && item.d > 0 && item.d < 1_000_000 ? item.d : null;
    videos.push({ videoID: item.i, title: clean(item.t) || '', authorName: clean(item.a), authorChannelID: channel, duration });
  }
  if (!videos.length) return null;
  return {
    title: clean(payload.t) || '',
    kind: payload.k === 'music' ? 'music' : 'videos',
    listID: followableListID(payload.l),
    videos: videos.slice(0, MAX_VIDEOS)
  };
}

function linkFor(playlist, count) {
  const items = playlist.videos.slice(0, count).map((video) => {
    const item = { i: video.videoID, t: video.title || '' };
    if (video.authorName) item.a = video.authorName;
    if (video.authorChannelID) item.c = video.authorChannelID;
    if (video.duration) item.d = Math.round(video.duration);
    return item;
  });
  if (!items.length) return null;
  const payload = { t: playlist.title || '' };
  if (playlist.kind === 'music') payload.k = 'music';
  if (playlist.listID) payload.l = playlist.listID;
  payload.v = items;
  const encoded = zlib.deflateRawSync(Buffer.from(JSON.stringify(payload), 'utf8')).toString('base64')
    .replace(/\+/g, '-').replace(/\//g, '_').replace(/=/g, '');
  return `${WEB_PAGE}#v=1&d=${encoded}`;
}

// {link, count}: the link and how many videos, from the first, it carries. Fewer than
// MAX_VIDEOS when long titles would make a link no RSSTube accepts.
function write(playlist) {
  let count = Math.min(playlist.videos.length, MAX_VIDEOS);
  while (count > 0) {
    const link = linkFor(playlist, count);
    if (!link) return null;
    const length = Buffer.byteLength(link);
    if (length <= MAX_LINK) return { link, count };
    count = Math.min(count - 1, Math.floor(count * MAX_LINK / length * 19 / 20));
  }
  return null;
}

module.exports = { isLink, read, write, MAX_VIDEOS };
