'use strict';
// Lyrics from a lyrics library (LRCLIB): which song a video is, which of the library's
// records fits it, the LRC format, and how lyrics timed for one recording are moved
// to fit this video with the help of its captions. No requests here: app/lyrics.js
// asks the library and keeps the answers.

const captions = require('./captions');

// Letters and digits only, folded: "Was zählt!" and "WAS ZAHLT" are one key.
const fold = (text) => String(text).normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase();
const key = (text) => fold(text).replace(/[^\p{L}\p{N}]/gu, '');
const wordKeys = (text) => String(text).split(/\s+/).map(key).filter(Boolean);
const round = (value) => Math.round(value * 100) / 100;

// ---- The LRC format: "[00:18.64] First line of the song"

const lrc = {
  // "01:02.34", "1:02", "01:02:340" → seconds, or null for a tag like "ar: Artist".
  seconds(tag) {
    const parts = tag.split(':');
    if ((parts.length !== 2 && parts.length !== 3) || !/^\d+$/.test(parts[0])) return null;
    if (parts.length === 3) {
      if (!/^\d+$/.test(parts[1]) || !/^\d+$/.test(parts[2])) return null;
      return Number(parts[0]) * 60 + Number(parts[1]) + Number('0.' + parts[2]);
    }
    if (!/^\d+(\.\d+)?$/.test(parts[1])) return null;
    return Number(parts[0]) * 60 + Number(parts[1]);
  },

  // Timed lyrics → [{start, end, text}], or null when no line has a time and words.
  parse(text) {
    const entries = [];
    for (const raw of String(text).split(/\r?\n|\r/)) {
      let rest = raw.trimStart();
      const times = [];
      // A line can carry several times: a chorus written once.
      while (rest.startsWith('[') && rest.includes(']')) {
        const close = rest.indexOf(']');
        const time = lrc.seconds(rest.slice(1, close));
        if (time === null) break;
        times.push(time);
        rest = rest.slice(close + 1).trimStart();
      }
      // "[ar: Artist]" and other tags have no time and aren't lyrics.
      if (!times.length) continue;
      // Word-by-word files put a time before each word: "<00:19.10> First <00:19.42> line".
      const words = captions.clean(rest.replace(/<\d+:\d+(?:[.:]\d+)?>/g, ''));
      for (const time of times) entries.push({ time, text: words });
    }
    entries.sort((a, b) => a.time - b.time);
    const lines = [];
    entries.forEach((entry, index) => {
      if (!entry.text) return;
      // A time with no words marks where the line before it ends.
      const next = index + 1 < entries.length ? entries[index + 1].time : entry.time + 5;
      lines.push({ start: entry.time, end: Math.max(next, entry.time), text: entry.text });
    });
    return lines.length ? lines : null;
  },

  // Lyrics without times: [{text}], an empty text between verses. Text to read, not
  // in step with the video.
  untimed(text) {
    const lines = [];
    for (const raw of String(text).split(/\r?\n|\r/)) {
      const words = captions.clean(raw);
      // One empty line between verses, none at the start.
      if (!words && (!lines.length || !lines[lines.length - 1].text)) continue;
      lines.push({ text: words });
    }
    if (lines.length && !lines[lines.length - 1].text) lines.pop();
    return lines.length ? lines : null;
  }
};

// ---- Which song: YouTube has no artist and song fields. A music video is "Artist -
// Song (Official Video)", an album upload is "Song" on the channel "Artist - Topic".

// Words that end the song's name in a title: "Song Official Video", "Song lyrics".
const VIDEO_WORDS = 'official\\b|offiziell\\w*|oficial\\b|officiel\\w*|ufficiale\\b|lyrics?\\b|music video|musikvideo|videoclip|audio\\b|visuali[sz]er|with \\w+ translation|\\bhd\\b|\\bhq\\b|\\b4k\\b|\\bm/?v\\b';
const GUESTS = 'ft\\.?\\s|feat\\.?\\s|featuring\\s';

// Everything from the first of `words` on, when something comes before it.
function cut(text, words) {
  const found = new RegExp('\\s+[(\\[]?(?:' + words + ').*$', 'i').exec(text);
  return found ? text.slice(0, found.index) : text;
}

const tidy = (text) => String(text).split(/\s+/).filter(Boolean).join(' ')
  .replace(/^["'“”‘’«»\-–—:,/|~•·\s]+|["'“”‘’«»\-–—:,/|~•·\s]+$/g, '');

// "Some Artist - Topic", "SomeArtistVEVO", "Some Artist Official".
function artistFromChannel(channel) {
  let name = String(channel);
  for (const suffix of [' - Topic', 'VEVO', 'Vevo', ' Official', ' official']) {
    if (name.endsWith(suffix)) name = name.slice(0, -suffix.length);
  }
  // "SomeArtist" → "Some Artist": VEVO channel names have no spaces.
  if (!name.includes(' ')) name = name.replace(/(?<=[a-z])(?=[A-Z])/g, ' ');
  return tidy(name);
}

// `title` as the artist's name and what follows it, when it starts with that name
// (however it's capitalised) and then something that isn't a word: "DIE TOTEN HOSEN"
// and "Die Toten Hosen // Was zählt". Not "ABBA Gold": that's one name.
function splitAfterArtist(title, artist) {
  const characters = [...title.trim()];
  const wanted = fold(artist);
  if (!wanted) return null;
  let length = 0, got = '';
  while (length < characters.length && got.length < wanted.length) got += fold(characters[length++]);
  if (got !== wanted) return null;
  const after = characters.slice(length);
  let joint = 0;
  while (joint < after.length && !/[\p{L}\p{N}]/u.test(after[joint])) joint++;
  // Only spaces between them is one name going on; nothing after it is no song.
  if (!after.slice(0, joint).some((character) => /\S/.test(character)) || joint >= after.length) return null;
  return { artist: characters.slice(0, length).join(''), rest: after.slice(joint).join('') };
}

// {artist, track} to ask the library for, or null when there is nothing to go on: a
// title with no artist in it and no channel.
function songQuery(videoTitle, channelName) {
  // Everything in brackets is about the video, not the song.
  let title = String(videoTitle || '');
  for (const pattern of [/\([^)]*\)/g, /\[[^\]]*\]/g, /【[^】]*】/g]) title = title.replace(pattern, ' ');
  const channelArtist = channelName ? artistFromChannel(channelName) : '';
  let artist = null;
  let track;
  const own = splitAfterArtist(title, channelArtist);
  if (own) {
    // An artist's own channel: whatever follows the name is the song, however the
    // two are joined ("Artist // Song", "Artist: Song", "Artist | Song").
    artist = own.artist;
    track = own.rest.split(' | ')[0];
  } else {
    // "Song | Live at…": the rest is about the video.
    title = title.split(' | ')[0];
    track = title;
    // A spaced dash first: "Jay-Z - Song" must not split inside the name.
    for (const separator of [' - ', ' – ', ' — ', ' // ', ' ~ ', '- ', ' -']) {
      const at = title.indexOf(separator);
      if (at < 0) continue;
      artist = title.slice(0, at);
      track = title.slice(at + separator.length);
      break;
    }
  }
  track = tidy(cut(track, VIDEO_WORDS + '|' + GUESTS));
  const name = (artist !== null ? tidy(cut(artist, GUESTS)) : '') || channelArtist;
  return track && name ? { artist: name, track } : null;
}

// The song YouTube itself names: the Music card of a video's watch page, as the
// server reads it ({title, artist}). {artist, track} to ask the library for, or null.
// It knows the song where the title doesn't say it plainly.
function namedSong(card) {
  if (!card) return null;
  // "Paper Lanterns (7" Mix)": the recording's name, not the song's.
  let track = String(card.title || '');
  for (const pattern of [/\([^)]*\)/g, /\[[^\]]*\]/g]) track = track.replace(pattern, ' ');
  const query = { artist: tidy(cut(String(card.artist || ''), GUESTS)), track: tidy(track) };
  return query.artist && query.track ? query : null;
}

// ---- Which of the library's records

// One name inside the other; a single letter inside a longer name says nothing.
function near(a, b) {
  if (!a || !b) return false;
  if (a === b) return true;
  const [short, long] = a.length < b.length ? [a, b] : [b, a];
  return short.length >= 2 && long.includes(short);
}

const records = {
  // A song is recorded many times (albums, compilations, edits) with different
  // lengths, and the lyrics' times belong to one recording. Only a record as long as
  // the video, to within this many seconds, is in step with it as it comes.
  tolerance: 3,

  // Whether a record is the song asked for: the same song and artist names, either
  // way round (a title can be "Song - Artist"), ignoring case, accents, punctuation
  // and additions such as "(Live)" or a second artist. A search also answers with
  // songs that merely share words with the one asked for.
  isSong(record, query) {
    const track = key(record.trackName || ''), artist = key(record.artistName || '');
    const wantedTrack = key(query.track), wantedArtist = key(query.artist);
    return (near(track, wantedTrack) && near(artist, wantedArtist)) || (near(track, wantedArtist) && near(artist, wantedTrack));
  },

  // The timed record closest to the video's length, or null: a video with a spoken
  // intro or a different cut gets none.
  best(list, duration) {
    if (!(duration > 0)) return null;
    let best = null, bestOff = Infinity;
    for (const record of list) {
      if (record.instrumental === true || !record.syncedLyrics || typeof record.duration !== 'number') continue;
      const off = Math.abs(record.duration - duration);
      if (off <= records.tolerance && off < bestOff) { best = record; bestOff = off; }
    }
    return best;
  },

  // What to show for a video: {record, lines, isTimed, reference}, or null. Timed
  // lyrics of the right recording when there are some; otherwise the song's words
  // without times, which fit any recording, with the same song's lines timed for
  // another recording as `reference`: not in step as they are, but one adjustment
  // away from it (`aligner`).
  match(list, query, duration) {
    const songs = (Array.isArray(list) ? list : []).filter((record) => record && record.instrumental !== true && records.isSong(record, query));
    const exact = records.best(songs, duration);
    const exactLines = exact && lrc.parse(exact.syncedLyrics);
    if (exactLines) return { record: exact, lines: exactLines, isTimed: true, reference: null };
    // The record nearest in length is the likeliest to be this version's words.
    const byLength = [...songs].sort((a, b) => Math.abs((a.duration || 0) - duration) - Math.abs((b.duration || 0) - duration));
    for (const record of byLength) {
      const timed = record.syncedLyrics ? lrc.parse(record.syncedLyrics) : null;
      if (!timed) continue;
      const words = (record.plainLyrics && lrc.untimed(record.plainLyrics)) || timed.map((line) => ({ text: line.text }));
      return { record, lines: words, isTimed: false, reference: timed };
    }
    for (const record of byLength) {
      const lines = record.plainLyrics ? lrc.untimed(record.plainLyrics) : null;
      if (lines) return { record, lines, isTimed: false, reference: null };
    }
    return null;
  }
};

// ---- In step with this video: the captions are timed to the video itself

// The words of a caption track (json3) with their times: [{time, text}], the text a
// `key`. Captions YouTube generates carry a time per word; written ones a time per
// line, and the words are spread over the line.
function captionWords(json) {
  const events = json && Array.isArray(json.events) ? json.events : [];
  const words = [];
  for (const event of events) {
    if (!Array.isArray(event.segs) || typeof event.tStartMs !== 'number') continue;
    const duration = (event.dDurationMs || 0) / 1000;
    for (const segment of event.segs) {
      if (typeof segment.utf8 !== 'string') continue;
      const start = (event.tStartMs + (segment.tOffsetMs || 0)) / 1000;
      // "[Music]", "(Applause)": sounds, not words.
      const parts = wordKeys(segment.utf8.replace(/\[[^\]]*\]|\([^)]*\)/g, ' '));
      if (!parts.length) continue;
      // A whole line in one piece: sung across the time it's shown, at a singer's
      // pace at most.
      const step = parts.length > 1 ? Math.min(duration / parts.length, 0.6) : 0;
      parts.forEach((part, index) => words.push({ time: start + index * step, text: part }));
    }
  }
  return words.sort((a, b) => a.time - b.time);
}

const median = (values) => {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const middle = sorted.length >> 1;
  return sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
};

// Finds how a video's lyrics must be moved from words with times (its captions). The
// library has the right words, the captions the right times: lines whose words are
// found together say when they are sung here, and from enough of them the whole
// song's timing follows. Too little or contradicting evidence gives nothing: lyrics
// left as they are beat lyrics moved wrongly.
const aligner = {
  // Shifts smaller than this are left alone: the captions' own times are no more
  // exact than that (written ones come up about half a second early).
  smallestShift: 0.7,
  // Anchors of one segment agree with each other to within this.
  agreement: 0.8,

  // `lines`: the lyrics' lines; with `isTimed` each has a start. Returns a timing
  // ({segments} or {starts}, see `applyTiming`), or null.
  timing(lines, isTimed, captions) {
    const worded = lines.filter((line) => line.text);
    const anchors = aligner.anchors(worded.map((line) => line.text), captions);
    // A handful of lines can match by chance; a real match finds a good part.
    if (anchors.length < 4 || anchors.length < worded.length * 0.25) return null;
    if (isTimed) {
      const segments = aligner.segments(anchors, worded.map((line) => line.start));
      if (segments) return { segments };
    }
    const starts = aligner.starts(anchors, worded.map((line) => line.text));
    return starts ? { segments: [], starts } : null;
  },

  // The lyrics' lines found in the captions: [{line, time, words}], `line` among the
  // lines given, `time` when it starts in the video.
  anchors(lines, captions) {
    const words = [];
    const lineLengths = [];
    lines.forEach((text, line) => {
      const keys = wordKeys(text);
      lineLengths.push(keys.length);
      keys.forEach((word, position) => words.push({ key: word, line, position }));
    });
    const n = words.length, m = captions.length;
    // A concert of hours against one song: nothing to find, and a lot to compute.
    if (!n || !m || n * m > 6_000_000) return [];

    // How alike two words are, once per pair of different words.
    const lyricIDs = new Map(), captionIDs = new Map();
    const id = (word, ids) => { if (!ids.has(word)) ids.set(word, ids.size); return ids.get(word); };
    const a = words.map((word) => id(word.key, lyricIDs));
    const b = captions.map((word) => id(word.text, captionIDs));
    const columns = captionIDs.size;
    const likeness = new Float32Array(lyricIDs.size * columns);
    for (const [x, i] of lyricIDs) for (const [y, j] of captionIDs) likeness[i * columns + j] = aligner.likeness(x, y);

    // The longest run of words both have, in order (both are the song from start to
    // end), longer and exact words counting more.
    const width = m + 1;
    const score = new Float32Array((n + 1) * width);
    for (let i = 1; i <= n; i++) {
      const row = a[i - 1] * columns;
      for (let j = 1; j <= m; j++) {
        let best = Math.max(score[(i - 1) * width + j], score[i * width + j - 1]);
        const like = likeness[row + b[j - 1]];
        if (like > 0) best = Math.max(best, score[(i - 1) * width + j - 1] + like);
        score[i * width + j] = best;
      }
    }
    const matched = lines.map(() => []);
    // Where a word could be one of several in the lyrics (a chorus, "you"), the
    // earliest that gives the same run is taken.
    for (let i = n, j = m; i > 0 && j > 0;) {
      const like = likeness[a[i - 1] * columns + b[j - 1]];
      if (score[i * width + j] === score[(i - 1) * width + j]) {
        i--;
      } else if (like > 0 && score[i * width + j] === Math.fround(score[(i - 1) * width + j - 1] + like)) {
        matched[words[i - 1].line].push({ position: words[i - 1].position, time: captions[j - 1].time });
        i--; j--;
      } else {
        j--;
      }
    }

    const anchors = [];
    matched.forEach((unsorted, line) => {
      const length = lineLengths[line];
      // One word alone ("Yeah") is found anywhere.
      if (length < 2) return;
      const found = [...unsorted].sort((x, y) => x.time - y.time);
      // A line is sung in one go: its words found together, not one here and one a
      // verse later.
      const window = Math.max(4, length * 1.2);
      let best = [];
      for (let low = 0, high = 0; high < found.length; high++) {
        while (found[high].time - found[low].time > window) low++;
        if (high - low + 1 > best.length) best = found.slice(low, high + 1);
      }
      if (best.length < 2 || best.length < length * 0.5) return;
      const first = best.reduce((x, y) => (y.position < x.position ? y : x));
      const last = best.reduce((x, y) => (y.position > x.position ? y : x));
      // Back from the first word found to where the line starts.
      const pace = last.position > first.position
        ? Math.min(0.8, Math.max(0.15, (last.time - first.time) / (last.position - first.position))) : 0.35;
      anchors.push({ line, time: Math.max(0, first.time - first.position * pace), words: best.length });
    });
    // In the order of the song, each later than the one before.
    const ordered = [];
    for (const anchor of anchors) if (anchor.time > (ordered.length ? ordered[ordered.length - 1].time : -1)) ordered.push(anchor);
    return ordered;
  },

  // 0 for different words. Captions made from singing get words slightly wrong:
  // "runnin" for "running", "thundr" for "thunder".
  likeness(a, b) {
    const length = Math.min(Math.max(a.length, b.length), 8);
    if (a === b) return 1 + length / 8;
    const [short, long] = a.length <= b.length ? [a, b] : [b, a];
    // Short words differ by a letter and mean something else: "love", "live".
    if (short.length < 4) return 0;
    if (long.startsWith(short) || (short.length >= 5 && aligner.distance(a, b) <= (short.length >= 7 ? 2 : 1))) return 0.6 * (1 + length / 8);
    return 0;
  },

  // How many letters to change, add or drop to turn one word into the other.
  distance(a, b) {
    if (!a.length) return b.length;
    if (!b.length) return a.length;
    const row = Array.from({ length: b.length + 1 }, (unused, index) => index);
    for (let i = 1; i <= a.length; i++) {
      let diagonal = row[0];
      row[0] = i;
      for (let j = 1; j <= b.length; j++) {
        const above = row[j];
        row[j] = Math.min(above + 1, row[j - 1] + 1, diagonal + (a[i - 1] === b[j - 1] ? 0 : 1));
        diagonal = above;
      }
    }
    return row[b.length];
  },

  // Lyrics with times: how far to move them. [{from, shift}]: from this time in the
  // lyrics on, every line moves by `shift` seconds. Empty: in step already. Null when
  // the anchors don't agree on shifts: the times are of another arrangement, and
  // only a time per line can fit them.
  segments(anchors, starts) {
    const shiftOf = (group) => median(group.offsets);
    const groups = [];
    for (const anchor of anchors) {
      if (anchor.line >= starts.length) continue;
      const offset = anchor.time - starts[anchor.line];
      const last = groups[groups.length - 1];
      if (last && Math.abs(offset - shiftOf(last)) <= aligner.agreement) { last.lines.push(anchor.line); last.offsets.push(offset); }
      else groups.push({ lines: [anchor.line], offsets: [offset] });
    }
    // One line on its own between agreeing ones is a wrong match (a chorus found at
    // its other place), not a part of the song.
    const total = groups.reduce((sum, group) => sum + group.lines.length, 0);
    const kept = [];
    for (const group of groups) {
      if (group.lines.length < 2) continue;
      const last = kept[kept.length - 1];
      if (last && Math.abs(shiftOf(group) - shiftOf(last)) <= aligner.agreement) { last.lines.push(...group.lines); last.offsets.push(...group.offsets); }
      else kept.push({ lines: [...group.lines], offsets: [...group.offsets] });
    }
    const agreeing = kept.reduce((sum, group) => sum + group.lines.length, 0);
    if (agreeing < 4 || agreeing < total * 0.7 || kept.length > 8) return null;
    // Within a part, the lines must really share one shift.
    for (const group of kept) {
      const shift = shiftOf(group);
      if (median(group.offsets.map((offset) => Math.abs(offset - shift))) > 0.5) return null;
    }
    const segments = [];
    kept.forEach((group, index) => {
      const shift = round(shiftOf(group));
      if (index === 0) { segments.push({ from: 0, shift }); return; }
      const before = kept[index - 1].lines[kept[index - 1].lines.length - 1];
      const first = group.lines[0];
      // The video's cut or insert is somewhere between the two parts' lines: most
      // likely in the longest wait between lines there.
      let from = first, longest = -Infinity;
      for (let line = before + 1; line <= first; line++) {
        if (starts[line] - starts[line - 1] > longest) { longest = starts[line] - starts[line - 1]; from = line; }
      }
      segments.push({ from: round(starts[from]), shift });
    });
    // In step already, as near as captions can tell.
    return segments.every((segment) => Math.abs(segment.shift) < aligner.smallestShift) ? [] : segments;
  },

  // Lyrics without usable times: a time per line, lines not found placed between
  // their neighbours. Null when too few lines were found.
  starts(anchors, lines) {
    const first = anchors[0], last = anchors[anchors.length - 1];
    if (anchors.length < 5 || last.line <= first.line || anchors.length < lines.length * 0.5) return null;
    const lengths = lines.map((text) => Math.max(1, text.split(' ').filter(Boolean).length));
    const sum = (from, to) => lengths.slice(from, to).reduce((total, length) => total + length, 0);
    // How long a line takes here, for the ones before the first and after the last found.
    const pace = (last.time - first.time) / sum(first.line, last.line);
    const starts = new Array(lines.length).fill(0);
    for (const anchor of anchors) starts[anchor.line] = anchor.time;
    // Between two lines found: the time shared out by how many words each has.
    for (let index = 0; index + 1 < anchors.length; index++) {
      const from = anchors[index], to = anchors[index + 1];
      if (to.line <= from.line + 1) continue;
      const words = sum(from.line, to.line);
      let passed = 0;
      for (let line = from.line; line < to.line; line++) {
        if (line > from.line) starts[line] = from.time + (to.time - from.time) * passed / words;
        passed += lengths[line];
      }
    }
    let time = first.time;
    for (let line = first.line - 1; line >= 0; line--) { time = Math.max(0, time - lengths[line] * pace); starts[line] = time; }
    time = last.time;
    for (let line = last.line + 1; line < lines.length; line++) { time += lengths[line - 1] * pace; starts[line] = time; }
    // Lines squeezed against the start of the video still come one after another.
    for (let line = 1; line < starts.length; line++) if (starts[line] <= starts[line - 1]) starts[line] = starts[line - 1] + 0.01;
    return starts.map(round);
  }
};

// The lyrics in step with the video: [{start, end, text}]. Null when the timing
// doesn't belong to them (a time per line, for another number of lines).
function applyTiming(timing, lines, isTimed) {
  const worded = lines.filter((line) => line.text);
  if (timing.starts) {
    const starts = timing.starts;
    if (starts.length !== worded.length || !worded.length) return null;
    return worded.map((line, index) => {
      // Nothing says how long a line is sung: until the next one, but not through a
      // long break.
      const longest = starts[index] + Math.max(3, line.text.split(' ').length * 0.6 + 2);
      const next = index + 1 < starts.length ? starts[index + 1] : longest;
      return { start: starts[index], end: Math.max(starts[index], Math.min(next, longest)), text: line.text };
    });
  }
  if (!isTimed) return null;
  const segments = timing.segments || [];
  if (!segments.length) return lines;
  // Before the first segment: its shift.
  const shiftAt = (time) => ([...segments].reverse().find((segment) => segment.from <= time) || segments[0]).shift;
  const moved = worded.map((line) => {
    const shift = shiftAt(line.start);
    const start = Math.max(0, line.start + shift);
    return { start, end: Math.max(start, line.end + shift), text: line.text };
  });
  // A video that leaves out a part of the song has a later segment with a smaller
  // shift, and the lines left out would land on top of the ones that follow. They
  // aren't sung here: the line after them, which is, takes over at once.
  for (let index = moved.length - 2; index >= 0; index--) if (moved[index].start > moved[index + 1].start) moved[index].start = moved[index + 1].start;
  for (let index = 0; index + 1 < moved.length; index++) moved[index].end = Math.max(moved[index].start, Math.min(moved[index].end, moved[index + 1].start));
  return moved;
}

// ---- What's kept per video, and what the player shows of it

const kept = {
  // Raised when the matching gets better, so an answer from older rules is asked
  // again at once. 2: by the song's name alone, then the song YouTube's Music card names.
  rules: 2,
  // Raised when `aligner` gets better, so every video is looked at again.
  timingRules: 1,
  // "Not found" is asked again after this long: the library grows. So is a video
  // that had no captions to fit the lyrics to.
  askAgainAfter: 14 * 24 * 3600 * 1000,

  // What to keep of a `records.match` (null: the library has nothing for the song).
  // The library's text is kept as it came; a timing found later sits beside it.
  entry(match, now) {
    return {
      rules: kept.rules, checkedAt: now,
      lyrics: match ? (match.isTimed ? match.record.syncedLyrics : match.lines.map((line) => line.text).join('\n')) : null,
      isTimed: match ? match.isTimed : null,
      reference: match && match.reference ? match.record.syncedLyrics : null,
      track: match ? match.record.trackName || null : null,
      artist: match ? match.record.artistName || null : null
    };
  },

  // Whether an entry still answers, or the library is asked again.
  isFresh: (entry, now) => !!entry && entry.rules === kept.rules && (entry.lyrics !== null || now - entry.checkedAt < kept.askAgainAfter),

  // The lines whose times a timing is about: the lyrics' own, or the reference's.
  timedLines(entry) {
    if (entry.reference) return lrc.parse(entry.reference);
    return entry.isTimed ? lrc.parse(entry.lyrics) : null;
  },

  // Looks in one caption track for when the lines are sung in this video. Null when
  // the track says nothing (another language, too few words).
  fit(entry, json) {
    if (!entry || !entry.lyrics) return null;
    const timed = kept.timedLines(entry);
    const lines = timed || lrc.untimed(entry.lyrics);
    return lines ? aligner.timing(lines, !!timed, captionWords(json)) : null;
  },

  // What the player shows: {lines, isTimed, isFitted, needsTiming, track, artist,
  // prefersYouTube}, or null when the entry holds no lyrics.
  shown(entry, now) {
    if (!entry || !entry.lyrics) return null;
    let lines = entry.isTimed ? lrc.parse(entry.lyrics) : lrc.untimed(entry.lyrics);
    if (!lines) return null;
    let isTimed = !!entry.isTimed, isFitted = false;
    const moved = entry.timing ? applyTiming(entry.timing, kept.timedLines(entry) || lines, !!kept.timedLines(entry)) : null;
    if (moved) {
      lines = moved;
      isTimed = true;
      isFitted = !!entry.timing.starts || (entry.timing.segments || []).length > 0;
    }
    // Looked at by these rules already; a video without captions may get some.
    const isChecked = entry.timingRules === kept.timingRules
      && (entry.timingHadCaptions !== false || now - (entry.timingCheckedAt || 0) < kept.askAgainAfter);
    return { lines, isTimed, isFitted, needsTiming: !isChecked, track: entry.track || null, artist: entry.artist || null,
      prefersYouTube: entry.prefersYouTube ?? null };
  }
};

// Which caption tracks to fit lyrics to, in order: the ones written in the sung
// language (the one YouTube generated captions for), then the generated one. Without
// a generated track nothing says which language is sung, and an official video can
// have dozens of translations: a few written ones are tried, English first as the
// likeliest. A track in another language costs one request and finds nothing.
function timingTracks(tracks) {
  const generated = tracks.find((track) => track.kind === 'asr');
  if (generated) return [...tracks.filter((track) => track.kind !== 'asr' && track.languageCode === generated.languageCode), generated].slice(0, 3);
  const isEnglish = (track) => /^en\b/.test(track.languageCode || '');
  return [...tracks.filter(isEnglish), ...tracks.filter((track) => !isEnglish(track))].slice(0, 5);
}

// What the lyrics panel shows: 'library' or 'captions' (null: neither). Timed lyrics
// come before YouTube's captions; untimed ones are shown by themselves only when the
// video has no captions. A source picked for this video wins. `hasCaptions` null:
// not known yet, and only what would be shown either way is.
function source(found, hasCaptions, prefersYouTube) {
  if (hasCaptions === null) return found && found.isTimed && prefersYouTube !== true ? 'library' : null;
  if (!found) return hasCaptions ? 'captions' : null;
  if (!hasCaptions) return 'library';
  if (prefersYouTube !== null && prefersYouTube !== undefined) return prefersYouTube ? 'captions' : 'library';
  return found.isTimed ? 'library' : 'captions';
}

module.exports = { key, lrc, songQuery, namedSong, artistFromChannel, records, captionWords, aligner, applyTiming, kept, timingTracks, source };
