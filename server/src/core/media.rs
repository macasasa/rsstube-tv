//! Videos kept as files: what they are called, whether every app can play one, and
//! which part of one was asked for. No files are touched here but the one handed in.

use std::io::{Read, Seek, SeekFrom};

use super::ids::is_video_id;
use super::rules::Line;

/// The longest a title or a channel's name gets in a file name, in bytes: the whole
/// name must stay under the 255 that file systems allow, in any script.
const LONGEST_NAME: usize = 120;
/// A file's index is a few megabytes for hours of video; nothing sane is near this.
const LARGEST_INDEX: u64 = 64 * 1024 * 1024;

// ---- Names

/// Text as part of a file name on any system a share is read from: no separators or
/// reserved characters, no leading dot (hidden), nothing trailing that Windows drops.
pub fn name_part(text: &str, otherwise: &str) -> String {
    let cleaned: String = text.chars().map(|character| if character.is_control() || "/\\:*?\"<>|".contains(character) { ' ' } else { character }).collect();
    let mut name = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    while name.len() > LONGEST_NAME { name.pop(); }
    let name = name.trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']);
    if name.is_empty() { otherwise.to_string() } else { name.to_string() }
}

/// What a video's files are named after.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Details { pub title: String, pub channel_id: Option<String>, pub channel_title: String, pub published_at: Option<i64> }

/// Where a video's files go, without the ending, under the library folder:
/// `Channel [channelID]/Season 2026/2026-03-14 - Title [videoID]`. Other players read
/// it as a show with seasons; the server itself only trusts the IDs.
pub fn place(video_id: &str, details: &Details) -> String {
    let channel = name_part(&details.channel_title, "Unknown Channel");
    let folder = match &details.channel_id { Some(id) => format!("{channel} [{id}]"), None => channel };
    let title = name_part(&details.title, "Video");
    let date = details.published_at.and_then(|at| time::OffsetDateTime::from_unix_timestamp(at.div_euclid(1000)).ok()).map(|at| at.date());
    match date {
        Some(date) => format!("{folder}/Season {:04}/{:04}-{:02}-{:02} - {title} [{video_id}]", date.year(), date.year(), u8::from(date.month()), date.day()),
        None => format!("{folder}/Season Unknown/{title} [{video_id}]"),
    }
}

/// The video a file is about and what follows its ID: `Title [jNQXAC9IVRw].en.json3`
/// → (`jNQXAC9IVRw`, `.en.json3`). The last bracketed ID counts: titles have brackets too.
pub fn video_of(file_name: &str) -> Option<(&str, &str)> {
    let mut end = file_name.len();
    while let Some(close) = file_name[..end].rfind(']') {
        if let Some(open) = file_name[..close].rfind('[') {
            if is_video_id(&file_name[open + 1..close]) { return Some((&file_name[open + 1..close], &file_name[close + 1..])); }
        }
        end = close;
    }
    None
}

// ---- The file every app plays

/// What an MP4 says about itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Film { pub duration: f64, pub width: u32, pub height: u32 }

/// What is taken: `Everywhere`, a file every app plays (H.264 with AAC), or `Sharp`, one of
/// more than 1080p, which YouTube has only in AV1 and VP9: some devices play it, so it is
/// only ever beside the first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wanted { Everywhere, Sharp }

/// Reads a file's index and refuses what some app couldn't play, as a word:
/// `notVideo` (no MP4 with a picture), `codec` (not H.264 with AAC), `indexLast` (the
/// index after the picture, so it can't start before all of it arrived).
pub fn inspect(file: &mut (impl Read + Seek)) -> Result<Film, &'static str> { look(file, Wanted::Everywhere).map(|(film, _)| film) }

/// The same of a sharp file, with its codecs as a browser is asked about them.
pub fn inspect_sharp(file: &mut (impl Read + Seek)) -> Result<(Film, String), &'static str> { look(file, Wanted::Sharp) }

fn look(file: &mut (impl Read + Seek), wanted: Wanted) -> Result<(Film, String), &'static str> {
    const NOT_VIDEO: &str = "notVideo";
    let length = file.seek(SeekFrom::End(0)).map_err(|_| NOT_VIDEO)?;
    let (mut at, mut seen_type, mut seen_data) = (0u64, false, false);
    while at + 8 <= length {
        file.seek(SeekFrom::Start(at)).map_err(|_| NOT_VIDEO)?;
        let mut head = [0u8; 16];
        file.read_exact(&mut head[..8]).map_err(|_| NOT_VIDEO)?;
        let (mut size, mut header) = (number(&head, 0, 4).unwrap_or(0), 8);
        if size == 1 { file.read_exact(&mut head[8..]).map_err(|_| NOT_VIDEO)?; size = number(&head, 8, 8).unwrap_or(0); header = 16; }
        if size == 0 { size = length - at; }
        if size < header || at.checked_add(size).is_none_or(|end| end > length) { return Err(NOT_VIDEO); }
        match &head[4..8] {
            b"ftyp" => seen_type = true,
            // Every MP4 starts by saying it is one; anything else is another kind of file.
            _ if !seen_type => return Err(NOT_VIDEO),
            b"mdat" => seen_data = true,
            b"moov" => {
                if size > LARGEST_INDEX { return Err(NOT_VIDEO); }
                let mut index = vec![0u8; (size - header) as usize];
                file.read_exact(&mut index).map_err(|_| NOT_VIDEO)?;
                let film = film(&index, wanted)?;
                return if seen_data { Err("indexLast") } else { Ok(film) };
            }
            _ => {}
        }
        at += size;
    }
    Err(NOT_VIDEO)
}

fn number(bytes: &[u8], at: usize, length: usize) -> Option<u64> {
    Some(bytes.get(at..at.checked_add(length)?)?.iter().fold(0, |value, byte| value << 8 | u64::from(*byte)))
}

/// The boxes directly inside `bytes`, as (kind, contents). Stops at the first that doesn't fit.
fn boxes(bytes: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let size = number(bytes, at, 4)? as usize;
        let end = at.checked_add(size).filter(|end| size >= 8 && *end <= bytes.len())?;
        let found = (&bytes[at + 4..at + 8], &bytes[at + 8..end]);
        at = end;
        Some(found)
    })
}

fn inside<'b>(bytes: &'b [u8], path: &[&[u8; 4]]) -> Option<&'b [u8]> {
    path.iter().try_fold(bytes, |bytes, kind| boxes(bytes).find(|(found, _)| *found == kind.as_slice()).map(|(_, contents)| contents))
}

/// `av01.0.12M.08`, `vp09.00.51.08` or `hvc1.2.4.L153.B0`, from the box that says how to unpack the picture.
fn codecs(entry: &[u8], format: &[u8]) -> Option<String> {
    // The entry's own fields come first: 8 bytes of box, 78 of picture.
    let inside = |kind: &[u8; 4]| boxes(entry.get(86..)?).find(|(found, _)| *found == kind).map(|(_, contents)| contents);
    match format {
        b"av01" => {
            let about = inside(b"av1C")?;
            let (first, second) = (*about.get(1)?, *about.get(2)?);
            let depth = if second & 0x40 == 0 { 8 } else if second & 0x20 == 0 { 10 } else { 12 };
            Some(format!("av01.{}.{:02}{}.{depth:02}", first >> 5, first & 0x1f, if second & 0x80 == 0 { 'M' } else { 'H' }))
        }
        b"vp09" => { let about = inside(b"vpcC")?; Some(format!("vp09.{:02}.{:02}.{:02}", about.get(4)?, about.get(5)?, about.get(6)? >> 4)) }
        // HEVC as a phone records it: `hvc1.2.4.L153.B0`, ISO/IEC 14496-15 annex E. Only `hvc1`,
        // whose parameters are in the box: Apple's players refuse `hev1`.
        b"hvc1" => {
            let about = inside(b"hvcC")?;
            let first = *about.get(1)?;
            let compatible = u32::from_be_bytes(about.get(2..6)?.try_into().ok()?).reverse_bits();
            let constraints = about.get(6..12)?;
            let kept = constraints.iter().rposition(|byte| *byte != 0).map_or(&constraints[..0], |last| &constraints[..=last]);
            let constraints: String = kept.iter().map(|byte| format!(".{byte:X}")).collect();
            let space = ["", "A", "B", "C"][usize::from(first >> 6)];
            Some(format!("hvc1.{space}{}.{compatible:X}.{}{}{constraints}", first & 0x1f, if first & 0x20 == 0 { 'L' } else { 'H' }, about.get(12)?))
        }
        _ => None,
    }
}

fn film(index: &[u8], wanted: Wanted) -> Result<(Film, String), &'static str> {
    let header = inside(index, &[b"mvhd"]).ok_or("notVideo")?;
    let (scale, length) = if header.first() == Some(&1) { (number(header, 20, 4), number(header, 24, 8)) } else { (number(header, 12, 4), number(header, 16, 4)) };
    let scale = scale.filter(|scale| *scale > 0).ok_or("notVideo")?;
    let duration = length.ok_or("notVideo")? as f64 / scale as f64;
    let (mut size, mut picture) = (None, String::new());
    for (_, track) in boxes(index).filter(|(kind, _)| *kind == b"trak") {
        let Some(media) = inside(track, &[b"mdia"]) else { continue };
        let kind = inside(media, &[b"hdlr"]).and_then(|handler| handler.get(8..12));
        // One description per track: version and count (8 bytes), then the first entry.
        let Some(entry) = inside(media, &[b"minf", b"stbl", b"stsd"]).and_then(|descriptions| descriptions.get(8..)) else { continue };
        let format = entry.get(4..8).unwrap_or(b"");
        match kind {
            Some(b"vide") if size.is_none() => {
                match wanted {
                    Wanted::Everywhere => if format != b"avc1" && format != b"avc3" { return Err("codec"); },
                    Wanted::Sharp => picture = codecs(entry, format).ok_or("codec")?,
                }
                size = number(entry, 32, 2).zip(number(entry, 34, 2));
            }
            Some(b"soun") if format != b"mp4a" => return Err("codec"),
            _ => {}
        }
    }
    let (width, height) = size.ok_or("notVideo")?;
    Ok((Film { duration, width: width as u32, height: height as u32 }, if picture.is_empty() { picture } else { format!("{picture}, mp4a.40.2") }))
}

// ---- Part of a file

/// Which bytes a `Range` header asks for, of a file `length` long: (first, last).
#[derive(Debug, PartialEq)]
pub enum Part { Whole, Bytes(u64, u64), Impossible }

/// One range only: an app that asks for several gets the whole file, as HTTP allows.
pub fn part(header: Option<&str>, length: u64) -> Part {
    let Some(asked) = header.and_then(|header| header.trim().strip_prefix("bytes=")) else { return Part::Whole };
    let Some((first, last)) = asked.split_once('-').filter(|_| !asked.contains(',')) else { return Part::Whole };
    let read = |text: &str| text.trim().parse::<u64>();
    let found = match (first.trim().is_empty(), last.trim().is_empty()) {
        // The last so many bytes.
        (true, false) => match read(last) { Ok(count) => (count > 0 && length > 0).then(|| (length.saturating_sub(count), length - 1)), Err(_) => return Part::Whole },
        (false, true) => match read(first) { Ok(first) => Some((first, length.saturating_sub(1))), Err(_) => return Part::Whole },
        (false, false) => match (read(first), read(last)) { (Ok(first), Ok(last)) if first <= last => Some((first, last.min(length.saturating_sub(1)))), _ => return Part::Whole },
        (true, true) => return Part::Whole,
    };
    match found { Some((first, last)) if first < length => Part::Bytes(first, last), _ => Part::Impossible }
}

// ---- Captions

/// Caption lines as WebVTT, which a browser's own player draws.
pub fn webvtt(lines: &[Line]) -> String {
    let stamp = |seconds: f64| { let ms = (seconds.max(0.0) * 1000.0).round() as u64; format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000) };
    let mut text = String::from("WEBVTT\n\n");
    for line in lines.iter().filter(|line| line.end > line.start) {
        // The words of a stranger: nothing in them is markup, and none ends the cue early.
        let words = line.text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").split(['\n', '\r']).filter(|part| !part.trim().is_empty()).collect::<Vec<_>>().join("\n");
        if !words.is_empty() { text.push_str(&format!("{} --> {}\n{words}\n\n", stamp(line.start), stamp(line.end))); }
    }
    text
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;

    fn boxed(kind: &[u8; 4], contents: &[u8]) -> Vec<u8> { [&(contents.len() as u32 + 8).to_be_bytes()[..], kind, contents].concat() }

    fn track(handler: &[u8; 4], format: &[u8; 4], size: (u16, u16), unpacking: &[u8]) -> Vec<u8> {
        let mut entry = [0u8; 78];
        entry[24..26].copy_from_slice(&size.0.to_be_bytes());
        entry[26..28].copy_from_slice(&size.1.to_be_bytes());
        let described = [&[0, 0, 0, 0, 0, 0, 0, 1][..], &boxed(format, &[&entry[..], unpacking].concat())].concat();
        let media = [boxed(b"hdlr", &[&[0u8; 8][..], handler, &[0; 12]].concat()), boxed(b"minf", &boxed(b"stbl", &boxed(b"stsd", &described)))].concat();
        boxed(b"trak", &boxed(b"mdia", &media))
    }

    /// The least a file needs to be taken for a film: an index and some "picture".
    pub fn mp4(video: &[u8; 4], sound: &[u8; 4], index_first: bool, data: &[u8]) -> Vec<u8> { whole(video, sound, index_first, data, (1920, 1080), b"") }

    /// A 4K file in AV1, as YouTube has them.
    pub fn sharp() -> Vec<u8> { whole(b"av01", b"mp4a", true, b"sharper", (3840, 2160), &boxed(b"av1C", &[0x81, 0x0c, 0x00, 0x00])) }

    fn whole(video: &[u8; 4], sound: &[u8; 4], index_first: bool, data: &[u8], size: (u16, u16), unpacking: &[u8]) -> Vec<u8> {
        let mut header = vec![0u8; 100];
        header[12..16].copy_from_slice(&1000u32.to_be_bytes());
        header[16..20].copy_from_slice(&90_500u32.to_be_bytes());
        let index = boxed(b"moov", &[boxed(b"mvhd", &header), track(b"vide", video, size, unpacking), track(b"soun", sound, (0, 0), b"")].concat());
        let (kind, data) = (boxed(b"ftyp", b"isom\0\0\0\0"), boxed(b"mdat", data));
        if index_first { [kind, index, data].concat() } else { [kind, data, index].concat() }
    }

    #[test]
    fn a_file_every_app_plays_is_told_from_the_rest() {
        let look = |bytes: Vec<u8>| inspect(&mut Cursor::new(bytes));
        assert_eq!(look(mp4(b"avc1", b"mp4a", true, b"picture")), Ok(Film { duration: 90.5, width: 1920, height: 1080 }));
        assert_eq!(look(mp4(b"avc1", b"mp4a", false, b"picture")), Err("indexLast"));
        assert_eq!(look(mp4(b"vp09", b"mp4a", true, b"")), Err("codec"));
        assert_eq!(look(mp4(b"avc1", b"Opus", true, b"")), Err("codec"));
        for other in [&b""[..], b"hello", b"\x1aE\xdf\xa3 a Matroska file, not an MP4", &[0xff; 4000]] { assert_eq!(look(other.to_vec()), Err("notVideo")); }
        // Cut anywhere before its index is whole, it is refused and nothing breaks.
        let whole = mp4(b"avc1", b"mp4a", true, b"");
        for length in 0..whole.len() - 8 { assert_eq!(look(whole[..length].to_vec()), Err("notVideo"), "{length}"); }
    }

    #[test]
    fn a_sharper_file_says_what_it_takes_to_play_it() {
        let look = |bytes: Vec<u8>| inspect_sharp(&mut Cursor::new(bytes));
        assert_eq!(look(sharp()), Ok((Film { duration: 90.5, width: 3840, height: 2160 }, "av01.0.12M.08, mp4a.40.2".into())));
        assert_eq!(inspect(&mut Cursor::new(sharp())), Err("codec"), "never in place of the one every app plays");
        // HEVC Main 10, level 5.1, as an iPhone records 4K: Apple's players take it.
        let hevc = whole(b"hvc1", b"mp4a", true, b"", (3840, 2160), &boxed(b"hvcC", &[1, 0x02, 0x20, 0, 0, 0, 0xb0, 0, 0, 0, 0, 0, 153, 0xf0]));
        assert_eq!(look(hevc).unwrap().1, "hvc1.2.4.L153.B0, mp4a.40.2");
        assert_eq!(look(whole(b"hev1", b"mp4a", true, b"", (3840, 2160), &boxed(b"hvcC", &[1, 0x02, 0x20, 0, 0, 0, 0xb0, 0, 0, 0, 0, 0, 153]))), Err("codec"));
        let vp9 = |unpacking: &[u8]| look(whole(b"vp09", b"mp4a", true, b"", (2560, 1440), unpacking));
        assert_eq!(vp9(&boxed(b"vpcC", &[1, 0, 0, 0, 0, 50, 0x80, 1, 1, 1, 0, 0])).unwrap().1, "vp09.00.50.08, mp4a.40.2");
        for broken in [&b""[..], &boxed(b"vpcC", &[1, 0, 0, 0, 0]), &boxed(b"av1C", &[1])] { assert_eq!(vp9(broken), Err("codec")); }
        assert_eq!(look(mp4(b"avc1", b"mp4a", true, b"")), Err("codec"));
    }

    #[test]
    fn a_file_is_named_for_people_and_found_by_its_id() {
        let details = Details { title: "What/is: this? [Official]".into(), channel_id: Some("UCHnyfMqiRRG1u-2MsSQLbXA".into()), channel_title: "Veritasium".into(), published_at: Some(1_773_446_400_000) };
        let name = place("jNQXAC9IVRw", &details);
        assert_eq!(name, "Veritasium [UCHnyfMqiRRG1u-2MsSQLbXA]/Season 2026/2026-03-14 - What is this [Official] [jNQXAC9IVRw]");
        assert_eq!(video_of(&format!("{name}.mp4")), Some(("jNQXAC9IVRw", ".mp4")));
        assert_eq!(video_of("A [jNQXAC9IVRw].en.json3"), Some(("jNQXAC9IVRw", ".en.json3")));
        assert_eq!(video_of("A [jNQXAC9IVRw] [live].mp4"), Some(("jNQXAC9IVRw", " [live].mp4")));
        for none in ["A.mp4", "A [short].mp4", "] [", "[jNQXAC9IVRw", "日本[語]"] { assert_eq!(video_of(none), None, "{none}"); }
        assert_eq!(place("jNQXAC9IVRw", &Details::default()), "Unknown Channel/Season Unknown/Video [jNQXAC9IVRw]");
        // A title can't climb out of the folder, hide the file, or outgrow the system's limit.
        assert_eq!(name_part("../../etc/passwd", "x"), "etc passwd");
        assert_eq!(name_part(" .. ", "x"), "x");
        let long = name_part(&"日".repeat(300), "x");
        assert!(long.len() <= LONGEST_NAME && long.chars().all(|character| character == '日'));
    }

    #[test]
    fn a_range_is_read_as_http_means_it() {
        assert_eq!(part(None, 100), Part::Whole);
        assert_eq!(part(Some("bytes=0-"), 100), Part::Bytes(0, 99));
        assert_eq!(part(Some("bytes=10-19"), 100), Part::Bytes(10, 19));
        assert_eq!(part(Some("bytes=90-500"), 100), Part::Bytes(90, 99));
        assert_eq!(part(Some("bytes=-5"), 100), Part::Bytes(95, 99));
        assert_eq!(part(Some("bytes=-500"), 100), Part::Bytes(0, 99));
        for past in ["bytes=100-", "bytes=200-300", "bytes=-0"] { assert_eq!(part(Some(past), 100), Part::Impossible, "{past}"); }
        for unread in ["bytes=5-2", "bytes=a-b", "bytes=0-1,5-6", "bytes=-", "items=0-5", "bytes=99999999999999999999-"] { assert_eq!(part(Some(unread), 100), Part::Whole, "{unread}"); }
        assert_eq!(part(Some("bytes=0-"), 0), Part::Impossible);
    }

    #[test]
    fn captions_for_a_browser_are_only_ever_words() {
        let line = |start: f64, end: f64, text: &str| Line { start, end, text: text.into() };
        assert_eq!(webvtt(&[line(1.5, 3.0, "a <b>\n\nc --> d"), line(3661.0, 3662.25, "&"), line(5.0, 5.0, "never shown")]),
            "WEBVTT\n\n00:00:01.500 --> 00:00:03.000\na &lt;b&gt;\nc --&gt; d\n\n01:01:01.000 --> 01:01:02.250\n&amp;\n\n");
    }
}
