'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');

const ids = require('../core/ids');
const links = require('../core/links');
const shared = require('../core/shared');
const captions = require('../core/captions');

// The rules the app still decides in JavaScript: links (Add from Phone reads what a
// phone sent) and captions (lyrics are fitted to them). Everything else is the
// server's, tested in server/.

test('identifiers', () => {
  assert.ok(ids.isChannelID('UCXuqSBlHAE6Xw-yeJA0Tunw'));
  assert.ok(!ids.isChannelID('UCshort'));
  assert.ok(ids.isVideoID('CpD0CIuIlR8'));
  assert.ok(!ids.isVideoID('CpD0CIuIlR'));
  assert.ok(ids.isHandle('Привет_мир'));
  assert.equal(ids.channelIDFromUploadsPlaylist('UULFXuqSBlHAE6Xw-yeJA0Tunw'), 'UCXuqSBlHAE6Xw-yeJA0Tunw');
  assert.equal(ids.channelIDFromUploadsPlaylist('PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr'), null);
  assert.ok(ids.urls.feed('UCXuqSBlHAE6Xw-yeJA0Tunw', true).endsWith('playlist_id=UULFXuqSBlHAE6Xw-yeJA0Tunw'));
});

// The test list of the iOS app's docs/LINKS.md: the same link, the same question.
test('every link form is classified as documented', () => {
  const type = (text) => { const result = links.classify(text); return result && result.type; };
  const video = 'CpD0CIuIlR8';
  for (const text of [
    'https://m.youtube.com/watch?v=CpD0CIuIlR8&pp=ygUUVG9udHR1a2FydXNlbGxpIDIwMTc%3D&ra=m',
    'https://youtu.be/CpD0CIuIlR8?si=abc', 'youtube.com/shorts/CpD0CIuIlR8', 'https://www.youtube.com/live/CpD0CIuIlR8',
    'https://www.youtube-nocookie.com/embed/CpD0CIuIlR8', 'HTTPS://WWW.YOUTUBE.COM/watch?v=CpD0CIuIlR8'
  ]) {
    const result = links.classify(text);
    assert.equal(result.type, 'video', text);
    assert.equal(result.videoID, video);
    assert.equal(result.list, null);
  }
  const inList = links.classify('https://www.youtube.com/watch?v=kM7a7rajhJQ&list=PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr');
  assert.deepEqual([inList.type, inList.list.kind, inList.videoID], ['video', 'playlist', 'kM7a7rajhJQ']);
  assert.equal(links.classify('https://www.youtube.com/playlist?list=PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr').list.kind, 'playlist');
  assert.equal(type('PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr'), 'playlist');
  assert.equal(links.classify('https://www.youtube.com/embed/videoseries?list=PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr').list.videoID, null);
  const mix = links.classify('https://m.youtube.com/watch?v=j09hpp3AxIE&list=RDEMhmb8DugJKooMDZh4c1I59g&start_radio=1&ra=m');
  assert.deepEqual([mix.type, mix.list.kind], ['video', 'mix']);
  assert.equal(links.classify('https://www.youtube.com/playlist?list=RDEMhmb8DugJKooMDZh4c1I59g').list.kind, 'mix');
  assert.equal(links.classify('https://www.youtube.com/watch?v=CpD0CIuIlR8&list=WL').list.kind, 'personal');
  assert.equal(links.classify('https://www.youtube.com/playlist?list=WL').list.kind, 'personal');
  // A video in a channel's uploads list is just the video.
  assert.equal(links.classify('https://www.youtube.com/watch?v=CpD0CIuIlR8&list=UUXuqSBlHAE6Xw-yeJA0Tunw').list, null);

  for (const text of ['https://www.youtube.com/@LinusTechTips', '@LinusTechTips', 'youtube.com/@LinusTechTips/videos',
    'https://www.youtube.com/channel/UCGy7SkBjcIAgTiwkXEtPnYg/videos', 'UCGy7SkBjcIAgTiwkXEtPnYg',
    'https://www.youtube.com/c/SomeName', 'https://www.youtube.com/user/SomeName', 'youtube.com/SomeName',
    'https://www.youtube.com/feeds/videos.xml?channel_id=UCGy7SkBjcIAgTiwkXEtPnYg',
    'https://www.youtube.com/playlist?list=UULFGy7SkBjcIAgTiwkXEtPnYg']) {
    assert.equal(type(text), 'channel', text);
  }
  for (const text of ['https://www.youtube.com/results?search_query=cats', 'https://vimeo.com/12345', 'plain words',
    'https://www.youtube.com/', 'https://www.youtube.com/feed/subscriptions', 'https://www.youtube.com/hashtag/x',
    'https://www.youtubekids.com/watch?v=CpD0CIuIlR8', 'https://www.google.com/url?q=https://youtu.be/CpD0CIuIlR8',
    'vnd.youtube://CpD0CIuIlR8', 'CpD0CIuIlR8', 'https://www.youtube.com/watch/CpD0CIuIlR8',
    'https://www.youtube.com/feeds/videos.xml?playlist_id=PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr', '']) {
    assert.equal(type(text), null, text);
  }
  assert.deepEqual(links.parseChannelInput('https://www.youtube.com/channel/UCGy7SkBjcIAgTiwkXEtPnYg/videos'),
    { channelID: 'UCGy7SkBjcIAgTiwkXEtPnYg' });
  assert.deepEqual(links.parseChannelInput('@LinusTechTips'), { page: 'https://www.youtube.com/@LinusTechTips' });
});

test('a link is found inside other words, and behind the consent page', () => {
  assert.equal(links.findLink('Look at this https://youtu.be/CpD0CIuIlR8 nice'), 'https://youtu.be/CpD0CIuIlR8');
  assert.equal(links.findLink('  @LinusTechTips '), '@LinusTechTips');
  assert.equal(links.findLink('@LinusTechTips', false), null);
  assert.equal(links.findLink('nothing here'), null);
  const wrapped = 'https://consent.youtube.com/m?continue=' + encodeURIComponent('https://www.youtube.com/watch?v=CpD0CIuIlR8') + '&gl=FI';
  assert.equal(links.classify(links.findLink(wrapped)).videoID, 'CpD0CIuIlR8');
  assert.ok(links.isFromYouTubeMusic('https://music.youtube.com/playlist?list=OLAK5uy_abc'));
});

test('a shared playlist round-trips, and reads the iOS forms', () => {
  const playlist = {
    title: 'Road Trip', kind: 'music', listID: 'PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr',
    videos: [
      { videoID: 'CpD0CIuIlR8', title: 'Tonttukaruselli', authorName: 'Someone', authorChannelID: 'UCGy7SkBjcIAgTiwkXEtPnYg', duration: 194 },
      { videoID: 'kM7a7rajhJQ', title: 'Zweites — ünïcode 日本', authorName: null, authorChannelID: null, duration: null }
    ]
  };
  const { link, count } = shared.write(playlist);
  assert.equal(count, 2);
  assert.ok(link.startsWith('https://myhappy.work/rsstube/playlist/#v=1&d='));
  assert.deepEqual(shared.read(link), playlist);
  // The app scheme's form carries the same parameters in its query.
  assert.deepEqual(shared.read('rsstube://playlist?' + link.split('#')[1]), playlist);
  assert.equal(links.classify(link).type, 'shared');
  // Damaged: still meant as one of these links, but not read.
  const damaged = link.slice(0, link.length - 20);
  assert.ok(shared.isLink(damaged));
  assert.equal(shared.read(damaged), null);
  assert.equal(shared.read('https://example.com/rsstube/playlist/#v=1&d=abc'), null);
  // A mix is never followed, and bad IDs are dropped.
  const odd = shared.write({ title: 'x', kind: 'videos', listID: 'RDEMhmb8DugJKooMDZh4c1I59g', videos: [{ videoID: 'CpD0CIuIlR8', title: 'a\nb' }] });
  const read = shared.read(odd.link);
  assert.equal(read.listID, null);
  assert.equal(read.videos[0].title, 'a b');
});

test('a shared link stays under the length every RSSTube reads', () => {
  const videos = Array.from({ length: 700 }, (_, index) => ({
    videoID: ('v' + index).padEnd(11, 'x'), title: '日本語のとても長いタイトル'.repeat(18) + index + Math.random()
  }));
  const { link, count } = shared.write({ title: 'Long', kind: 'videos', listID: null, videos });
  assert.ok(Buffer.byteLength(link) <= 200_000);
  assert.ok(count > 0 && count <= 500);
  assert.equal(shared.read(link).videos.length, count);
});

test('a caption is one line of plain words', () => {
  assert.equal(captions.clean('♪ Never gonna\n give you up ♪'), 'Never gonna give you up');
  assert.equal(captions.clean('Second\u200b line'), 'Second line');
  assert.equal(captions.clean('[♪♪]'), '♪');
  assert.equal(captions.clean('  '), '');
});
