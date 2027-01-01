//! Make loop (SPEC §19.2, M45): a clip turned into a new DXV file that loops without a jump, its end crossfaded into
//! its beginning. [`plan`] and [`target`] are pure; [`encode`] runs ffmpeg into a hidden temp file, [`finish`] checks
//! it and gives it its name. The original is never touched and no file is ever overwritten.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use super::tools::{self, Tools};

/// The tag a made loop gets, on top of the original's tags (Uli 2027-01-01).
pub const TAG: &str = "auto-loop";

/// What the loop of a clip will be.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Frames of the clip (N).
    pub frames_in: u64,
    /// Overlap in frames (D), 1 … N/2.
    pub overlap: u64,
    /// The overlap asked for didn't fit (or was less than a frame) and was limited.
    pub limited: bool,
    /// xfade `duration` and `offset`, seconds as decimals.
    pub duration: String,
    pub offset: String,
    /// N − D.
    pub frames_out: u64,
    pub seconds_out: f64,
    /// The overlap really used, in seconds.
    pub overlap_seconds: f64,
}

/// `frames` at `num/den` fps, `overlap` seconds asked for.
pub fn plan(frames: u64, num: u64, den: u64, overlap: f64) -> Result<Plan, String> {
    if num == 0 || den == 0 {
        return Err("unknown frame rate".into());
    }
    if frames < 2 {
        return Err("too short: a loop needs at least 2 frames".into());
    }
    let fps = num as f64 / den as f64;
    let asked = (overlap.max(0.0) * fps).round() as u64;
    let d = asked.clamp(1, frames / 2);
    let secs = |f: u64| f as f64 * den as f64 / num as f64;
    Ok(Plan {
        frames_in: frames,
        overlap: d,
        limited: d != asked,
        duration: format!("{:.6}", secs(d)),
        offset: format!("{:.6}", secs(frames - 2 * d)),
        frames_out: frames - d,
        seconds_out: secs(frames - d),
        overlap_seconds: secs(d),
    })
}

/// `7.48`, `8`, `7.5`: at most 2 decimals, no trailing zeros.
pub fn seconds_label(s: f64) -> String {
    let t = format!("{:.2}", s);
    t.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// `<stem>_loop_<seconds>_seconds.mov` in `dir`, or with `_2`, `_3`, … when the name is taken.
pub fn target(dir: &Path, stem: &str, seconds: f64, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let base = format!("{stem}_loop_{}_seconds", seconds_label(seconds));
    (1..)
        .map(|n| match n {
            1 => dir.join(format!("{base}.mov")),
            n => dir.join(format!("{base}_{n}.mov")),
        })
        .find(|p| !exists(p))
        .expect("a free name")
}

/// The hidden file ffmpeg writes to (a dot file: the scanner skips it).
pub fn temp_for(target: &Path) -> PathBuf {
    let name = target
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    target.with_file_name(format!(".{name}.part.mov"))
}

/// Deletes the temp file when dropped, unless [`TempFile::keep`] was called.
pub struct TempFile(Option<PathBuf>);

impl TempFile {
    pub fn new(path: PathBuf) -> Self {
        TempFile(Some(path))
    }
    pub fn path(&self) -> &Path {
        self.0.as_deref().expect("temp file")
    }
    pub fn keep(mut self) {
        self.0 = None;
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// The ffmpeg arguments after the program name.
pub fn args(input: &Path, output: &Path, p: &Plan) -> Vec<std::ffi::OsString> {
    let filter = format!(
        "[0:v]format=gbrp,split[a][b];[a]trim=start_frame={d},setpts=PTS-STARTPTS[m];\
         [b]trim=end_frame={d},setpts=PTS-STARTPTS[h];\
         [m][h]xfade=transition=fade:duration={dur}:offset={off},format=rgba[v]",
        d = p.overlap,
        dur = p.duration,
        off = p.offset
    );
    let mut a: Vec<std::ffi::OsString> = ["-hide_banner", "-v", "error", "-nostdin", "-n", "-i"]
        .iter()
        .map(Into::into)
        .collect();
    a.push(input.into());
    for s in ["-an", "-filter_complex"] {
        a.push(s.into());
    }
    a.push(filter.into());
    for s in [
        "-map",
        "[v]",
        "-c:v",
        "dxv",
        "-format",
        "dxt1",
        "-progress",
        "pipe:1",
        "-nostats",
    ] {
        a.push(s.into());
    }
    a.push(output.into());
    a
}

/// Runs ffmpeg; `progress` gets the frames written so far. Stops (and fails) when `cancel` is set.
pub fn encode(
    tools: &Tools,
    input: &Path,
    output: &Path,
    p: &Plan,
    cancel: &AtomicBool,
    progress: &AtomicU64,
) -> Result<(), String> {
    let mut cmd = Command::new(&tools.ffmpeg);
    cmd.args(args(input, output, p));
    tools::quiet(&mut cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot start ffmpeg: {e}"))?;
    let out = child.stdout.take();
    let err = child.stderr.take();
    std::thread::scope(|s| {
        s.spawn(|| {
            if let Some(out) = out {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if let Some(n) = line
                        .strip_prefix("frame=")
                        .and_then(|n| n.trim().parse().ok())
                    {
                        progress.store(n, Ordering::Relaxed);
                    }
                }
            }
        });
        let errors = s.spawn(|| {
            let mut t = String::new();
            if let Some(mut e) = err {
                let _ = std::io::Read::read_to_string(&mut e, &mut t);
            }
            t
        });
        let status = loop {
            if cancel.load(Ordering::SeqCst) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("cancelled".to_owned());
            }
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => return Err(e.to_string()),
            }
        };
        let text = errors.join().unwrap_or_default();
        if status.success() {
            Ok(())
        } else {
            let last = text
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("");
            Err(format!("ffmpeg failed ({status}): {}", last.trim()))
        }
    })
}

/// Checks the temp file (codec `dxv`, `want` frames) and gives it the name `target`, never over an existing file.
pub fn finish(tools: &Tools, temp: TempFile, target: &Path, want: u64) -> Result<(), String> {
    let f = tools::frames(tools, temp.path())?;
    if f.codec != "dxv" {
        return Err(format!("the new file is {}, not DXV", f.codec));
    }
    if f.frames != want {
        return Err(format!(
            "the new file has {} frames, {want} expected",
            f.frames
        ));
    }
    place(temp, target)
}

/// Links the file to its name (fails if the name exists), else renames it if the name is free.
fn place(temp: TempFile, target: &Path) -> Result<(), String> {
    match std::fs::hard_link(temp.path(), target) {
        Ok(()) => Ok(()), // the temp name is removed when `temp` drops
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(format!("{} exists already", target.display()))
        }
        Err(_) => {
            if target.exists() {
                return Err(format!("{} exists already", target.display()));
            }
            std::fs::rename(temp.path(), target)
                .map_err(|e| format!("{}: {e}", target.display()))?;
            temp.keep();
            Ok(())
        }
    }
}

/// The seam against a normal step: (difference last → first frame, difference first → second frame).
pub fn seam(tools: &Tools, file: &Path, f: &tools::Frames) -> Result<(f64, f64), String> {
    let first = tools::grey_frame(tools, file, 0, f.num, f.den)?;
    let second = tools::grey_frame(tools, file, 1.min(f.frames - 1), f.num, f.den)?;
    let last = tools::grey_frame(tools, file, f.frames - 1, f.num, f.den)?;
    Ok((
        tools::difference(&last, &first),
        tools::difference(&first, &second),
    ))
}

/// A seam no bigger than about a normal step: the clip probably loops already.
pub fn loops_already(seam: f64, step: f64) -> bool {
    seam <= (step * 2.0).max(step + 0.75)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_at_common_frame_rates() {
        // 10 s at 25 fps, 2.5 s: 62.5 frames round to 63.
        let p = plan(250, 25, 1, 2.5).unwrap();
        assert_eq!((p.overlap, p.frames_out, p.limited), (63, 187, false));
        assert_eq!(
            (p.duration.as_str(), p.offset.as_str()),
            ("2.520000", "4.960000")
        );
        assert!((p.seconds_out - 7.48).abs() < 1e-9);
        let p = plan(240, 24, 1, 2.5).unwrap();
        assert_eq!(
            (p.overlap, p.frames_out, p.offset.as_str()),
            (60, 180, "5.000000")
        );
        let p = plan(300, 30, 1, 2.5).unwrap();
        assert_eq!(
            (p.overlap, p.duration.as_str(), p.offset.as_str()),
            (75, "2.500000", "5.000000")
        );
        // 29.97: 2.5 s = 74.925 frames → 75; 75 × 1001 / 30000 s.
        let p = plan(300, 30000, 1001, 2.5).unwrap();
        assert_eq!(
            (p.overlap, p.duration.as_str(), p.offset.as_str()),
            (75, "2.502500", "5.005000")
        );
        let p = plan(600, 60000, 1001, 1.0).unwrap();
        assert_eq!((p.overlap, p.frames_out), (60, 540));
    }

    #[test]
    fn overlap_is_limited_to_half_the_clip_and_at_least_a_frame() {
        let p = plan(50, 25, 1, 2.5).unwrap();
        assert_eq!(
            (p.overlap, p.frames_out, p.limited, p.offset.as_str()),
            (25, 25, true, "0.000000")
        );
        let p = plan(51, 25, 1, 9.0).unwrap();
        assert_eq!((p.overlap, p.frames_out), (25, 26));
        let p = plan(100, 25, 1, 0.0).unwrap();
        assert_eq!((p.overlap, p.limited), (1, true));
        let p = plan(2, 25, 1, 1.0).unwrap();
        assert_eq!((p.overlap, p.frames_out), (1, 1));
        assert!(plan(1, 25, 1, 1.0).is_err());
        assert!(plan(100, 0, 1, 1.0).is_err());
    }

    #[test]
    fn names_carry_the_length_and_never_take_an_existing_one() {
        assert_eq!(seconds_label(7.48), "7.48");
        assert_eq!(seconds_label(7.5), "7.5");
        assert_eq!(seconds_label(8.0), "8");
        assert_eq!(seconds_label(7.4833), "7.48");
        let dir = Path::new("D:/v");
        let free = target(dir, "Tunnel Blue", 7.48, |_| false);
        assert_eq!(free, dir.join("Tunnel Blue_loop_7.48_seconds.mov"));
        let taken = [
            dir.join("a_loop_8_seconds.mov"),
            dir.join("a_loop_8_seconds_2.mov"),
        ];
        assert_eq!(
            target(dir, "a", 8.0, |p| taken.iter().any(|t| t == p)),
            dir.join("a_loop_8_seconds_3.mov")
        );
        assert_eq!(
            temp_for(&free),
            dir.join(".Tunnel Blue_loop_7.48_seconds.part.mov")
        );
    }

    #[test]
    fn the_temp_file_goes_unless_kept_and_nothing_is_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let t = dir.path().join(".x.part.mov");
        std::fs::write(&t, b"x").unwrap();
        drop(TempFile::new(t.clone())); // failure or cancel
        assert!(!t.exists());
        std::fs::write(&t, b"new").unwrap();
        let target = dir.path().join("x.mov");
        std::fs::write(&target, b"old").unwrap();
        assert!(place(TempFile::new(t.clone()), &target).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"old");
        assert!(!t.exists(), "temp file gone after the failure");
        std::fs::write(&t, b"new").unwrap();
        let free = dir.path().join("y.mov");
        place(TempFile::new(t.clone()), &free).unwrap();
        assert_eq!(std::fs::read(&free).unwrap(), b"new");
        assert!(!t.exists());
    }

    #[test]
    fn filter_uses_decimals_and_arguments_are_a_list() {
        let p = plan(300, 30, 1, 2.5).unwrap();
        let a = args(
            Path::new("C:/a b/ü'x.mov"),
            Path::new("C:/a b/.o.part.mov"),
            &p,
        );
        let s: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
        assert!(s.contains(&"C:/a b/ü'x.mov".to_owned()));
        let f = s.iter().find(|x| x.contains("xfade")).unwrap();
        assert!(
            f.contains("trim=start_frame=75") && f.contains("duration=2.500000:offset=5.000000")
        );
        assert!(!f.contains('/'), "no fractions: {f}");
    }

    /// A moving test clip, made into a loop by the real ffmpeg (skipped without it).
    #[test]
    fn makes_a_dxv_loop_with_a_seam_like_a_normal_step() {
        let Ok(t) = tools::find(None) else {
            eprintln!("no ffmpeg: skipped");
            return;
        };
        if !tools::has_dxv_encoder(&t) {
            eprintln!("ffmpeg without DXV: skipped");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        for (rate, secs, overlap) in [
            ("25", "4", 1.0),
            ("30000/1001", "3", 1.0),
            ("60000/1001", "1", 9.0),
        ] {
            let src = dir
                .path()
                .join(format!("sr c ü {}.mov", rate.replace('/', "_")));
            // A box sliding right over a gradient: every step moves it the same way.
            let mut cmd = Command::new(&t.ffmpeg);
            cmd.args(["-hide_banner", "-v", "error", "-f", "lavfi", "-i"])
                .arg(format!("gradients=s=160x90:r={rate}:d={secs}:speed=0.02,drawbox=x='mod(t*75,140)':y=30:w=20:h=30:c=white:t=fill"))
                .args(["-pix_fmt", "rgba", "-c:v", "dxv", "-format", "dxt1", "-y"])
                .arg(&src);
            assert!(cmd.status().unwrap().success(), "test clip at {rate}");
            let f = tools::frames(&t, &src).unwrap();
            assert!(!f.variable, "{rate}: {f:?}");
            let p = plan(f.frames, f.num, f.den, overlap).unwrap();
            assert_eq!(
                p.limited,
                overlap > 2.0,
                "{rate}: D = N/2 when asked for more"
            );
            let target = target(dir.path(), "src", p.seconds_out, |x| x.exists());
            let temp = TempFile::new(temp_for(&target));
            let (cancel, progress) = (AtomicBool::new(false), AtomicU64::new(0));
            encode(&t, &src, temp.path(), &p, &cancel, &progress).unwrap();
            finish(&t, temp, &target, p.frames_out).unwrap();
            assert!(!temp_for(&target).exists());
            let out = tools::frames(&t, &target).unwrap();
            assert_eq!(
                (out.codec.as_str(), out.frames),
                ("dxv", f.frames - p.overlap),
                "{rate}"
            );
            let g = |file: &Path, k: u64| tools::grey_frame(&t, file, k, f.num, f.den).unwrap();
            let first = g(&target, 0);
            let last = g(&target, out.frames - 1);
            let d = p.overlap;
            assert!(
                tools::difference(&first, &g(&src, d)) < 4.0,
                "{rate}: starts at source frame D"
            );
            assert!(
                tools::difference(&last, &g(&src, d - 1)) < 4.0,
                "{rate}: ends at source frame D-1"
            );
            let step = tools::difference(&g(&target, 1), &g(&target, 2));
            let seam = tools::difference(&last, &first);
            assert!(
                loops_already(seam, step),
                "{rate}: seam {seam:.2} vs step {step:.2}"
            );
            // The source itself jumps (the box wraps around): no hint for it.
            let (s_seam, s_step) = super::seam(&t, &src, &f).unwrap();
            assert!(
                !loops_already(s_seam, s_step),
                "{rate}: source seam {s_seam:.2} vs {s_step:.2}"
            );
        }
        // Cancel stops ffmpeg and leaves no file.
        let src = dir.path().join("sr c ü 25.mov");
        let f = tools::frames(&t, &src).unwrap();
        let p = plan(f.frames, f.num, f.den, 1.0).unwrap();
        let out = dir.path().join("cancelled.mov");
        let temp = TempFile::new(temp_for(&out));
        let cancel = AtomicBool::new(true);
        assert!(encode(&t, &src, temp.path(), &p, &cancel, &AtomicU64::new(0)).is_err());
        let tp = temp.path().to_owned();
        drop(temp);
        assert!(!tp.exists() && !out.exists());
    }

    #[test]
    fn seams_like_a_normal_step_loop_already() {
        assert!(loops_already(4.0, 2.5));
        assert!(loops_already(9.0, 5.0));
        assert!(loops_already(0.6, 0.1), "compression noise on a still clip");
        assert!(!loops_already(40.0, 3.0));
        assert!(!loops_already(1.32, 0.15), "a small object jumping");
    }
}
