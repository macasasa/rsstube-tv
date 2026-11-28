'use strict';
// What a link can add. Every way a link reaches the app (typed, pasted, sent from a
// phone) is read by `classify`, so the same link always gets the same question.

const { isChannelID, isVideoID, isHandle, isListID, channelIDFromUploadsPlaylist } = require('./ids');
const shared = require('./shared');

const HOSTS = new Set(['youtube.com', 'www.youtube.com', 'm.youtube.com', 'music.youtube.com',
  'youtube-nocookie.com', 'www.youtube-nocookie.com', 'youtu.be']);

// Paths that look like custom channel URLs (`youtube.com/<name>`) but aren't.
const RESERVED = new Set(['feed', 'results', 'playlist', 'watch', 'shorts', 'live', 'embed', 'channel', 'c', 'user',
  'feeds', 'about', 'account', 'premium', 'gaming', 'music', 'kids', 't', 'redirect', 'hashtag',
  'signin', 'logout', 'upload', 'post', 'source', 'v', 'e', 'attribution_link', 'oembed',
  'clip', 'show', 'podcasts', 'browse', 'trending']);

function toURL(text) {
  try {
    return new URL(text.includes('://') ? text : 'https://' + text);
  } catch {
    return null;
  }
}

function pathParts(url) {
  return url.pathname.split('/').filter(Boolean).map((part) => {
    try { return decodeURIComponent(part); } catch { return part; }
  });
}

// What was typed, reduced to what has to be looked up next:
// {channelID} | {page: url} | {video: id} | null.
function parseChannelInput(input) {
  const text = String(input || '').trim();
  if (!text) return null;
  if (isChannelID(text)) return { channelID: text };
  if (text.startsWith('@') && isHandle(text.slice(1))) return handlePage(text.slice(1));

  const url = toURL(text);
  if (!url || !HOSTS.has(url.hostname.toLowerCase())) return null;
  const parts = pathParts(url);
  const query = url.searchParams;

  if (url.hostname.toLowerCase() === 'youtu.be') {
    return isVideoID(parts[0]) ? { video: parts[0] } : null;
  }
  const first = parts[0];
  if (!first) return null;

  switch (first) {
    case 'channel':
      return isChannelID(parts[1]) ? { channelID: parts[1] } : null;
    case 'feeds': {
      if (isChannelID(query.get('channel_id'))) return { channelID: query.get('channel_id') };
      const id = query.get('playlist_id') && channelIDFromUploadsPlaylist(query.get('playlist_id'));
      return id ? { channelID: id } : null;
    }
    case 'watch':
      return isVideoID(query.get('v')) ? { video: query.get('v') } : null;
    case 'shorts': case 'live': case 'embed': case 'v': case 'e':
      return isVideoID(parts[1]) ? { video: parts[1] } : null;
    case 'c': case 'user':
      return parts[1] ? { page: `https://www.youtube.com/${first}/${encodeURIComponent(parts[1])}` } : null;
    case 'playlist': {
      const id = query.get('list') && channelIDFromUploadsPlaylist(query.get('list'));
      return id ? { channelID: id } : null;
    }
    default:
      if (first.startsWith('@') && isHandle(first.slice(1))) return handlePage(first.slice(1));
      if (parts.length > 2 || RESERVED.has(first.toLowerCase())) return null;
      return { page: `https://www.youtube.com/${encodeURIComponent(first)}` };
  }
}

const handlePage = (handle) => ({ page: `https://www.youtube.com/@${encodeURIComponent(handle)}` });

// A list's kind decides what can be done with it. A mix (`RD…`) is made up anew for
// each viewer, so it can be saved but never followed; `WL`, `LL`, `LM` belong to a
// signed-in account and can't be read at all.
function listKind(listID) {
  if (listID.startsWith('RD')) return 'mix';
  if (['WL', 'LL', 'LM'].includes(listID)) return 'personal';
  return 'playlist';
}

// {listID, videoID, kind} | null. Only `list=` matters; a channel's uploads list
// (`UU…`) is the channel itself, which parseChannelInput handles.
function parsePlaylistLink(input) {
  const text = String(input || '').trim();
  if (!text) return null;
  // A bare ID, only with the unambiguous prefixes: "LL" is more likely a typo.
  if (isListID(text) && (text.startsWith('PL') || text.startsWith('OLAK5uy_'))) {
    return { listID: text, videoID: null, kind: 'playlist' };
  }
  const url = toURL(text);
  if (!url || !HOSTS.has(url.hostname.toLowerCase())) return null;
  const list = url.searchParams.get('list');
  if (!isListID(list) || channelIDFromUploadsPlaylist(list)) return null;

  const parts = pathParts(url);
  let videoID = null;
  if (url.hostname.toLowerCase() === 'youtu.be') {
    videoID = parts[0];
  } else if (parts[0] === 'watch') {
    videoID = url.searchParams.get('v');
  } else if (['shorts', 'live', 'embed', 'v'].includes(parts[0]) && parts.length > 1) {
    // `embed/videoseries?list=` is the whole list, with no video.
    videoID = parts[1] === 'videoseries' ? null : parts[1];
  } else if (parts[0] !== 'playlist') {
    return null;
  }
  return { listID: list, videoID: isVideoID(videoID) ? videoID : null, kind: listKind(list) };
}

function isFromYouTubeMusic(input) {
  const url = toURL(String(input || '').trim());
  return !!url && url.hostname.toLowerCase() === 'music.youtube.com';
}

// The one classifier: {type: 'channel'} | {type: 'video', videoID, list} |
// {type: 'playlist', list} | {type: 'shared', playlist} | null.
function classify(text) {
  const sharedPlaylist = shared.read(text);
  if (sharedPlaylist) return { type: 'shared', playlist: sharedPlaylist };
  const list = parsePlaylistLink(text);
  if (list) return list.videoID ? { type: 'video', videoID: list.videoID, list } : { type: 'playlist', list };
  const channel = parseChannelInput(text);
  if (!channel) return null;
  return channel.video ? { type: 'video', videoID: channel.video, list: null } : { type: 'channel' };
}

// YouTube's EU consent page wraps the real one in `continue=`.
function unwrapConsent(text) {
  const url = toURL(text);
  if (url && url.hostname.toLowerCase() === 'consent.youtube.com' && url.searchParams.get('continue')) {
    return url.searchParams.get('continue');
  }
  return text;
}

// The link in what arrived: the text itself, or the first link inside other words
// ("Look at this https://youtu.be/… nice"). `allowBare` is for the Add field only:
// elsewhere a word without a dot (`@handle`, an ID) isn't taken for a link.
function findLink(input, allowBare = true) {
  const text = unwrapConsent(String(input || '').trim());
  if (!text) return null;
  if (shared.isLink(text)) return text;
  const hasDot = /[./]/.test(text);
  if ((allowBare || hasDot) && !/\s/.test(text) && classify(text)) return text;
  for (const token of text.split(/\s+/)) {
    const candidate = unwrapConsent(token.replace(/[)>\].,;!]+$/, '').replace(/^[(<[]+/, ''));
    if (/[./]/.test(candidate) && (shared.isLink(candidate) || classify(candidate))) return candidate;
  }
  return null;
}

// Every link in a longer text (what a phone sends: a few lines, each a link or
// links among words), in order, each once, and how many lines held none. A line
// that is a single word is read like the Add field, so a bare @name counts.
const MAX_LINKS = 50;
function findLinks(input) {
  const found = [];
  let unread = 0;
  for (const line of String(input || '').split(/\r?\n/)) {
    const words = line.trim().split(/\s+/).filter(Boolean);
    if (!words.length) continue;
    const links = words.map((word) => findLink(word.replace(/[)>\].,;!]+$/, '').replace(/^[(<[]+/, ''), words.length === 1)).filter(Boolean);
    if (!links.length) unread++;
    for (const link of links) if (!found.includes(link) && found.length < MAX_LINKS) found.push(link);
  }
  return { links: found, unread };
}

module.exports = { parseChannelInput, parsePlaylistLink, listKind, isFromYouTubeMusic, classify, findLink, findLinks };
