//! A song's lyrics fitted to the video by its captions. The lyrics library has the
//! right words and the captions the right times: lines whose words are found together
//! in the captions say when they are sung here, and from enough of them the whole
//! song's timing follows. Too little or contradicting evidence gives nothing: lyrics
//! left as they are beat lyrics moved wrongly.
//!
//! The rule the TV has kept in JavaScript (`core/lyrics.js`, `aligner` and
//! `applyTiming`), here for every app: the same steps and the same numbers, so a video
//! is fitted the same way everywhere.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

/// A line of lyrics; `start` and `end` in seconds, 0 for lyrics without times.
#[derive(Debug, Clone, PartialEq)]
pub struct LyricLine { pub start: f64, pub end: f64, pub text: String }

/// A word of the captions and when it is said.
#[derive(Debug, Clone, PartialEq)]
pub struct Word { pub time: f64, pub text: String }

/// From this time in the lyrics on, every line moves by `shift` seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment { pub from: f64, pub shift: f64 }

/// How lyrics are put in step: timed lyrics moved by segments (none: in step already),
/// or a start for each line of lyrics without usable times.
#[derive(Debug, Clone, PartialEq)]
pub enum Timing { Segments(Vec<Segment>), Starts(Vec<f64>) }

/// Shifts smaller than this are left alone: the captions' own times are no more exact
/// than that (written ones come up about half a second early).
const SMALLEST_SHIFT: f64 = 0.7;
/// Anchors of one segment agree with each other to within this.
const AGREEMENT: f64 = 0.8;

/// Letters and digits only, folded: "Was zählt!" and "WAS ZAHLT" are one key.
fn key(text: &str) -> String {
    text.nfkd().filter(|character| !unicode_normalization::char::is_combining_mark(*character))
        .flat_map(char::to_lowercase).filter(|character| character.is_alphanumeric()).collect()
}

fn word_keys(text: &str) -> Vec<String> { text.split_whitespace().map(key).filter(|word| !word.is_empty()).collect() }

/// To the hundredth, halves up, as JavaScript's `Math.round` does.
fn round(value: f64) -> f64 { (value * 100.0 + 0.5).floor() / 100.0 }

fn median(values: &[f64]) -> f64 {
    if values.is_empty() { return 0.0; }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 1 { sorted[middle] } else { (sorted[middle - 1] + sorted[middle]) / 2.0 }
}

static SOUNDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\([^)]*\)").unwrap());

/// The words of a caption track (YouTube's json3) with their times. Captions YouTube
/// generates carry a time per word; written ones a time per line, and the words are
/// spread over the line.
pub fn caption_words(json: &Value) -> Vec<Word> {
    let mut words = Vec::new();
    for event in json.get("events").and_then(Value::as_array).into_iter().flatten() {
        let (Some(segments), Some(start_ms)) = (event.get("segs").and_then(Value::as_array), event.get("tStartMs").and_then(Value::as_f64)) else { continue };
        let duration = event.get("dDurationMs").and_then(Value::as_f64).unwrap_or(0.0) / 1000.0;
        for segment in segments {
            let Some(text) = segment.get("utf8").and_then(Value::as_str) else { continue };
            let start = (start_ms + segment.get("tOffsetMs").and_then(Value::as_f64).unwrap_or(0.0)) / 1000.0;
            // "[Music]", "(Applause)": sounds, not words.
            let parts = word_keys(&SOUNDS.replace_all(text, " "));
            // A whole line in one piece: sung across the time it's shown, at a singer's pace at most.
            let step = if parts.len() > 1 { (duration / parts.len() as f64).min(0.6) } else { 0.0 };
            for (index, part) in parts.into_iter().enumerate() { words.push(Word { time: start + index as f64 * step, text: part }); }
        }
    }
    words.sort_by(|a, b| a.time.total_cmp(&b.time));
    words
}

/// How `lines` must be moved to be in step with `captions`, or None when the captions
/// say too little (another language, too few words) or contradict themselves.
pub fn timing(lines: &[LyricLine], is_timed: bool, captions: &[Word]) -> Option<Timing> {
    let worded: Vec<&LyricLine> = lines.iter().filter(|line| !line.text.is_empty()).collect();
    let texts: Vec<&str> = worded.iter().map(|line| line.text.as_str()).collect();
    let anchors = anchors(&texts, captions);
    // A handful of lines can match by chance; a real match finds a good part.
    if anchors.len() < 4 || (anchors.len() as f64) < worded.len() as f64 * 0.25 { return None; }
    if is_timed {
        let starts: Vec<f64> = worded.iter().map(|line| line.start).collect();
        if let Some(segments) = segments(&anchors, &starts) { return Some(Timing::Segments(segments)); }
    }
    starts(&anchors, &texts).map(Timing::Starts)
}

/// A line of the lyrics found in the captions: when it starts in the video.
#[derive(Debug, Clone, Copy)]
struct Anchor { line: usize, time: f64 }

/// The lyrics' lines found in the captions, in the order of the song, each later than
/// the one before.
fn anchors(lines: &[&str], captions: &[Word]) -> Vec<Anchor> {
    struct LyricWord { line: usize, position: usize }
    let mut words = Vec::new();
    let mut keys = Vec::new();
    let mut line_lengths = Vec::new();
    for (line, text) in lines.iter().enumerate() {
        let found = word_keys(text);
        line_lengths.push(found.len());
        for (position, word) in found.into_iter().enumerate() { words.push(LyricWord { line, position }); keys.push(word); }
    }
    let (n, m) = (words.len(), captions.len());
    // A concert of hours against one song: nothing to find, and a lot to compute.
    if n == 0 || m == 0 || n * m > 6_000_000 { return Vec::new(); }

    // How alike two words are, once per pair of different words.
    fn ids<'w>(words: impl Iterator<Item = &'w str>, known: &mut Vec<&'w str>) -> Vec<usize> {
        let mut index: HashMap<&str, usize> = HashMap::new();
        words.map(|word| *index.entry(word).or_insert_with(|| { known.push(word); known.len() - 1 })).collect()
    }
    let (mut lyric_words, mut caption_words) = (Vec::new(), Vec::new());
    let a = ids(keys.iter().map(String::as_str), &mut lyric_words);
    let b = ids(captions.iter().map(|word| word.text.as_str()), &mut caption_words);
    let columns = caption_words.len();
    let mut alike = vec![0f32; lyric_words.len() * columns];
    for (i, x) in lyric_words.iter().enumerate() {
        for (j, y) in caption_words.iter().enumerate() { alike[i * columns + j] = likeness(x, y); }
    }

    // The longest run of words both have, in order (both are the song from start to
    // end), longer and exact words counting more.
    let width = m + 1;
    let mut score = vec![0f32; (n + 1) * width];
    for i in 1..=n {
        let row = a[i - 1] * columns;
        for j in 1..=m {
            let mut best = score[(i - 1) * width + j].max(score[i * width + j - 1]);
            let like = alike[row + b[j - 1]];
            if like > 0.0 { best = best.max(score[(i - 1) * width + j - 1] + like); }
            score[i * width + j] = best;
        }
    }
    let mut matched: Vec<Vec<(usize, f64)>> = vec![Vec::new(); lines.len()];
    // Where a word could be one of several in the lyrics (a chorus, "you"), the
    // earliest that gives the same run is taken.
    let (mut i, mut j) = (n, m);
    while i > 0 && j > 0 {
        let like = alike[a[i - 1] * columns + b[j - 1]];
        if score[i * width + j] == score[(i - 1) * width + j] {
            i -= 1;
        } else if like > 0.0 && score[i * width + j] == score[(i - 1) * width + j - 1] + like {
            matched[words[i - 1].line].push((words[i - 1].position, captions[j - 1].time));
            i -= 1;
            j -= 1;
        } else {
            j -= 1;
        }
    }

    let mut anchors = Vec::new();
    for (line, mut found) in matched.into_iter().enumerate() {
        let length = line_lengths[line];
        // One word alone ("Yeah") is found anywhere.
        if length < 2 { continue; }
        found.sort_by(|x, y| x.1.total_cmp(&y.1));
        // A line is sung in one go: its words found together, not one here and one a verse later.
        let window = (length as f64 * 1.2).max(4.0);
        let mut best: &[(usize, f64)] = &[];
        let mut low = 0;
        for high in 0..found.len() {
            while found[high].1 - found[low].1 > window { low += 1; }
            if high - low + 1 > best.len() { best = &found[low..=high]; }
        }
        if best.len() < 2 || (best.len() as f64) < length as f64 * 0.5 { continue; }
        let first = best.iter().fold(best[0], |x, y| if y.0 < x.0 { *y } else { x });
        let last = best.iter().fold(best[0], |x, y| if y.0 > x.0 { *y } else { x });
        // Back from the first word found to where the line starts.
        let pace = if last.0 > first.0 { ((last.1 - first.1) / (last.0 - first.0) as f64).clamp(0.15, 0.8) } else { 0.35 };
        anchors.push(Anchor { line, time: (first.1 - first.0 as f64 * pace).max(0.0) });
    }
    let mut ordered: Vec<Anchor> = Vec::new();
    for anchor in anchors {
        if anchor.time > ordered.last().map_or(-1.0, |last| last.time) { ordered.push(anchor); }
    }
    ordered
}

/// 0 for different words. Captions made from singing get words slightly wrong:
/// "runnin" for "running", "thundr" for "thunder".
fn likeness(a: &str, b: &str) -> f32 {
    let (length_a, length_b) = (a.chars().count(), b.chars().count());
    let length = length_a.max(length_b).min(8) as f64;
    if a == b { return (1.0 + length / 8.0) as f32; }
    let (short, long, short_length) = if length_a <= length_b { (a, b, length_a) } else { (b, a, length_b) };
    // Short words differ by a letter and mean something else: "love", "live".
    if short_length < 4 { return 0.0; }
    if long.starts_with(short) || (short_length >= 5 && distance(a, b) <= if short_length >= 7 { 2 } else { 1 }) { return (0.6 * (1.0 + length / 8.0)) as f32; }
    0.0
}

/// How many letters to change, add or drop to turn one word into the other.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.is_empty() { return b.len(); }
    if b.is_empty() { return a.len(); }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut diagonal = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let above = row[j];
            row[j] = (above + 1).min(row[j - 1] + 1).min(diagonal + usize::from(a[i - 1] != b[j - 1]));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// Lyrics with times: how far to move them. Empty: in step already. None when the
/// anchors don't agree on shifts: the times are of another arrangement, and only a
/// time per line can fit them.
fn segments(anchors: &[Anchor], starts: &[f64]) -> Option<Vec<Segment>> {
    #[derive(Clone)]
    struct Group { lines: Vec<usize>, offsets: Vec<f64> }
    let shift_of = |group: &Group| median(&group.offsets);
    let mut groups: Vec<Group> = Vec::new();
    for anchor in anchors {
        if anchor.line >= starts.len() { continue; }
        let offset = anchor.time - starts[anchor.line];
        match groups.last_mut() {
            Some(last) if (offset - shift_of(last)).abs() <= AGREEMENT => { last.lines.push(anchor.line); last.offsets.push(offset); }
            _ => groups.push(Group { lines: vec![anchor.line], offsets: vec![offset] }),
        }
    }
    // One line on its own between agreeing ones is a wrong match (a chorus found at
    // its other place), not a part of the song.
    let total: usize = groups.iter().map(|group| group.lines.len()).sum();
    let mut kept: Vec<Group> = Vec::new();
    for group in groups.into_iter().filter(|group| group.lines.len() >= 2) {
        match kept.last_mut() {
            Some(last) if (shift_of(&group) - shift_of(last)).abs() <= AGREEMENT => { last.lines.extend(&group.lines); last.offsets.extend(&group.offsets); }
            _ => kept.push(group),
        }
    }
    let agreeing: usize = kept.iter().map(|group| group.lines.len()).sum();
    if agreeing < 4 || (agreeing as f64) < total as f64 * 0.7 || kept.len() > 8 { return None; }
    // Within a part, the lines must really share one shift.
    for group in &kept {
        let shift = shift_of(group);
        if median(&group.offsets.iter().map(|offset| (offset - shift).abs()).collect::<Vec<_>>()) > 0.5 { return None; }
    }
    let mut segments = Vec::new();
    for (index, group) in kept.iter().enumerate() {
        let shift = round(shift_of(group));
        if index == 0 { segments.push(Segment { from: 0.0, shift }); continue; }
        let before = *kept[index - 1].lines.last().unwrap();
        let first = group.lines[0];
        // The video's cut or insert is somewhere between the two parts' lines: most
        // likely in the longest wait between lines there.
        let (mut from, mut longest) = (first, f64::NEG_INFINITY);
        for line in before + 1..=first {
            if starts[line] - starts[line - 1] > longest { longest = starts[line] - starts[line - 1]; from = line; }
        }
        segments.push(Segment { from: round(starts[from]), shift });
    }
    // In step already, as near as captions can tell.
    Some(if segments.iter().all(|segment| segment.shift.abs() < SMALLEST_SHIFT) { Vec::new() } else { segments })
}

/// Lyrics without usable times: a time per line, lines not found placed between their
/// neighbours. None when too few lines were found.
fn starts(anchors: &[Anchor], lines: &[&str]) -> Option<Vec<f64>> {
    let (first, last) = (*anchors.first()?, *anchors.last()?);
    if anchors.len() < 5 || last.line <= first.line || (anchors.len() as f64) < lines.len() as f64 * 0.5 { return None; }
    let lengths: Vec<f64> = lines.iter().map(|text| text.split(' ').filter(|word| !word.is_empty()).count().max(1) as f64).collect();
    let sum = |from: usize, to: usize| lengths[from..to].iter().sum::<f64>();
    // How long a line takes here, for the ones before the first and after the last found.
    let pace = (last.time - first.time) / sum(first.line, last.line);
    let mut starts = vec![0.0; lines.len()];
    for anchor in anchors { starts[anchor.line] = anchor.time; }
    // Between two lines found: the time shared out by how many words each has.
    for pair in anchors.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        if to.line <= from.line + 1 { continue; }
        let words = sum(from.line, to.line);
        let mut passed = 0.0;
        for line in from.line..to.line {
            if line > from.line { starts[line] = from.time + (to.time - from.time) * passed / words; }
            passed += lengths[line];
        }
    }
    let mut time = first.time;
    for line in (0..first.line).rev() { time = (time - lengths[line] * pace).max(0.0); starts[line] = time; }
    time = last.time;
    for line in last.line + 1..lines.len() { time += lengths[line - 1] * pace; starts[line] = time; }
    // Lines squeezed against the start of the video still come one after another.
    for line in 1..starts.len() { if starts[line] <= starts[line - 1] { starts[line] = starts[line - 1] + 0.01; } }
    Some(starts.into_iter().map(round).collect())
}

/// The lyrics in step with the video. None when the timing doesn't belong to them (a
/// time per line, for another number of lines).
pub fn apply(timing: &Timing, lines: &[LyricLine], is_timed: bool) -> Option<Vec<LyricLine>> {
    let worded: Vec<&LyricLine> = lines.iter().filter(|line| !line.text.is_empty()).collect();
    match timing {
        Timing::Starts(starts) => {
            if starts.len() != worded.len() || worded.is_empty() { return None; }
            Some(worded.iter().enumerate().map(|(index, line)| {
                // Nothing says how long a line is sung: until the next one, but not through a long break.
                let longest = starts[index] + (line.text.split(' ').count() as f64 * 0.6 + 2.0).max(3.0);
                let next = starts.get(index + 1).copied().unwrap_or(longest);
                LyricLine { start: starts[index], end: starts[index].max(next.min(longest)), text: line.text.clone() }
            }).collect())
        }
        Timing::Segments(segments) => {
            if !is_timed { return None; }
            if segments.is_empty() { return Some(lines.to_vec()); }
            // Before the first segment: its shift.
            let shift_at = |time: f64| segments.iter().rev().find(|segment| segment.from <= time).unwrap_or(&segments[0]).shift;
            let mut moved: Vec<LyricLine> = worded.iter().map(|line| {
                let shift = shift_at(line.start);
                let start = (line.start + shift).max(0.0);
                LyricLine { start, end: start.max(line.end + shift), text: line.text.clone() }
            }).collect();
            // A video that leaves out a part of the song has a later segment with a
            // smaller shift, and the lines left out would land on top of the ones that
            // follow. They aren't sung here: the line after them takes over at once.
            for index in (0..moved.len().saturating_sub(1)).rev() {
                if moved[index].start > moved[index + 1].start { moved[index].start = moved[index + 1].start; }
            }
            for index in 0..moved.len().saturating_sub(1) {
                moved[index].end = moved[index].start.max(moved[index].end.min(moved[index + 1].start));
            }
            Some(moved)
        }
    }
}

/// Which caption tracks to fit lyrics to, in order, as places in `tracks` (each its
/// language and whether YouTube generated it): the ones written in the sung language
/// (the one YouTube generated captions for), then the generated one. Without a
/// generated track nothing says which language is sung, and an official video can
/// have dozens of translations: a few written ones are tried, English first.
pub fn timing_tracks(tracks: &[(String, bool)]) -> Vec<usize> {
    if let Some(generated) = tracks.iter().position(|(_, is_generated)| *is_generated) {
        let language = &tracks[generated].0;
        let written = (0..tracks.len()).filter(|&index| !tracks[index].1 && &tracks[index].0 == language);
        return written.chain([generated]).take(3).collect();
    }
    // "en", "en-GB", never "eng".
    let is_english = |code: &str| code.strip_prefix("en").is_some_and(|rest| !rest.starts_with(|character: char| character.is_alphanumeric() || character == '_'));
    let (english, other): (Vec<usize>, Vec<usize>) = (0..tracks.len()).partition(|&index| is_english(&tracks[index].0));
    english.into_iter().chain(other).take(5).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // A made-up song, as the TV's own tests have it (never real lyrics).
    const SONG: [(f64, f64, &str); 18] = [
        (14.2, 18.55, "Paper lanterns drifting over the harbor wall"), (18.55, 22.9, "Every window open to the evening rain"),
        (22.9, 27.25, "Somebody is humming on the ferry home"), (27.25, 31.6, "And the tide keeps counting what the day became"),
        (41.1, 45.45, "Hold the light a little longer"), (45.45, 49.8, "Let it carry over water"), (49.8, 54.15, "Hold the light a little longer"),
        (54.15, 58.5, "Until the morning finds the shore"), (68.0, 72.35, "Salt on the railing and a borrowed coat"),
        (72.35, 76.7, "Seven quiet bridges and a creaking boat"), (76.7, 81.05, "Nobody remembers who had lit the flame"),
        (81.05, 85.4, "Only that the river took it all the same"), (94.9, 99.25, "Hold the light a little longer"),
        (99.25, 103.6, "Let it carry over water"), (103.6, 107.95, "Hold the light a little longer"),
        (107.95, 112.3, "Until the morning finds the shore"), (121.8, 126.15, "Lanterns fading slowly into gray"),
        (126.15, 130.5, "Tomorrow we will fold another day"),
    ];

    fn song() -> Vec<LyricLine> { SONG.iter().map(|(start, end, text)| LyricLine { start: *start, end: *end, text: text.to_string() }).collect() }

    /// The words alone, with the blank lines between verses that a library's plain lyrics have.
    fn words() -> Vec<LyricLine> {
        let mut lines = Vec::new();
        for (index, line) in song().into_iter().enumerate() {
            if [4, 8, 12, 16].contains(&index) { lines.push(LyricLine { start: 0.0, end: 0.0, text: String::new() }); }
            lines.push(LyricLine { start: 0.0, end: 0.0, ..line });
        }
        lines
    }

    /// A caption track (json3) saying `lines` at their times moved by `shift(start)`.
    fn captions(lines: &[LyricLine], shift: impl Fn(f64) -> f64, per_word: bool) -> Value {
        json!({ "events": lines.iter().map(|line| {
            let start = ((line.start + shift(line.start)) * 1000.0).round();
            if !per_word { return json!({ "tStartMs": start, "dDurationMs": 3500, "segs": [{ "utf8": line.text.to_lowercase() }] }); }
            // Generated captions: a time per word.
            let segments: Vec<Value> = line.text.split(' ').enumerate().map(|(index, word)| json!({
                "utf8": format!("{}{}", if index > 0 { " " } else { "" }, word.to_lowercase()), "tOffsetMs": index * 400 })).collect();
            json!({ "tStartMs": start, "dDurationMs": 3500, "segs": segments })
        }).collect::<Vec<_>>() })
    }

    fn near(a: f64, b: f64) -> bool { (a - b).abs() < 1e-9 }

    // Every number below is what the TV's JavaScript gives for the same input.
    #[test]
    fn timed_lyrics_move_by_one_shift_or_by_parts() {
        let lines = song();
        // A 12 second intro before the song: one shift for all of it.
        let timing = timing(&lines, true, &caption_words(&captions(&lines, |_| 12.0, false))).unwrap();
        assert_eq!(timing, Timing::Segments(vec![Segment { from: 0.0, shift: 12.0 }]));
        let moved = apply(&timing, &lines, true).unwrap();
        assert_eq!(moved.len(), lines.len());
        assert!(near(moved[0].start, 26.2));

        // Generated captions, a time per word, and a scene that stops the music halfway.
        let pause = lines[8].start;
        let found = super::timing(&lines, true, &caption_words(&captions(&lines, |start| if start >= pause { 30.0 } else { 2.0 }, true))).unwrap();
        assert_eq!(found, Timing::Segments(vec![Segment { from: 0.0, shift: 2.0 }, Segment { from: 68.0, shift: 30.0 }]));
        let moved = apply(&found, &lines, true).unwrap();
        let expected = [16.2, 20.55, 24.9, 29.25, 43.1, 47.45, 51.8, 56.15, 98.0, 102.35, 106.7, 111.05, 124.9, 129.25, 133.6, 137.95, 151.8, 156.15];
        assert!(moved.iter().zip(expected).all(|(line, start)| near(line.start, start)), "{moved:?}");

        // In step already, as near as captions can tell: left alone.
        assert_eq!(super::timing(&lines, true, &caption_words(&captions(&lines, |_| 0.4, false))), Some(Timing::Segments(vec![])));
        assert_eq!(apply(&Timing::Segments(vec![]), &lines, true), Some(lines.clone()));
        // Captions of something else say nothing.
        let elsewhere: Vec<LyricLine> = lines.iter().enumerate().map(|(index, line)| LyricLine { text: format!("completely unrelated sentence number {index} spoken"), ..line.clone() }).collect();
        assert_eq!(super::timing(&lines, true, &caption_words(&captions(&elsewhere, |_| 0.0, false))), None);
        assert_eq!(super::timing(&lines, true, &[]), None);
    }

    #[test]
    fn words_without_times_get_a_time_per_line() {
        let words = words();
        let heard: Vec<LyricLine> = song().into_iter().enumerate().filter(|(index, _)| index % 3 != 1).map(|(_, line)| line).collect();
        let timing = timing(&words, false, &caption_words(&captions(&heard, |_| 20.0, false))).unwrap();
        let expected = vec![34.2, 38.55, 42.9, 47.25, 58.17, 65.45, 69.8, 78.9, 88.0, 92.35, 96.7, 101.05, 114.9, 119.65, 123.6, 127.95, 137.88, 146.15];
        assert_eq!(timing, Timing::Starts(expected));
        let moved = apply(&timing, &words, false).unwrap();
        let ends = [38.55, 42.9, 47.25, 54.65, 63.77, 69.8, 75.4, 84.5, 92.35, 96.7, 101.05, 108.45, 119.65, 123.6, 127.95, 133.55, 142.88, 151.75];
        assert!(moved.iter().zip(ends).all(|(line, end)| (line.end - end).abs() < 1e-6), "{moved:?}");
        // A timing for other lyrics doesn't apply, nor segments to lyrics without times.
        assert_eq!(apply(&Timing::Starts(vec![1.0, 2.0, 3.0]), &words, false), None);
        assert_eq!(apply(&Timing::Segments(vec![]), &words, false), None);
    }

    #[test]
    fn caption_words_and_alike_words() {
        assert!(likeness("running", "runnin") > 0.0);
        assert_eq!(likeness("love", "live"), 0.0);
        let found = caption_words(&json!({ "events": [{ "tStartMs": 1000, "dDurationMs": 2000, "segs": [{ "utf8": "[Music] Hello, wörld" }] }, { "segs": [] }] }));
        assert_eq!(found, vec![Word { time: 1.0, text: "hello".into() }, Word { time: 1.6, text: "world".into() }]);
        let generated = caption_words(&captions(&song()[..2], |_| 0.0, true));
        assert_eq!(generated.len(), 14);
        assert!(near(generated[13].time, 20.95) && generated[13].text == "rain");
        assert_eq!(caption_words(&json!("not captions")), vec![]);
    }

    #[test]
    fn which_caption_tracks_fit_lyrics() {
        let track = |code: &str, generated: bool| (code.to_string(), generated);
        let tracks = [track("de", false), track("en", false), track("en", true)];
        assert_eq!(timing_tracks(&tracks), vec![1, 2]);
        // Nothing generated: a few written ones, English first.
        assert_eq!(timing_tracks(&tracks[..2]), vec![1, 0]);
        assert_eq!(timing_tracks(&[track("eng", false), track("en-GB", false)]), vec![1, 0]);
        let many: Vec<(String, bool)> = (0..30).map(|index| track(&format!("x{index}"), false)).collect();
        assert_eq!(timing_tracks(&many).len(), 5);
        assert_eq!(timing_tracks(&[]), Vec::<usize>::new());
    }
}
