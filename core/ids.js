'use strict';
// YouTube's public identifiers and the URLs built from them.
//
// Everything RSSTube knows about a channel starts from its `UC…` channel ID: it is
// the only identifier the public RSS feed accepts, and unlike handles it never changes.

const ID_CHARS = /^[A-Za-z0-9_-]+$/;

const isChannelID = (v) => typeof v === 'string' && v.length === 24 && v.startsWith('UC') && ID_CHARS.test(v);
const isVideoID = (v) => typeof v === 'string' && v.length === 11 && ID_CHARS.test(v);
// Handles allow letters of any script, which YouTube permits.
const isHandle = (v) => typeof v === 'string' && /^[\p{L}\p{N}_.-]{3,30}$/u.test(v);
// List IDs are base64url too, from two characters (`WL`) to well over 34.
const isListID = (v) => typeof v === 'string' && v.length >= 2 && v.length <= 64 && ID_CHARS.test(v);

// Upload playlists share the channel ID's suffix: `UU…` is every upload, `UULF…`
// only long-form videos (no Shorts, no live streams).
function channelIDFromUploadsPlaylist(listID) {
  for (const prefix of ['UULF', 'UULV', 'UUSH', 'UUMO', 'UUMF', 'UUMS', 'UUPV', 'UU']) {
    if (listID.startsWith(prefix)) {
      const candidate = 'UC' + listID.slice(prefix.length);
      return isChannelID(candidate) ? candidate : null;
    }
  }
  return null;
}

const urls = {
  // The feed of a channel's latest 15 uploads. With `longFormOnly` it reads the
  // long-form uploads playlist, so Shorts never take one of the 15 slots.
  feed: (channelID, longFormOnly) => longFormOnly
    ? `https://www.youtube.com/feeds/videos.xml?playlist_id=UULF${channelID.slice(2)}`
    : `https://www.youtube.com/feeds/videos.xml?channel_id=${channelID}`,
  // The channel's members-only uploads. A channel without memberships has none (404).
  membersOnlyFeed: (channelID) => `https://www.youtube.com/feeds/videos.xml?playlist_id=UUMO${channelID.slice(2)}`,
  channel: (channelID) => `https://www.youtube.com/channel/${channelID}`,
  channelVideos: (channelID) => `https://www.youtube.com/channel/${channelID}/videos`,
  watch: (videoID, start = 0) => `https://www.youtube.com/watch?v=${videoID}` + (start > 0 ? `&t=${Math.floor(start)}s` : ''),
  // The privacy-enhanced embed: no recommendations wall, no sign-in nags.
  embed: (videoID, start = 0, autoplay = true) =>
    `https://www.youtube-nocookie.com/embed/${videoID}?autoplay=${autoplay ? 1 : 0}&rel=0&iv_load_policy=3&fs=0&start=${Math.max(0, Math.floor(start))}`,
  // hq720 is 1280×720 and present for nearly every modern upload; hqdefault always is.
  thumbnail: (videoID, quality = 'hq720') => `https://i.ytimg.com/vi/${videoID}/${quality}.jpg`,
  playlist: (listID) => `https://www.youtube.com/playlist?list=${listID}`,
  mix: (listID, videoID) => 'https://www.youtube.com/watch?' + (videoID ? `v=${videoID}&` : '') + `list=${listID}`,
  browseContinuation: 'https://www.youtube.com/youtubei/v1/browse?prettyPrint=false',
  oembed: (videoID) => `https://www.youtube.com/oembed?url=${encodeURIComponent('https://www.youtube.com/watch?v=' + videoID)}&format=json`
};

module.exports = { isChannelID, isVideoID, isHandle, isListID, channelIDFromUploadsPlaylist, urls };
