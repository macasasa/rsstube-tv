'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const os = require('os');
const path = require('path');

const lyrics = require('../core/lyrics');
const { Lyrics } = require('../app/lyrics');

// An answer in the shape lrclib.net gives, for a made-up song: two timed records of
// different lengths, a live one with only the words, an instrumental, another song.
const answer = () => JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures', 'lrclib-search.json'), 'utf8'));
const QUERY = { artist: 'The Harbor Lights', track: 'Paper Lanterns' };
const DAY = 86_400_000;

// A caption track (json3) saying `lines` at their times moved by `shift(start)`.
const captions = (lines, shift = () => 0, perWord = false) => ({ events: lines.map((line) => {
  const tStartMs = Math.round((line.start + shift(line.start)) * 1000);
  if (!perWord) return { tStartMs, dDurationMs: 3500, segs: [{ utf8: line.text.toLowerCase() }] };
  // Generated captions: a time per word.
  return { tStartMs, dDurationMs: 3500, segs: line.text.split(' ').map((word, index) => ({ utf8: (index ? ' ' : '') + word.toLowerCase(), tOffsetMs: index * 400 })) };
}) });

test('which song a video is', () => {
  const query = (title, channel) => lyrics.songQuery(title, channel);
  assert.deepEqual(query('The Harbor Lights - Paper Lanterns (Official Video) [4K Remaster]', 'Someone Else'), QUERY);
  assert.deepEqual(query('Paper Lanterns', 'The Harbor Lights - Topic'), QUERY);
  assert.deepEqual(query('Paper Lanterns Official Audio', 'TheHarborLightsVEVO'), QUERY);
  // An artist's own channel: whatever joins the name and the song.
  assert.deepEqual(query('THE HARBOR LIGHTS // Paper Lanterns | Live at the Pier', 'The Harbor Lights'), { artist: 'THE HARBOR LIGHTS', track: 'Paper Lanterns' });
  assert.deepEqual(query('Die Toten Hosen // Was zählt (Offizielles Musikvideo)', 'Die Toten Hosen'), { artist: 'Die Toten Hosen', track: 'Was zählt' });
  // A name that only goes on is one name, and a dash inside a name doesn't split it.
  assert.deepEqual(query('ABBA Gold', 'ABBA'), { artist: 'ABBA', track: 'ABBA Gold' });
  assert.deepEqual(query('Jay-Z - Some Song ft. A Guest', null), { artist: 'Jay-Z', track: 'Some Song' });
  assert.deepEqual(query('“Paper Lanterns” lyrics', 'The Harbor Lights Official'), QUERY);
  assert.equal(query('Paper Lanterns', null), null);
  assert.equal(query('(Official Video)', 'The Harbor Lights'), null);
  assert.equal(lyrics.key('Was zählt!'), lyrics.key('WAS ZAHLT'));
});

test('the LRC format', () => {
  const lines = lyrics.lrc.parse([
    '[ar: Somebody]', '[length: 03:21]',
    '[00:10.50] First line', '[00:14.00]', '[00:20.00][01:00.00] ♪ Chorus line ♪',
    '[00:30:250] <00:30.25> Word <00:30.90> by <00:31.40> word', 'no time here'
  ].join('\r\n'));
  assert.deepEqual(lines.map((line) => [line.start, line.text]), [[10.5, 'First line'], [20, 'Chorus line'], [30.25, 'Word by word'], [60, 'Chorus line']]);
  // A time with no words ends the line before it.
  assert.equal(lines[0].end, 14);
  assert.equal(lines[3].end, 65);
  assert.equal(lyrics.lrc.parse('[ar: Somebody]\njust words'), null);

  assert.deepEqual(lyrics.lrc.untimed('\n\nOne\nTwo\n\n\nThree\n\n').map((line) => line.text), ['One', 'Two', '', 'Three']);
  assert.equal(lyrics.lrc.untimed(' \n '), null);
});

test('which record wins', () => {
  const list = answer();
  // The recording as long as the video, to within three seconds; the closest wins.
  assert.equal(lyrics.records.match(list, QUERY, 202).record.id, 101);
  assert.equal(lyrics.records.match(list, QUERY, 207.5).record.id, 102);
  const exact = lyrics.records.match(list, QUERY, 201);
  assert.ok(exact.isTimed && exact.reference === null);
  assert.equal(exact.lines.length, 18);
  assert.equal(exact.lines[0].start, 14.2);

  // No record this long: the words without times, and the nearest timed record as a
  // reference for fitting.
  const other = lyrics.records.match(list, QUERY, 232);
  assert.equal(other.isTimed, false);
  assert.equal(other.record.id, 102);
  assert.equal(other.reference.length, 18);
  assert.equal(other.lines.filter((line) => !line.text).length, 4);

  // Only the words exist: shown untimed. An instrumental and another song never count.
  const wordsOnly = lyrics.records.match(list.filter((record) => record.id === 105 || record.id === 103 || record.id === 104), QUERY, 201);
  assert.equal(wordsOnly.record.id, 105);
  assert.ok(!wordsOnly.isTimed && !wordsOnly.reference);
  assert.equal(lyrics.records.match(list.filter((record) => record.id === 104 || record.id === 103), QUERY, 201), null);
  // "Song - Artist" titles: the names the other way round are the same song.
  assert.ok(lyrics.records.isSong(list.find((record) => record.id === 101), { artist: 'Paper Lanterns', track: 'the harbor lights' }));
  assert.ok(!lyrics.records.isSong(list.find((record) => record.id === 104), QUERY));
});

test('lyrics are fitted to the video by its captions', () => {
  const record = answer().find((item) => item.id === 101);
  const lines = lyrics.lrc.parse(record.syncedLyrics);

  // A 12 second intro before the song: one shift for all of it.
  let timing = lyrics.aligner.timing(lines, true, lyrics.captionWords(captions(lines, () => 12)));
  assert.deepEqual(timing, { segments: [{ from: 0, shift: 12 }] });
  let moved = lyrics.applyTiming(timing, lines, true);
  assert.equal(moved.length, lines.length);
  assert.ok(Math.abs(moved[0].start - (lines[0].start + 12)) < 0.01);

  // Generated captions, a time per word, and a scene that stops the music halfway.
  const pause = lines[8].start;
  timing = lyrics.aligner.timing(lines, true, lyrics.captionWords(captions(lines, (start) => (start >= pause ? 30 : 2), true)));
  assert.equal(timing.segments.length, 2);
  assert.deepEqual(timing.segments.map((segment) => segment.shift), [2, 30]);
  assert.ok(timing.segments[1].from > lines[7].start && timing.segments[1].from <= pause);
  moved = lyrics.applyTiming(timing, lines, true);
  assert.ok(Math.abs(moved[8].start - (pause + 30)) < 0.01);
  assert.ok(moved.every((line, index) => index === 0 || line.start >= moved[index - 1].start));

  // In step already, as near as captions can tell: left alone.
  assert.deepEqual(lyrics.aligner.timing(lines, true, lyrics.captionWords(captions(lines, () => 0.4))), { segments: [] });
  // Captions of something else say nothing.
  const elsewhere = lines.map((line, index) => ({ start: line.start, text: `completely unrelated sentence number ${index} spoken` }));
  assert.equal(lyrics.aligner.timing(lines, true, lyrics.captionWords(captions(elsewhere))), null);
  assert.equal(lyrics.aligner.timing(lines, true, []), null);

  // Words without times get a time per line, lines not found between their neighbours.
  const words = lyrics.lrc.untimed(record.plainLyrics);
  const heard = lines.filter((line, index) => index % 3 !== 1);
  timing = lyrics.aligner.timing(words, false, lyrics.captionWords(captions(heard, () => 20)));
  assert.equal(timing.starts.length, 18);
  moved = lyrics.applyTiming(timing, words, false);
  assert.equal(moved.length, 18);
  assert.ok(Math.abs(moved[0].start - (lines[0].start + 20)) < 0.6);
  assert.ok(moved.every((line, index) => index === 0 || line.start > moved[index - 1].start));
  // A timing for other lyrics doesn't apply.
  assert.equal(lyrics.applyTiming({ segments: [], starts: [1, 2, 3] }, words, false), null);

  assert.ok(lyrics.aligner.likeness('running', 'runnin') > 0);
  assert.equal(lyrics.aligner.likeness('love', 'live'), 0);
  assert.deepEqual(lyrics.captionWords({ events: [{ tStartMs: 1000, dDurationMs: 2000, segs: [{ utf8: '[Music] Hello, wörld' }] }, { segs: [] }] }),
    [{ time: 1, text: 'hello' }, { time: 1.6, text: 'world' }]);
});

test('which captions fit lyrics, and which source the panel shows', () => {
  const tracks = [{ index: 0, languageCode: 'de', kind: null }, { index: 1, languageCode: 'en', kind: null }, { index: 2, languageCode: 'en', kind: 'asr' }];
  assert.deepEqual(lyrics.timingTracks(tracks).map((track) => track.index), [1, 2]);
  // Nothing generated: a few written ones, English first.
  assert.deepEqual(lyrics.timingTracks(tracks.slice(0, 2)).map((track) => track.index), [1, 0]);
  assert.equal(lyrics.timingTracks(Array.from({ length: 30 }, (unused, index) => ({ index, languageCode: 'x' + index, kind: null }))).length, 5);
  assert.deepEqual(lyrics.timingTracks([]), []);

  const timed = { isTimed: true }, untimed = { isTimed: false };
  assert.equal(lyrics.source(timed, true, null), 'library');
  assert.equal(lyrics.source(untimed, true, null), 'captions');
  assert.equal(lyrics.source(untimed, false, null), 'library');
  assert.equal(lyrics.source(untimed, true, false), 'library');
  assert.equal(lyrics.source(timed, true, true), 'captions');
  assert.equal(lyrics.source(timed, false, true), 'library');
  assert.equal(lyrics.source(null, true, null), 'captions');
  assert.equal(lyrics.source(null, false, null), null);
  // Before the captions are known, only what would be shown either way.
  assert.equal(lyrics.source(timed, null, null), 'library');
  assert.equal(lyrics.source(untimed, null, null), null);
  assert.equal(lyrics.source(timed, null, true), null);
});

// A lyrics library that answers from memory and counts what it was asked.
function fakeLibrary(respond) {
  const calls = [];
  const fetcher = async (url, options) => {
    calls.push({ url: String(url), headers: options.headers });
    const result = respond(new URL(url).searchParams);
    if (result === 'offline') throw new Error('offline');
    const status = result.status || 200;
    return { ok: status >= 200 && status < 300, status, headers: new Map(Object.entries(result.headers || {})), text: async () => JSON.stringify(result.body ?? result) };
  };
  return { calls, fetcher };
}

const SONG = { videoID: 'song_______', title: 'The Harbor Lights - Paper Lanterns (Official Video)', channel: 'The Harbor Lights', duration: 201 };

test('a song is asked for once, and the answer kept', async () => {
  let now = 1_000_000;
  const { calls, fetcher } = fakeLibrary((query) => (query.get('track_name') === 'Paper Lanterns' ? answer() : []));
  const library = new Lyrics({ version: '9.9', fetch: fetcher, now: () => now });

  const found = await library.lookup(SONG);
  assert.equal(found.state, 'found');
  assert.ok(found.isTimed && !found.isFitted && found.needsTiming);
  assert.deepEqual([found.track, found.artist, found.lines.length], ['Paper Lanterns', 'The Harbor Lights', 18]);
  assert.equal(calls.length, 1);
  // Sent: the song and artist, and who is asking. Nothing else.
  assert.deepEqual(Object.fromEntries(new URL(calls[0].url).searchParams), { artist_name: 'The Harbor Lights', track_name: 'Paper Lanterns' });
  assert.ok(calls[0].url.startsWith('https://lrclib.net/api/search?'));
  assert.deepEqual(calls[0].headers, { 'User-Agent': 'RSSTube/9.9 (Linux; https://myhappy.work)' });
  await library.lookup(SONG);
  assert.equal(calls.length, 1);

  // Fitted to the video once; the timing is kept beside the lyrics.
  const lines = lyrics.lrc.parse(answer().find((item) => item.id === 101).syncedLyrics);
  assert.equal(library.retime(SONG.videoID, captions(lines.map((line) => ({ start: line.start, text: 'nothing alike at all here' })))), null);
  const fitted = library.retime(SONG.videoID, captions(lines, () => 12));
  assert.ok(fitted.isFitted && !fitted.needsTiming);
  assert.ok(Math.abs(fitted.lines[0].start - 26.2) < 0.01);
  assert.equal((await library.lookup(SONG)).lines[0].start, fitted.lines[0].start);
  library.setPrefersYouTube(SONG.videoID, true);
  assert.equal((await library.lookup(SONG)).prefersYouTube, true);

  // Not found: three requests (exact, free text, the song's name alone), then nothing for two weeks.
  const unknown = { videoID: 'unknown____', title: 'Nobody - Nothing', channel: null, duration: 100 };
  assert.deepEqual(await library.lookup(unknown), { state: 'none' });
  assert.equal(calls.length, 4);
  assert.equal(new URL(calls[2].url).searchParams.get('q'), 'Nobody Nothing');
  assert.deepEqual(Object.fromEntries(new URL(calls[3].url).searchParams), { track_name: 'Nothing' });
  await library.lookup(unknown);
  assert.equal(calls.length, 4);
  now += 15 * DAY;
  await library.lookup(unknown);
  assert.equal(calls.length, 7);
  // A title that names no song asks nothing.
  assert.deepEqual(await library.lookup({ videoID: 'untitled___', title: 'Untitled', channel: null, duration: 100 }), { state: 'none' });
  assert.equal(calls.length, 7);

  // A video whose captions said nothing isn't looked at again; one without captions is, later.
  const again = { ...SONG, videoID: 'other______' };
  await library.lookup(again);
  library.noteTimingChecked(again.videoID, false);
  assert.equal((await library.lookup(again)).needsTiming, false);
  now += 15 * DAY;
  assert.equal((await library.lookup(again)).needsTiming, true);
  library.noteTimingChecked(again.videoID, true);
  now += 15 * DAY;
  assert.equal((await library.lookup(again)).needsTiming, false);
});

test('a title that hides the song: by the song\'s name, then by the song YouTube names', async () => {
  // Words before the artist: the title reads as an artist nobody knows.
  const prefixed = lyrics.songQuery('Lantern Quest (#3) The Harbor Lights (Cover Band) - Paper Lanterns', 'RED');
  assert.deepEqual(prefixed, { artist: 'Lantern Quest The Harbor Lights', track: 'Paper Lanterns' });
  assert.ok(lyrics.records.isSong({ trackName: 'Paper Lanterns', artistName: 'The Harbor Lights' }, prefixed));
  assert.ok(!lyrics.records.isSong({ trackName: 'Paper Lanterns', artistName: 'Somebody Else' }, prefixed));
  // YouTube's card, as the server reads it: the recording's name and guests go.
  assert.deepEqual(lyrics.namedSong({ title: 'Paper Lanterns (7" Mix)', artist: 'The Harbor Lights' }), { artist: 'The Harbor Lights', track: 'Paper Lanterns' });
  assert.deepEqual(lyrics.namedSong({ title: 'Paper Lanterns [Live]', artist: 'The Harbor Lights feat. Somebody Else' }), { artist: 'The Harbor Lights', track: 'Paper Lanterns' });
  assert.equal(lyrics.namedSong({ title: '(Live)', artist: 'The Harbor Lights' }), null);
  assert.equal(lyrics.namedSong({ title: 'Paper Lanterns', artist: '' }), null);
  assert.equal(lyrics.namedSong(null), null);

  // The library knows the song only by its own artist: the exact and the free-text
  // searches find nothing, the song's name alone does.
  const byName = fakeLibrary((query) => (query.get('track_name') === 'Paper Lanterns' && !query.get('artist_name') ? answer() : []));
  let asked = 0;
  const never = async () => { asked++; return { song: null }; };
  const hidden = { videoID: 'hidden_____', title: 'Lantern Quest (#3) The Harbor Lights (Cover Band) - Paper Lanterns', channel: 'RED', duration: 201 };
  const found = await new Lyrics({ fetch: byName.fetcher }).lookup({ ...hidden, named: never });
  assert.deepEqual([found.state, found.artist, byName.calls.length, asked], ['found', 'The Harbor Lights', 3, 0]);
  assert.deepEqual(byName.calls.map((call) => Object.fromEntries(new URL(call.url).searchParams)), [
    { artist_name: 'Lantern Quest The Harbor Lights', track_name: 'Paper Lanterns' }, { q: 'Lantern Quest The Harbor Lights Paper Lanterns' }, { track_name: 'Paper Lanterns' }]);

  // The title names another song altogether: YouTube's card names the real one. It
  // is asked last, and the library gets only that song and artist.
  const byCard = fakeLibrary((query) => (query.get('artist_name') === 'The Harbor Lights' && query.get('track_name') === 'Paper Lanterns' ? answer() : []));
  const wrong = { videoID: 'wrong______', title: 'Lantern Quest (#1) Harbour Lites - Paper Lantern', channel: 'RED', duration: 201 };
  const library = new Lyrics({ fetch: byCard.fetcher });
  const named = await library.lookup({ ...wrong, named: async () => ({ song: { title: 'Paper Lanterns (Remastered)', artist: 'The Harbor Lights' } }) });
  assert.deepEqual([named.state, named.track, byCard.calls.length], ['found', 'Paper Lanterns', 4]);
  assert.deepEqual(Object.fromEntries(new URL(byCard.calls[3].url).searchParams), { artist_name: 'The Harbor Lights', track_name: 'Paper Lanterns' });
  // Kept: played again, nothing is asked, of the library or of YouTube.
  await library.lookup({ ...wrong, named: async () => { throw new Error('asked again'); } });
  assert.equal(byCard.calls.length, 4);

  // A title that names no song still has YouTube's card to go by.
  const untitled = await new Lyrics({ fetch: byCard.fetcher }).lookup({ videoID: 'untitled___', title: 'Untitled', channel: null, duration: 201,
    named: async () => ({ song: { title: 'Paper Lanterns', artist: 'The Harbor Lights' } }) });
  assert.equal(untitled.state, 'found');

  // The card names none, or the same song the title did: "not found" is kept, with no more requests.
  const nothing = fakeLibrary(() => []);
  const unknown = new Lyrics({ fetch: nothing.fetcher });
  assert.deepEqual(await unknown.lookup({ ...wrong, named: async () => ({ song: null }) }), { state: 'none' });
  assert.equal(nothing.calls.length, 3);
  assert.deepEqual(await unknown.lookup({ ...wrong, videoID: 'same_______', named: async () => ({ song: { title: 'Paper Lantern', artist: 'Lantern Quest Harbour Lites' } }) }), { state: 'none' });
  assert.equal(nothing.calls.length, 6);
  await unknown.lookup({ ...wrong, named: async () => { throw new Error('asked again'); } });
  assert.equal(nothing.calls.length, 6);

  // YouTube's page couldn't be read, or lyrics were turned off meanwhile: nothing
  // is learned, so nothing is kept and the next play asks again.
  const unread = new Lyrics({ fetch: nothing.fetcher });
  assert.deepEqual(await unread.lookup({ ...wrong, named: async () => ({ error: 'busy' }) }), { state: 'unavailable' });
  assert.deepEqual(await unread.lookup({ ...wrong, named: async () => { throw new Error('no line to the server'); } }), { state: 'unavailable' });
  assert.deepEqual(await unread.lookup({ ...wrong, named: async () => ({ song: null }) }), { state: 'none' });
});

test('a library that cannot be asked keeps nothing, and is left alone when it says so', async () => {
  let now = 1_000_000;
  let mode = { status: 429, headers: { 'retry-after': '100' }, body: [] };
  const { calls, fetcher } = fakeLibrary(() => mode);
  const library = new Lyrics({ fetch: fetcher, now: () => now });
  assert.deepEqual(await library.lookup(SONG), { state: 'unavailable' });
  assert.equal(calls.length, 1);
  // Until its Retry-After has passed nothing is sent.
  mode = answer();
  now += 60_000;
  assert.deepEqual(await library.lookup(SONG), { state: 'unavailable' });
  assert.equal(calls.length, 1);
  now += 80_000;
  assert.equal((await library.lookup(SONG)).state, 'found');

  mode = 'offline';
  assert.deepEqual(await library.lookup({ ...SONG, videoID: 'offline____' }), { state: 'unavailable' });
  mode = { status: 404, body: { message: 'no' } };
  assert.deepEqual(await library.lookup({ ...SONG, videoID: 'missing____' }), { state: 'unavailable' });
  mode = { body: { not: 'a list' } };
  assert.deepEqual(await library.lookup({ ...SONG, videoID: 'broken_____' }), { state: 'unavailable' });
});

test('answers are kept in a file per video, outside the library file', async () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'rsstube-lyrics-'));
  try {
    const { calls, fetcher } = fakeLibrary(() => answer());
    await new Lyrics({ directory, fetch: fetcher }).lookup(SONG);
    assert.deepEqual(fs.readdirSync(path.join(directory, 'lyrics')), [SONG.videoID + '.json']);
    // Another run reads the file and asks nothing.
    const later = new Lyrics({ directory, fetch: fetcher });
    assert.equal((await later.lookup(SONG)).state, 'found');
    assert.equal(calls.length, 1);
    // Something that isn't a video ID never becomes a path.
    await later.lookup({ ...SONG, videoID: '../../escape' });
    assert.deepEqual(fs.readdirSync(directory), ['lyrics']);
    assert.equal(fs.readdirSync(path.join(directory, 'lyrics')).length, 1);
  } finally {
    fs.rmSync(directory, { recursive: true, force: true });
  }
});
