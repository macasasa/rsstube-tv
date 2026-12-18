//! ffmpeg: the file every app plays (H.264 with AAC in an MP4 whose index comes first, at
//! most 1080p, in standard colour) made from an original that was put in the server's
//! import folder in another form. The server keeps the original as it came; this is
//! the copy for playing, which can always be made again (docs/SERVER.md, "For a worker").

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::tool::{Failure, Report, Step, Stopped};

/// The shorter side of the file every app plays, at most: a 4K original stays the sharper
/// file the server serves beside it, when it is one a device can be asked about.
const EVERYWHERE: u64 = 1080;
/// Silent for this long, it hangs: ffmpeg says how far it is every half second.
const SILENCE: Duration = Duration::from_secs(10 * 60);
const TELL_EVERY: Duration = Duration::from_secs(1);
const KEPT_OUTPUT: usize = 20_000;
/// Standard colour's tags on what HDR was turned into: the frames carry the original's
/// otherwise, and a player would read the picture made here as HDR.
const STANDARD: &str = "setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709";

/// `tone_maps`: this ffmpeg has zimg (`zscale`), which brings HDR to standard colour
/// properly; the worker's image has it. Without, HDR is only converted to standard
/// colour's matrix, and looks paler.
#[derive(Clone)]
pub struct Converter { pub ffmpeg: PathBuf, pub ffprobe: PathBuf, pub tone_maps: bool }

/// What ffprobe says of an original: its length, its picture's size and colour, and
/// whether it has sound.
#[derive(Debug, Clone, PartialEq)]
pub struct Probe { pub duration: f64, pub width: u64, pub height: u64, pub is_hdr: bool, pub has_sound: bool }

impl Probe {
    /// Nil for an answer with no picture in it.
    pub fn read(answer: &Value) -> Option<Probe> {
        let streams = answer["streams"].as_array()?;
        // A cover picture comes as a "video" stream too: never the one that plays.
        let picture = streams.iter().find(|stream| stream["codec_type"] == "video" && stream["disposition"]["attached_pic"] != 1)?;
        let number = |value: &Value| value.as_str().and_then(|text| text.parse::<f64>().ok()).or_else(|| value.as_f64()).filter(|number| number.is_finite() && *number > 0.0);
        let side = |name: &str| picture[name].as_u64().filter(|side| *side > 0);
        let transfer = picture["color_transfer"].as_str().unwrap_or("");
        Some(Probe {
            duration: number(&answer["format"]["duration"]).or_else(|| number(&picture["duration"])).unwrap_or(0.0),
            width: side("width")?, height: side("height")?,
            // PQ (HDR10, Dolby Vision's base) and HLG, as a phone records it.
            is_hdr: transfer == "smpte2084" || transfer == "arib-std-b67",
            has_sound: streams.iter().any(|stream| stream["codec_type"] == "audio"),
        })
    }

    /// The size it is made at: the shorter side at most 1080, both even, as H.264 needs.
    pub fn target(&self) -> (u64, u64) {
        let shorter = self.width.min(self.height);
        let scale = if shorter > EVERYWHERE { EVERYWHERE as f64 / shorter as f64 } else { 1.0 };
        let even = |side: u64| ((side as f64 * scale / 2.0).round() as u64 * 2).max(2);
        (even(self.width), even(self.height))
    }
}

impl Converter {
    /// Whether this ffmpeg can bring HDR to standard colour properly.
    pub fn can_tone_map(ffmpeg: &Path) -> bool {
        Command::new(ffmpeg).args(["-hide_banner", "-filters"]).stdin(Stdio::null()).output()
            .is_ok_and(|answer| String::from_utf8_lossy(&answer.stdout).lines().any(|line| line.split_whitespace().nth(1) == Some("zscale")))
    }

    pub fn probe(&self, source: &Path) -> Result<Probe, Failure> {
        let answer = Command::new(&self.ffprobe).args(["-v", "error", "-print_format", "json", "-show_streams", "-show_format"]).arg(source).stdin(Stdio::null()).output()
            .map_err(|error| Failure { reason: "tool", needs: 0, message: format!("ffprobe doesn't start: {error}") })?;
        let said = String::from_utf8_lossy(&answer.stderr).chars().take(KEPT_OUTPUT).collect::<String>();
        serde_json::from_slice(&answer.stdout).ok().as_ref().and_then(Probe::read)
            .ok_or(Failure { reason: "unplayable", needs: 0, message: format!("no picture ffmpeg can read: {said}") })
    }

    /// What ffmpeg is told. x264 in software, which every machine has: a home server's
    /// graphics, which could be quicker, differ from one machine to the next.
    pub fn arguments(probe: &Probe, source: &Path, made: &Path, tone_maps: bool) -> Vec<String> {
        let (width, height) = probe.target();
        let picture = if probe.is_hdr && !tone_maps {
            format!("scale={width}:{height}:flags=lanczos:in_color_matrix=bt2020:out_color_matrix=bt709,format=yuv420p,{STANDARD}")
        } else if probe.is_hdr {
            // HDR to standard colour, as few screens show HDR right from an 8-bit file.
            format!("zscale=w={width}:h={height}:t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p,{STANDARD}")
        } else {
            format!("scale={width}:{height}:flags=lanczos,format=yuv420p")
        };
        let mut arguments: Vec<String> = ["-hide_banner", "-nostdin", "-y", "-i"].map(String::from).into();
        arguments.push(source.to_string_lossy().into_owned());
        arguments.extend(["-map", "0:v:0", "-map", "0:a:0?", "-vf", &picture, "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-profile:v", "high"].map(String::from));
        arguments.extend(["-c:a", "aac", "-b:a", "160k", "-ac", "2", "-movflags", "+faststart", "-max_muxing_queue_size", "4096", "-progress", "pipe:1", "-nostats"].map(String::from));
        arguments.push(made.to_string_lossy().into_owned());
        arguments
    }

    /// Makes the file. `tell` hears how far it is every second, in the original's bytes
    /// (so a screen says "1.2 GB of 3.4 GB"), and answers whether to go on.
    pub fn convert(&self, source: &Path, made: &Path, probe: &Probe, tell: &mut dyn FnMut(Report) -> bool) -> Result<(), Stopped> {
        let size = std::fs::metadata(source).map(|file| file.len()).unwrap_or(0);
        let mut child = Command::new(&self.ffmpeg).args(Self::arguments(probe, source, made, self.tone_maps)).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
            .map_err(|error| Stopped::Failed(Failure { reason: "tool", needs: 0, message: format!("ffmpeg doesn't start: {error}") }))?;
        let (send, lines) = channel();
        let outputs: [(Box<dyn Read + Send>, bool); 2] = [(Box::new(child.stdout.take().expect("its output")), true), (Box::new(child.stderr.take().expect("its errors")), false)];
        for (output, is_progress) in outputs {
            let send = send.clone();
            std::thread::spawn(move || {
                let mut output = BufReader::new(output);
                let mut line = Vec::new();
                while output.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
                    if send.send((is_progress, String::from_utf8_lossy(&line).trim_end().to_string())).is_err() { break; }
                    line.clear();
                }
            });
        }
        drop(send);
        let (mut said, mut seconds, mut cancelled) = (String::new(), 0.0f64, false);
        let (mut told, mut heard, started) = (Instant::now(), Instant::now(), Instant::now());
        loop {
            match lines.recv_timeout(TELL_EVERY) {
                Ok((true, line)) => { heard = Instant::now(); if let Some(time) = line.strip_prefix("out_time_us=").and_then(|time| time.parse::<f64>().ok()) { seconds = time / 1_000_000.0; } }
                Ok((false, line)) => { heard = Instant::now(); if said.len() < KEPT_OUTPUT { said.push_str(&line); said.push('\n'); } }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if told.elapsed() >= TELL_EVERY {
                told = Instant::now();
                let fraction = if probe.duration > 0.0 { (seconds / probe.duration).clamp(0.0, 1.0) } else { 0.0 };
                let done = (size as f64 * fraction) as u64;
                let speed = (done as f64 / started.elapsed().as_secs_f64().max(1.0)) as u64;
                cancelled = !tell(Report { step: Step::Converting, done, total: size, speed });
            }
            let hangs = heard.elapsed() > SILENCE;
            if cancelled || hangs { let _ = child.kill(); if hangs { said.push_str("it said nothing for too long\n"); } break; }
        }
        let worked = child.wait().is_ok_and(|status| status.success());
        if cancelled { let _ = std::fs::remove_file(made); return Err(Stopped::Cancelled); }
        if worked && made.is_file() { return Ok(()); }
        let _ = std::fs::remove_file(made);
        let full = said.contains("No space left on device");
        Err(Stopped::Failed(Failure { reason: if full { "workerDisk" } else { "unplayable" }, needs: 0, message: said.lines().rev().take(5).collect::<Vec<_>>().join(" | ") }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_phones_hdr_video_is_read_and_made_1080p_in_standard_colour() {
        let answer = json!({ "streams": [
            { "codec_type": "video", "codec_name": "hevc", "width": 3840, "height": 2160, "color_transfer": "arib-std-b67" },
            { "codec_type": "audio", "codec_name": "aac" },
            { "codec_type": "video", "codec_name": "mjpeg", "width": 640, "height": 360, "disposition": { "attached_pic": 1 } }
        ], "format": { "duration": "62.5" } });
        let probe = Probe::read(&answer).expect("a picture");
        assert_eq!(probe, Probe { duration: 62.5, width: 3840, height: 2160, is_hdr: true, has_sound: true });
        assert_eq!(probe.target(), (1920, 1080));
        let arguments = Converter::arguments(&probe, Path::new("/work/source.mov"), Path::new("/work/video.mp4"), true).join(" ");
        assert!(arguments.contains("zscale=w=1920:h=1080") && arguments.contains("tonemap=tonemap=hable"), "{arguments}");
        let without = Converter::arguments(&probe, Path::new("/work/source.mov"), Path::new("/work/video.mp4"), false).join(" ");
        assert!(without.contains("out_color_matrix=bt709") && !without.contains("zscale"), "{without}");
        assert!(arguments.contains(STANDARD) && without.contains(STANDARD), "HDR's tags don't come along");
        assert!(arguments.contains("-c:v libx264") && arguments.contains("-c:a aac") && arguments.contains("-movflags +faststart"), "{arguments}");
        assert!(arguments.ends_with("/work/video.mp4"));
    }

    #[test]
    fn an_upright_or_small_video_keeps_its_shape_and_never_grows() {
        let probe = |width, height| Probe { duration: 10.0, width, height, is_hdr: false, has_sound: false };
        assert_eq!(probe(2160, 3840).target(), (1080, 1920));
        assert_eq!(probe(1280, 720).target(), (1280, 720));
        assert_eq!(probe(1281, 721).target(), (1282, 722), "even sides");
        let arguments = Converter::arguments(&probe(1280, 720), Path::new("a.mkv"), Path::new("b.mp4"), true).join(" ");
        assert!(arguments.contains("scale=1280:720:flags=lanczos,format=yuv420p") && !arguments.contains("tonemap") && !arguments.contains("setparams"), "{arguments}");
    }

    #[test]
    fn nothing_without_a_picture() {
        assert_eq!(Probe::read(&json!({ "streams": [{ "codec_type": "audio" }], "format": {} })), None);
        assert_eq!(Probe::read(&json!({ "error": "Invalid data" })), None);
    }
}
