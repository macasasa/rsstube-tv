'use strict';
// Lyrics for songs from LRCLIB (lrclib.net), a free lyrics library that needs no
// account or key. YouTube's captions are often missing or wrong for music; a lyrics
// file made for the song is in step line by line.
//
// It's a third party, the only one besides YouTube the app talks to, so nothing is
// asked until the profile turns Lyrics from LRCLIB on, and only for a video playing
// from a Music playlist (`Library.lyricsRequest` decides). Sent: the song's title and
// artist as the search, and the app's name and version as the user agent, which the
// library asks of every client. Nothing else, and there is no account to tie it to.
//
// The song is the one the video's title names. When that finds nothing, it is searched
// by its name alone, and then by the song YouTube's own Music card names on the video's
// page, which the server reads from YouTube. Either way the library still gets only a
// song and an artist.
//
// Asked once per video: the answer, found or not, is a small file per video in the
// app's folder (lyrics/<videoID>.json), so a playlist played again asks nothing. Not
// in the library file: that's rewritten whole on every change, and lyrics are text
// that can be fetched again.

const fs = require('fs');
const path = require('path');
const { songQuery, namedSong, records, kept } = require('../core/lyrics');

// Why the lyrics library couldn't be asked: 'offline' (no answer at all), 'busy'
// (throttling or failing: 429, 5xx) or 'http' (an answer that isn't one).
class RequestError extends Error {
  constructor(kind, status) { super(kind + (status ? ' ' + status : '')); this.kind = kind; this.status = status || 0; }
}

const SEARCH = 'https://lrclib.net/api/search';

class Lyrics {
  // `directory` null keeps the answers in memory only (--in-memory, tests).
  constructor({ directory = null, version = '0', fetch: fetcher = fetch, now = Date.now } = {}) {
    this.directory = directory ? path.join(directory, 'lyrics') : null;
    this.headers = { 'User-Agent': `RSSTube/${version} (Linux; https://myhappy.work)` };
    this.fetch = fetcher;
    this.now = now;
    this.memory = new Map();
    // The library's rules: one request at a time, and after a 429 or 503 nothing is
    // asked until its Retry-After has passed.
    this.queue = Promise.resolve();
    this.pausedUntil = 0;
  }

  // The lyrics for a video: {state: 'found', ...what `kept.shown` gives}, {state:
  // 'none'} when the library has none or nothing names a song, or {state:
  // 'unavailable'} when it, or YouTube, couldn't be asked (nothing is kept, the next
  // play asks). `named`, when given, answers with the song YouTube's Music card names
  // for this video: {song: {title, artist} or null}, or {error} when its page couldn't
  // be read. It is asked last, and only when the title found nothing: the page is large.
  async lookup({ videoID, title, channel, duration, named = null }) {
    const entry = this.entry(videoID);
    if (kept.isFresh(entry, this.now())) return this.answer(entry);
    if (!(duration > 0)) return this.answer(entry);
    // What's kept is still good when the library can't be asked right now.
    const unavailable = () => (entry && entry.lyrics ? this.answer(entry) : { state: 'unavailable' });
    const fromTitle = songQuery(title, channel);
    if (!fromTitle && !named) return this.answer(entry);
    let match = null;
    try {
      if (fromTitle) {
        match = records.match(await this.search(fromTitle), fromTitle, duration);
        // Words before the artist ("Lantern Quest (#3) The Harbor Lights - Paper
        // Lanterns") hide the song from both searches. By its name alone, the records
        // whose artist appears in what the title gave as one still count (`isSong`).
        if (!match) match = records.match(await this.records({ track_name: fromTitle.track }), fromTitle, duration);
      }
      if (!match && named) {
        const told = await named();
        // Nothing learned: ask again next time rather than keep a "not found".
        if (!told || told.error) return unavailable();
        const query = namedSong(told.song);
        const isNew = query && !(fromTitle && query.artist === fromTitle.artist && query.track === fromTitle.track);
        if (isNew) match = records.match(await this.search(query), query, duration);
      }
    } catch {
      return unavailable();
    }
    const fresh = kept.entry(match, this.now());
    // The same lyrics as before keep what was found for them; other lyrics start over.
    const next = entry && entry.lyrics === fresh.lyrics && entry.reference === fresh.reference
      ? { ...entry, ...fresh } : { ...fresh, prefersYouTube: entry ? entry.prefersYouTube : undefined };
    this.save(videoID, next);
    return this.answer(next);
  }

  // Fits the kept lyrics to this video with one of its caption tracks (json3), and
  // keeps the timing. Null when this track says nothing; nothing is kept then.
  retime(videoID, json) {
    const entry = this.entry(videoID);
    const timing = kept.fit(entry, json);
    if (!timing) return null;
    this.save(videoID, { ...entry, timing, timingRules: kept.timingRules, timingCheckedAt: this.now(), timingHadCaptions: true });
    return this.answer(this.entry(videoID));
  }

  // The video's captions said nothing, or it has none: not looked at again on every play.
  noteTimingChecked(videoID, hadCaptions) {
    const entry = this.entry(videoID);
    if (!entry || !entry.lyrics) return;
    this.save(videoID, { ...entry, timingRules: kept.timingRules, timingCheckedAt: this.now(), timingHadCaptions: !!hadCaptions });
  }

  // The source picked for this video in the panel's menu, for a match that's wrong.
  setPrefersYouTube(videoID, prefers) {
    const entry = this.entry(videoID);
    if (entry && entry.prefersYouTube !== !!prefers) this.save(videoID, { ...entry, prefersYouTube: !!prefers });
  }

  answer(entry) {
    const shown = kept.shown(entry, this.now());
    return shown ? { state: 'found', ...shown } : { state: 'none' };
  }

  // ---- The library

  // By song and artist first; then both as one free-text search, which also finds a
  // title written "Song - Artist". Two requests at most.
  async search(query) {
    const exact = await this.records({ artist_name: query.artist, track_name: query.track });
    if (exact.length) return exact;
    return this.records({ q: `${query.artist} ${query.track}` });
  }

  records(parameters) {
    const run = () => this.request(SEARCH + '?' + new URLSearchParams(parameters));
    const result = this.queue.then(run, run);
    this.queue = result.catch(() => {});
    return result;
  }

  // The same kinds of failure as a YouTube request: 'offline', 'busy', 'http'.
  async request(url) {
    if (this.now() < this.pausedUntil) throw new RequestError('busy');
    let response;
    try {
      response = await this.fetch(url, { headers: this.headers, signal: AbortSignal.timeout(10_000) });
    } catch {
      throw new RequestError('offline');
    }
    if (response.status === 429 || response.status === 503) {
      // The library's rule: wait as long as it says before asking again.
      const wait = Number(response.headers.get('retry-after')) || 60;
      this.pausedUntil = this.now() + wait * 1300;
      throw new RequestError('busy', response.status);
    }
    if (!response.ok) throw new RequestError(response.status >= 500 ? 'busy' : 'http', response.status);
    let list;
    try { list = JSON.parse(await response.text()); } catch { throw new RequestError('http', response.status); }
    if (!Array.isArray(list)) throw new RequestError('http', response.status);
    return list;
  }

  // ---- On this machine

  file(videoID) {
    // A video ID is letters, digits, "-" and "_"; anything else isn't one, and must
    // never become a path.
    return this.directory && /^[\w-]{1,64}$/.test(String(videoID)) ? path.join(this.directory, videoID + '.json') : null;
  }

  entry(videoID) {
    if (this.memory.has(videoID)) return this.memory.get(videoID);
    const file = this.file(videoID);
    if (!file) return null;
    try {
      const entry = JSON.parse(fs.readFileSync(file, 'utf8'));
      return entry && typeof entry === 'object' ? entry : null;
    } catch { return null; }
  }

  save(videoID, entry) {
    const file = this.file(videoID);
    if (!file) { this.memory.set(videoID, entry); return; }
    try {
      fs.mkdirSync(this.directory, { recursive: true });
      fs.writeFileSync(file + '.tmp', JSON.stringify(entry));
      fs.renameSync(file + '.tmp', file);
    } catch { /* a full or read-only disk: asked again next time */ }
  }
}

module.exports = { Lyrics };
