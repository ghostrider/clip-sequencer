//! ffmpeg and ffprobe for the Video Library (SPEC §19): finding them, probing a clip, its screenshots, and the
//! fingerprint that finds a moved file again. Child processes run without a window, at below-normal priority, with
//! a time limit.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

/// Longest a probe or one screenshot may take.
const TIMEOUT: Duration = Duration::from_secs(60);
/// Bytes read at each end of a file for its fingerprint.
const FINGERPRINT_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

/// ffmpeg and ffprobe: `configured` (the file, or its folder) or else `ffmpeg.exe` on `PATH` or in WinGet's links.
pub fn find(configured: Option<&Path>) -> Result<Tools, String> {
    let exe = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let pair = |dir: &Path| {
        let t = Tools {
            ffmpeg: dir.join(exe("ffmpeg")),
            ffprobe: dir.join(exe("ffprobe")),
        };
        (t.ffmpeg.is_file() && t.ffprobe.is_file()).then_some(t)
    };
    if let Some(p) = configured {
        let dir = if p.is_dir() { Some(p) } else { p.parent() };
        return dir.and_then(pair).ok_or_else(|| {
            format!(
                "ffmpeg and ffprobe not found at {} (give the ffmpeg file or its folder)",
                p.display()
            )
        });
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(
            PathBuf::from(local)
                .join("Microsoft")
                .join("WinGet")
                .join("Links"),
        );
    }
    dirs.iter().find_map(|d| pair(d)).ok_or_else(|| {
        "ffmpeg not found: install it (winget install Gyan.FFmpeg) or set its path".to_owned()
    })
}

/// What ffprobe says about a clip's first video stream.
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: Option<f64>,
    /// For people: `DXV3`, `HAP Q`, `H.264`, …
    pub codec: String,
    /// The pixel format has an alpha channel (DXV always says so: see [`transparent`]).
    pub alpha: bool,
}

pub fn probe(tools: &Tools, file: &Path) -> Result<Probe, String> {
    let mut cmd = Command::new(&tools.ffprobe);
    cmd.args(["-v", "error", "-select_streams", "v:0", "-show_entries"])
        .arg("stream=codec_name,codec_tag_string,width,height,avg_frame_rate,r_frame_rate,pix_fmt,duration:format=duration")
        .args(["-of", "json"])
        .arg(file);
    let out = run(cmd, true)?;
    parse_probe(&out)
}

fn parse_probe(json: &[u8]) -> Result<Probe, String> {
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|e| format!("ffprobe: {e}"))?;
    let s = v["streams"]
        .get(0)
        .ok_or_else(|| "no video stream".to_owned())?;
    let num = |x: &serde_json::Value| -> Option<f64> {
        x.as_str()
            .and_then(|t| t.parse().ok())
            .or_else(|| x.as_f64())
    };
    let duration = num(&s["duration"])
        .or_else(|| num(&v["format"]["duration"]))
        .filter(|d| *d > 0.0)
        .ok_or_else(|| "unknown length".to_owned())?;
    let rate = |x: &serde_json::Value| -> Option<f64> {
        let (n, d) = x.as_str()?.split_once('/')?;
        let (n, d): (f64, f64) = (n.parse().ok()?, d.parse().ok()?);
        (n > 0.0 && d > 0.0).then_some(n / d)
    };
    let fps = rate(&s["avg_frame_rate"]).or_else(|| rate(&s["r_frame_rate"]));
    let str_of = |k: &str| s[k].as_str().unwrap_or("").to_owned();
    let pix = str_of("pix_fmt");
    Ok(Probe {
        duration,
        width: s["width"].as_u64().unwrap_or(0) as u32,
        height: s["height"].as_u64().unwrap_or(0) as u32,
        fps: fps.map(|f| (f * 1000.0).round() / 1000.0),
        codec: codec_label(&str_of("codec_name"), &str_of("codec_tag_string")),
        alpha: has_alpha(&pix),
    })
}

/// A codec's name as VJs know it.
pub fn codec_label(name: &str, tag: &str) -> String {
    match (name, tag) {
        ("dxv", "DXD3") | ("dxv", "DXY3") | ("dxv", "DXA3") => "DXV3".into(),
        ("dxv", _) => "DXV".into(),
        ("hap", "Hap5") => "HAP Alpha".into(),
        ("hap", "HapY") => "HAP Q".into(),
        ("hap", "HapM") => "HAP Q Alpha".into(),
        ("hap", "HapA") => "HAP Alpha only".into(),
        ("hap", _) => "HAP".into(),
        ("h264", _) => "H.264".into(),
        ("hevc", _) => "H.265".into(),
        ("prores", _) => "ProRes".into(),
        ("mjpeg", _) => "Motion JPEG".into(),
        ("png", _) => "PNG".into(),
        ("qtrle", _) => "Animation".into(),
        ("", _) => "?".into(),
        (n, _) => n.to_uppercase(),
    }
}

fn has_alpha(pix_fmt: &str) -> bool {
    [
        "yuva", "rgba", "bgra", "argb", "abgr", "gbrap", "ya8", "ya16",
    ]
    .iter()
    .any(|p| pix_fmt.starts_with(p))
}

/// Whether the frame at `at` has transparent pixels: decoded small, as RGBA. (ffmpeg's DXV decoder gives every
/// DXV clip an alpha channel, opaque or not.)
pub fn transparent(tools: &Tools, file: &Path, at: f64) -> Result<bool, String> {
    let mut cmd = Command::new(&tools.ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-ss"])
        .arg(format!("{at:.3}"))
        .arg("-i")
        .arg(file)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=64:-2",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-",
        ]);
    let px = run(cmd, true)?;
    Ok(px.as_chunks::<4>().0.iter().any(|p| p[3] < 250))
}

/// Writes one screenshot `width` px wide, at `at` seconds, as JPEG. Clips with alpha are shown over black.
pub fn screenshot(
    tools: &Tools,
    file: &Path,
    at: f64,
    width: u32,
    alpha: bool,
    out: &Path,
) -> Result<(), String> {
    let tmp = out.with_extension("tmp.jpg");
    let mut filter = format!("scale={width}:-2");
    if alpha {
        filter += ",premultiply=inplace=1";
    }
    let mut cmd = Command::new(&tools.ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-ss"])
        .arg(format!("{at:.3}"))
        .arg("-i")
        .arg(file)
        .args(["-frames:v", "1", "-vf"])
        .arg(filter)
        .args(["-q:v", "4", "-y"])
        .arg(&tmp);
    run(cmd, false)?;
    if !tmp.is_file() {
        return Err(format!("ffmpeg wrote no frame at {at:.2} s"));
    }
    std::fs::rename(&tmp, out).map_err(|e| format!("{}: {e}", out.display()))
}

/// SHA-256 of the size, the first and the last 64 KB.
pub fn fingerprint(file: &Path) -> std::io::Result<String> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(file)?;
    let size = f.metadata()?.len();
    let mut h = Sha256::new();
    h.update(size.to_le_bytes());
    let mut buf = vec![0u8; FINGERPRINT_BYTES as usize];
    let n = read_full(&mut f, &mut buf)?;
    h.update(&buf[..n]);
    if size > FINGERPRINT_BYTES {
        f.seek(SeekFrom::Start(
            size.saturating_sub(FINGERPRINT_BYTES)
                .max(FINGERPRINT_BYTES),
        ))?;
        let n = read_full(&mut f, &mut buf)?;
        h.update(&buf[..n]);
    }
    let digest = h.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

fn read_full(f: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// Runs `cmd` (no window, below-normal priority, at most TIMEOUT); its stdout when `stdout`. Errors carry
/// the last line ffmpeg wrote.
fn run(mut cmd: Command, stdout: bool) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    cmd.stdin(Stdio::null())
        .stdout(if stdout {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot start ffmpeg: {e}"))?;
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut v = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut v);
            }
            v
        })
    };
    let out = reader(child.stdout.take().map(|p| Box::new(p) as _));
    let err = reader(child.stderr.take().map(|p| Box::new(p) as _));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("ffmpeg took longer than {} s", TIMEOUT.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    if status.success() {
        Ok(out)
    } else {
        let text = String::from_utf8_lossy(&err);
        let last = text
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        Err(format!("ffmpeg failed ({status}): {}", last.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_output_of_a_dxv3_clip() {
        let json = br#"{"programs":[],"streams":[{"codec_name":"dxv","codec_tag_string":"DXD3","width":1280,
            "height":720,"pix_fmt":"yuv420p","r_frame_rate":"30000/1001","avg_frame_rate":"30000/1001",
            "duration":"8.008000"}],"format":{"duration":"8.008000"}}"#;
        let p = parse_probe(json).unwrap();
        assert_eq!(p.codec, "DXV3");
        assert_eq!((p.width, p.height), (1280, 720));
        assert_eq!(p.fps, Some(29.97));
        assert!(!p.alpha);
        assert!((p.duration - 8.008).abs() < 1e-9);
        let alpha = br#"{"streams":[{"codec_name":"hap","codec_tag_string":"Hap5","width":1920,"height":1080,
            "pix_fmt":"rgba","avg_frame_rate":"0/0","r_frame_rate":"25/1"}],"format":{"duration":"4.0"}}"#;
        let p = parse_probe(alpha).unwrap();
        assert_eq!(
            (p.codec.as_str(), p.alpha, p.fps),
            ("HAP Alpha", true, Some(25.0))
        );
        assert!(parse_probe(br#"{"streams":[],"format":{}}"#).is_err());
    }

    #[test]
    fn fingerprint_changes_with_content_not_name() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.mov");
        let b = dir.path().join("b.mov");
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&a, &data).unwrap();
        std::fs::write(&b, &data).unwrap();
        assert_eq!(fingerprint(&a).unwrap(), fingerprint(&b).unwrap());
        let mut c = data.clone();
        *c.last_mut().unwrap() ^= 1;
        std::fs::write(&b, &c).unwrap();
        assert_ne!(fingerprint(&a).unwrap(), fingerprint(&b).unwrap());
    }
}
