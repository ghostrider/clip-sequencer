//! Video Library (SPEC §19, M35/M36): the user's video clips in library folders, scanned recursively, with
//! screenshots (ffmpeg; how many: Preferences) and tags. Everything here runs on its own threads; nothing touches the engine.
//!
//! - [`VideoLibrary::scan`]: walks the folders, compares with the store (new, changed, moved, missing), then
//!   probes and screenshots the clips that need it with [`WORKERS`] workers.
//! - Changes bump a watch channel; worker progress at most every [`NOTIFY`], so the UIs aren't flooded.
//!   `rev` changes when the clip list does (the UI then fetches `GET /api/vlib/clips` again).

mod db;
pub mod looper;
pub mod name_tags;
pub mod tags;
mod tools;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use tokio::sync::watch;

pub use db::ClipView;
use db::{THUMBS_DONE, THUMBS_FAILED, THUMBS_PENDING, WAITING};
pub use tools::Tools;

/// Clips processed at the same time.
pub const WORKERS: usize = 3;
/// Worker progress reaches the UIs at most this often.
const NOTIFY: Duration = Duration::from_millis(400);
/// Screenshot widths: the grid, the inspector.
pub const THUMB_W: u32 = 480;
pub const LARGE_W: u32 = 960;
/// Screenshots per clip, spread evenly over its length (3: at ¼, ½ and ¾), unless set in the Preferences.
pub const DEFAULT_SHOTS: u32 = 3;
pub const MAX_SHOTS: u32 = 12;
/// Frames looked at to see whether a clip really has transparent pixels.
const ALPHA_CHECKS: u32 = 3;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct VlibView {
    pub folders: Vec<FolderView>,
    pub scan: ScanView,
    pub ffmpeg: FfmpegView,
    /// Changes when the clip list does.
    pub rev: u64,
    pub clips: usize,
    pub missing: usize,
    pub failed: usize,
    pub pending: usize,
    /// Screenshots per clip (Preferences); a clip has its own number until its new ones are made.
    pub shots: u32,
    /// Make loop (SPEC §19.2): the job that runs or ran last.
    pub looping: LoopView,
    /// The store could not be opened.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FolderView {
    pub id: i64,
    pub path: String,
    pub clips: usize,
    /// The folder exists (an unplugged drive: false; its clips are left as they were).
    pub found: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ScanView {
    pub running: bool,
    /// `idle`, `walk` (looking for files), `thumbs` (probe + screenshots), `stopping`.
    pub phase: &'static str,
    pub done: usize,
    pub total: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    /// How the last scan went, for people.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FfmpegView {
    /// The ffmpeg in use.
    pub path: Option<String>,
    /// Set by hand (`None`: looked for on PATH).
    pub configured: Option<String>,
    pub error: Option<String>,
}

pub struct VideoLibrary {
    data_dir: PathBuf,
    thumbs: PathBuf,
    db: Option<Mutex<Connection>>,
    open_error: Option<String>,
    changed: watch::Sender<u64>,
    rev: AtomicU64,
    dirty: AtomicBool,
    running: AtomicBool,
    /// A scan was asked for while one ran (a folder added): run again when it ends.
    again: AtomicBool,
    cancel: AtomicBool,
    scan: Mutex<ScanView>,
    tools: Mutex<(Option<PathBuf>, Result<Tools, String>)>,
    /// Screenshots per clip wanted.
    shots: AtomicU32,
    /// One 960 px screenshot at a time.
    large: Mutex<()>,
    /// Make loop: the job's state, its cancel flag, frames written by ffmpeg.
    looping: Mutex<LoopView>,
    loop_cancel: AtomicBool,
    loop_frames: AtomicU64,
}

/// The Make loop job (SPEC §19.2).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LoopView {
    pub running: bool,
    /// Clips finished (made, failed or skipped) and all.
    pub done: usize,
    pub total: usize,
    /// The clip being made: its name, frames written and to write.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    pub frames: u64,
    pub frames_total: u64,
    pub results: Vec<LoopResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LoopResult {
    /// The original clip.
    pub id: i64,
    pub name: String,
    /// The new clip, once made.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What the Make loop dialog needs to know of a clip (`GET /api/vlib/loop-check`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LoopCheck {
    pub id: i64,
    pub name: String,
    pub frames: u64,
    pub num: u64,
    pub den: u64,
    pub audio: bool,
    /// Real transparency found when it was indexed: DXT1 would lose it.
    pub alpha: bool,
    pub variable: bool,
    /// Last frame against the first: no bigger than a normal step.
    pub loops_already: bool,
    /// Mean grey difference last → first frame, and first → second (0–255).
    pub seam: f64,
    pub step: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A tag the names suggest, as the UI gets it (`GET /api/vlib/name-tags`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NameTagView {
    pub tag: String,
    pub kind: name_tags::Kind,
    pub clips: usize,
    pub chosen: bool,
    /// Not reviewed yet: `chosen` is the default.
    pub new: bool,
}

/// Before the user chose: artists, sources and packs on, words from [`name_tags::WORD_MIN_CLIPS`] clips on.
fn default_choice(s: &name_tags::Suggestion) -> bool {
    s.kind != name_tags::Kind::Word || s.clips >= name_tags::WORD_MIN_CLIPS
}

/// Analyses the names again and stores the chosen tags (inside the caller's transaction).
fn put_name_tags(c: &Connection) -> rusqlite::Result<usize> {
    let names = db::names(c)?;
    let a = name_tags::analyse(names.iter().map(|(id, d, n)| (*id, d.as_str(), n.as_str())));
    db::put_name_tags(c, &a.per_clip, &db::name_choices(c)?)
}

/// A file found by the walk.
struct Found {
    path: String,
    root: i64,
    dir: String,
    name: String,
    size: i64,
    mtime: i64,
}

impl VideoLibrary {
    /// Opens `<data-dir>/video-library/` and starts a scan if there are library folders.
    pub fn open(data_dir: &Path) -> Arc<VideoLibrary> {
        let dir = std::path::absolute(data_dir.join("video-library"))
            .unwrap_or_else(|_| data_dir.join("video-library"));
        let thumbs = dir.join("thumbs");
        let opened = std::fs::create_dir_all(&thumbs)
            .map_err(|e| e.to_string())
            .and_then(|_| db::open(&dir.join("library.db")).map_err(|e| e.to_string()));
        let (db, open_error) = match opened {
            Ok(c) => (Some(Mutex::new(c)), None),
            Err(e) => {
                log::error!("video library {}: {e}", dir.display());
                (
                    None,
                    Some(format!("The video library can't be opened: {e}")),
                )
            }
        };
        let settings = crate::settings::Settings::load(data_dir);
        let shots = settings
            .vlib_shots
            .unwrap_or(DEFAULT_SHOTS)
            .clamp(1, MAX_SHOTS);
        let configured = settings.ffmpeg_path;
        let found = tools::find(configured.as_deref());
        let lib = Arc::new(VideoLibrary {
            data_dir: data_dir.to_owned(),
            thumbs,
            db,
            open_error,
            changed: watch::channel(0).0,
            rev: AtomicU64::new(1),
            dirty: AtomicBool::new(false),
            running: AtomicBool::new(false),
            again: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            scan: Mutex::new(ScanView {
                phase: "idle",
                ..Default::default()
            }),
            tools: Mutex::new((configured, found)),
            shots: AtomicU32::new(shots),
            large: Mutex::new(()),
            looping: Mutex::new(LoopView::default()),
            loop_cancel: AtomicBool::new(false),
            loop_frames: AtomicU64::new(0),
        });
        let weak = Arc::downgrade(&lib);
        std::thread::Builder::new()
            .name("vlib-notify".into())
            .spawn(move || notifier(weak))
            .ok();
        let n = lib.view().clips;
        log::info!("video library {}: {n} clips", dir.display());
        if !lib.view().folders.is_empty() {
            lib.scan();
        }
        lib
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// Something the UIs show changed; `list`: the clip list too. Sent at once.
    fn bump(&self, list: bool) {
        if list {
            self.rev.fetch_add(1, Ordering::SeqCst);
        }
        self.changed.send_modify(|r| *r += 1);
    }

    /// Like `bump`, but sent by the notifier (worker progress).
    fn touch(&self, list: bool) {
        if list {
            self.rev.fetch_add(1, Ordering::SeqCst);
        }
        self.dirty.store(true, Ordering::SeqCst);
    }

    fn with_db<T>(
        &self,
        f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> Result<T, String> {
        let db = self
            .db
            .as_ref()
            .ok_or_else(|| self.open_error.clone().unwrap_or_default())?;
        let mut c = db.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut c).map_err(|e| {
            log::warn!("video library: {e}");
            format!("Video library: {e}")
        })
    }

    pub fn view(&self) -> VlibView {
        let shots = self.shots.load(Ordering::SeqCst);
        let counts = self.with_db(|c| {
            let roots = db::roots(c)?;
            let mut per_root: HashMap<i64, usize> = HashMap::new();
            let mut s =
                c.prepare("SELECT root, COUNT(*) FROM clips WHERE missing = 0 GROUP BY root")?;
            for r in s.query_map([], |r| {
                Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, i64>(1)?))
            })? {
                if let (Some(root), n) = r? {
                    per_root.insert(root, n as usize);
                }
            }
            let count = |q: &str| -> rusqlite::Result<usize> {
                c.query_row(q, [], |r| r.get::<_, i64>(0))
                    .map(|n| n as usize)
            };
            Ok((
                roots,
                per_root,
                count("SELECT COUNT(*) FROM clips WHERE missing = 0")?,
                count("SELECT COUNT(*) FROM clips WHERE missing = 1")?,
                count("SELECT COUNT(*) FROM clips WHERE missing = 0 AND thumbs = 2")?,
                c.query_row(
                    &format!("SELECT COUNT(*) FROM clips WHERE {WAITING}"),
                    [shots],
                    |r| r.get::<_, i64>(0),
                )? as usize,
            ))
        });
        let (configured, tools) = self.tools.lock().unwrap().clone();
        let ffmpeg = FfmpegView {
            path: tools.as_ref().ok().map(|t| t.ffmpeg.display().to_string()),
            configured: configured.map(|p| p.display().to_string()),
            error: tools.err(),
        };
        let mut looping = self.looping.lock().unwrap().clone();
        if looping.running {
            looping.frames = self.loop_frames.load(Ordering::Relaxed);
        }
        let mut v = VlibView {
            looping,
            scan: self.scan.lock().unwrap().clone(),
            ffmpeg,
            rev: self.rev.load(Ordering::SeqCst),
            error: self.open_error.clone(),
            shots,
            ..Default::default()
        };
        if let Ok((roots, per_root, clips, missing, failed, pending)) = counts {
            v.folders = roots
                .into_iter()
                .map(|r| FolderView {
                    clips: per_root.get(&r.id).copied().unwrap_or(0),
                    found: Path::new(&r.path).is_dir(),
                    id: r.id,
                    path: r.path,
                })
                .collect();
            (v.clips, v.missing, v.failed, v.pending) = (clips, missing, failed, pending);
        }
        v
    }

    pub fn clips(&self) -> Result<Vec<ClipView>, String> {
        self.with_db(|c| db::clips(c))
    }

    // ---- Folders ----

    /// Adds a library folder and scans it.
    pub fn add_folder(self: &Arc<Self>, raw: &str) -> Result<String, String> {
        let path = clean_path(raw);
        let p = Path::new(&path);
        if !p.is_absolute() {
            return Err(format!("{path} is not a full path (like D:\\Videos)."));
        }
        if !p.is_dir() {
            return Err(format!("{path} is not a folder."));
        }
        let roots = self.with_db(|c| db::roots(c))?;
        for r in &roots {
            if same_or_inside(p, Path::new(&r.path)) {
                return Err(format!(
                    "{path} is already in the library folder {}.",
                    r.path
                ));
            }
            if same_or_inside(Path::new(&r.path), p) {
                return Err(format!(
                    "{path} contains the library folder {}: remove that one first.",
                    r.path
                ));
            }
        }
        self.with_db(|c| c.execute("INSERT INTO roots (path) VALUES (?1)", [&path]))?;
        log::info!("video library: folder {path} added");
        self.bump(true);
        self.scan();
        Ok(path)
    }

    /// Removes a library folder: its clips are marked missing (adding it again restores them with their tags).
    pub fn remove_folder(&self, id: i64) -> Result<(), String> {
        self.with_db(|c| {
            let tx = c.transaction()?;
            tx.execute(
                "UPDATE clips SET missing = 1, root = NULL WHERE root = ?1",
                [id],
            )?;
            tx.execute("DELETE FROM roots WHERE id = ?1", [id])?;
            tx.commit()
        })?;
        self.bump(true);
        Ok(())
    }

    /// Deletes the missing clips, their tags and screenshots. Returns how many.
    pub fn purge_missing(&self) -> Result<usize, String> {
        let ids: Vec<i64> = self.with_db(|c| {
            let ids: Vec<i64> = c
                .prepare("SELECT id FROM clips WHERE missing = 1")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            c.execute("DELETE FROM clips WHERE missing = 1", [])?;
            Ok(ids)
        })?;
        for id in &ids {
            let _ = std::fs::remove_dir_all(self.thumbs.join(id.to_string()));
        }
        self.bump(true);
        Ok(ids.len())
    }

    // ---- ffmpeg ----

    /// Sets the ffmpeg to use (`None`: look for it on PATH) and starts the waiting clips if it is found.
    pub fn set_ffmpeg(self: &Arc<Self>, raw: Option<&str>) -> Result<(), String> {
        let path = raw
            .map(clean_path)
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
        crate::settings::Settings::update::<std::io::Error>(&self.data_dir, |s| {
            s.ffmpeg_path = path.clone();
            Ok(())
        })
        .map_err(|e| e.to_string())?;
        let found = tools::find(path.as_deref());
        let ok = found.is_ok();
        *self.tools.lock().unwrap() = (path, found);
        self.bump(false);
        if ok {
            self.scan();
        }
        Ok(())
    }

    fn refresh_tools(&self) -> Result<Tools, String> {
        let mut t = self.tools.lock().unwrap();
        if t.1.is_err() {
            t.1 = tools::find(t.0.as_deref());
        }
        t.1.clone()
    }

    // ---- Scan ----

    /// Starts a scan; while one runs, another follows it.
    pub fn scan(self: &Arc<Self>) {
        if self.db.is_none() {
            return;
        }
        if self.running.swap(true, Ordering::SeqCst) {
            self.again.store(true, Ordering::SeqCst);
            return;
        }
        self.cancel.store(false, Ordering::SeqCst);
        let lib = self.clone();
        let started = std::thread::Builder::new()
            .name("vlib-scan".into())
            .spawn(move || {
                loop {
                    lib.run_scan();
                    if lib.cancel.load(Ordering::SeqCst) || !lib.again.swap(false, Ordering::SeqCst)
                    {
                        break;
                    }
                }
                lib.again.store(false, Ordering::SeqCst);
                lib.running.store(false, Ordering::SeqCst);
                lib.scan.lock().unwrap().running = false;
                lib.bump(true);
            });
        if let Err(e) = started {
            log::error!("video library: cannot start the scan: {e}");
            self.running.store(false, Ordering::SeqCst);
        }
    }

    /// Stops the scan after the clips being worked on.
    pub fn stop(&self) {
        if self.running.load(Ordering::SeqCst) {
            self.cancel.store(true, Ordering::SeqCst);
            self.scan.lock().unwrap().phase = "stopping";
            self.bump(false);
        }
    }

    /// Tries the failed clips again.
    pub fn retry_failed(self: &Arc<Self>) -> Result<(), String> {
        self.with_db(|c| {
            c.execute(
                "UPDATE clips SET thumbs = ?1, error = NULL WHERE thumbs = ?2 AND missing = 0",
                [THUMBS_PENDING, THUMBS_FAILED],
            )
        })?;
        self.bump(true);
        self.scan();
        Ok(())
    }

    /// Sets how many screenshots each clip gets (Preferences) and makes them. Clips keep the ones they have until
    /// theirs are ready.
    pub fn set_shots(self: &Arc<Self>, n: u32) -> Result<(), String> {
        if !(1..=MAX_SHOTS).contains(&n) {
            return Err(format!(
                "Video Library: 1 to {MAX_SHOTS} screenshots per clip"
            ));
        }
        crate::settings::Settings::update::<std::io::Error>(&self.data_dir, |s| {
            s.vlib_shots = (n != DEFAULT_SHOTS).then_some(n);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
        if self.shots.swap(n, Ordering::SeqCst) != n {
            self.bump(false);
            self.scan();
        }
        Ok(())
    }

    /// Reads every clip again and makes its screenshots anew (failed ones too); tags, status, rating and notes stay.
    /// Returns how many clips.
    pub fn reindex(self: &Arc<Self>) -> Result<usize, String> {
        let n = self.mark_all()?;
        self.bump(true);
        self.scan();
        Ok(n)
    }

    fn mark_all(&self) -> Result<usize, String> {
        self.with_db(|c| {
            c.execute(
                "UPDATE clips SET redo = 1, error = NULL,
                 thumbs = CASE thumbs WHEN ?2 THEN ?1 ELSE thumbs END WHERE missing = 0",
                [THUMBS_PENDING, THUMBS_FAILED],
            )
        })
    }

    /// The clips to work on: new ones first. Clips that already have screenshots wait while their file can't be
    /// reached (an unplugged drive), instead of failing.
    fn waiting(&self) -> Vec<(i64, String)> {
        let shots = self.shots.load(Ordering::SeqCst);
        let rows: Vec<(i64, String, i64)> = self
            .with_db(|c| {
                c.prepare(&format!(
                    "SELECT id, path, thumbs FROM clips WHERE {WAITING}
                     ORDER BY thumbs, dir COLLATE NOCASE, name COLLATE NOCASE"
                ))?
                .query_map([shots], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect()
            })
            .unwrap_or_default();
        rows.into_iter()
            .filter(|(_, path, thumbs)| *thumbs != THUMBS_DONE || Path::new(path).is_file())
            .map(|(id, path, _)| (id, path))
            .collect()
    }

    fn set_scan(&self, f: impl FnOnce(&mut ScanView)) {
        f(&mut self.scan.lock().unwrap());
    }

    fn run_scan(&self) {
        self.run_scan_inner();
        if !self.cancel.load(Ordering::SeqCst) {
            self.refresh_name_tags();
        }
    }

    fn run_scan_inner(&self) {
        let started = Instant::now();
        self.set_scan(|s| {
            *s = ScanView {
                running: true,
                phase: "walk",
                last: s.last.take(),
                ..Default::default()
            }
        });
        self.bump(false);
        let walk = self.walk();
        let walk_msg = match &walk {
            Ok(w) => w.clone(),
            Err(e) => {
                log::warn!("video library scan: {e}");
                e.clone()
            }
        };
        self.bump(true);
        let pending = self.waiting();
        let mut summary = walk_msg;
        if !pending.is_empty() && !self.cancel.load(Ordering::SeqCst) {
            match self.refresh_tools() {
                Err(e) => summary += &format!("; {} clips wait for ffmpeg ({e})", pending.len()),
                Ok(tools) => {
                    let (ok, failed) = self.process_all(&tools, &pending);
                    summary += &format!("; {ok} clips screenshotted");
                    if failed > 0 {
                        summary += &format!(", {failed} failed");
                    }
                    if self.cancel.load(Ordering::SeqCst) {
                        summary += ", stopped";
                    }
                }
            }
        }
        summary += &format!(" ({:.0} s)", started.elapsed().as_secs_f64());
        log::info!("video library scan: {summary}");
        self.set_scan(|s| {
            *s = ScanView {
                phase: "idle",
                last: Some(summary),
                ..Default::default()
            }
        });
    }

    /// Finds the files and brings the store up to date. Returns what changed, for people.
    fn walk(&self) -> Result<String, String> {
        let roots = self.with_db(|c| db::roots(c))?;
        let mut found: Vec<Found> = Vec::new();
        let mut scanned: Vec<i64> = Vec::new();
        let mut unreadable = 0usize;
        for root in &roots {
            if self.cancel.load(Ordering::SeqCst) {
                return Err("stopped".into());
            }
            let base = Path::new(&root.path);
            if !base.is_dir() {
                log::warn!(
                    "video library: folder {} not found, left as it was",
                    root.path
                );
                continue;
            }
            scanned.push(root.id);
            let walker = walkdir::WalkDir::new(base)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    e.depth() == 0 || !skipped_name(&e.file_name().to_string_lossy())
                });
            for entry in walker {
                let entry = match entry {
                    Ok(e) => e,
                    Err(e) => {
                        unreadable += 1;
                        log::debug!("video library walk: {e}");
                        continue;
                    }
                };
                if !entry.file_type().is_file() || !is_video(entry.path()) {
                    continue;
                }
                let (Some(path), Ok(meta)) = (entry.path().to_str(), entry.metadata()) else {
                    unreadable += 1;
                    continue;
                };
                let rel = entry
                    .path()
                    .parent()
                    .and_then(|d| d.strip_prefix(base).ok())
                    .map(|d| {
                        d.components()
                            .map(|c| c.as_os_str().to_string_lossy().into_owned())
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                    .unwrap_or_default();
                found.push(Found {
                    path: path.to_owned(),
                    root: root.id,
                    dir: rel,
                    name: entry.file_name().to_string_lossy().into_owned(),
                    size: meta.len() as i64,
                    mtime: mtime(&meta),
                });
            }
        }
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let (new, changed, moved, missing) = self.with_db(|c| {
            let tx = c.transaction()?;
            struct Row {
                id: i64,
                size: i64,
                mtime: i64,
                missing: bool,
                root: Option<i64>,
                path: String,
            }
            let mut by_path: HashMap<String, Row> = HashMap::new();
            {
                let mut s = tx.prepare("SELECT id, path, size, mtime, missing, root FROM clips")?;
                for r in s.query_map([], |r| {
                    Ok(Row {
                        id: r.get(0)?,
                        path: r.get(1)?,
                        size: r.get(2)?,
                        mtime: r.get(3)?,
                        missing: r.get::<_, i64>(4)? != 0,
                        root: r.get(5)?,
                    })
                })? {
                    let r = r?;
                    by_path.insert(r.path.to_lowercase(), r);
                }
            }
            let mut seen: HashSet<i64> = HashSet::new();
            let mut fresh: Vec<&Found> = Vec::new();
            let mut changed = 0usize;
            for f in &found {
                match by_path.get(&f.path.to_lowercase()) {
                    Some(row) => {
                        seen.insert(row.id);
                        if row.size != f.size || row.mtime != f.mtime {
                            changed += 1;
                            tx.execute(
                                "UPDATE clips SET path = ?2, root = ?3, dir = ?4, name = ?5, size = ?6, mtime = ?7,
                                 fingerprint = NULL, thumbs = 0, error = NULL, missing = 0 WHERE id = ?1",
                                params![row.id, f.path, f.root, f.dir, f.name, f.size, f.mtime],
                            )?;
                        } else if row.missing || row.root != Some(f.root) || row.path != f.path {
                            tx.execute(
                                "UPDATE clips SET path = ?2, root = ?3, dir = ?4, name = ?5, missing = 0 WHERE id = ?1",
                                params![row.id, f.path, f.root, f.dir, f.name],
                            )?;
                        }
                    }
                    None => fresh.push(f),
                }
            }
            // Gone from a folder that was scanned: missing (before the moves, so a move is found).
            let mut missing = 0usize;
            for row in by_path.values() {
                if !row.missing
                    && row.root.is_some_and(|r| scanned.contains(&r))
                    && !seen.contains(&row.id)
                {
                    missing += 1;
                    tx.execute("UPDATE clips SET missing = 1 WHERE id = ?1", [row.id])?;
                }
            }
            let (mut new, mut moved) = (0usize, 0usize);
            for f in fresh {
                let candidates: Vec<(i64, Option<String>, String)> = tx
                    .prepare_cached("SELECT id, fingerprint, name FROM clips WHERE missing = 1 AND size = ?1")?
                    .query_map([f.size], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                let fp = if candidates.is_empty() {
                    None
                } else {
                    tools::fingerprint(Path::new(&f.path)).ok()
                };
                let hit = candidates.iter().find(|(_, cfp, name)| match (cfp, &fp) {
                    (Some(a), Some(b)) => a == b,
                    (None, _) => name.eq_ignore_ascii_case(&f.name),
                    _ => false,
                });
                if let Some((id, _, _)) = hit {
                    moved += 1;
                    tx.execute(
                        "UPDATE clips SET path = ?2, root = ?3, dir = ?4, name = ?5, mtime = ?6, missing = 0,
                         fingerprint = COALESCE(fingerprint, ?7) WHERE id = ?1",
                        params![id, f.path, f.root, f.dir, f.name, f.mtime, fp],
                    )?;
                } else {
                    new += 1;
                    tx.execute(
                        "INSERT INTO clips (path, root, dir, name, size, mtime, fingerprint, added)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![f.path, f.root, f.dir, f.name, f.size, f.mtime, fp, now],
                    )?;
                }
            }
            tx.commit()?;
            // A moved clip was missing for a moment: not counted as missing.
            Ok((new, changed, moved, missing.saturating_sub(moved)))
        })?;
        let mut m = format!(
            "{} clips found: {new} new, {changed} changed, {moved} moved, {missing} missing",
            found.len()
        );
        if unreadable > 0 {
            m += &format!(", {unreadable} unreadable");
        }
        Ok(m)
    }

    /// Probes and screenshots `pending` with WORKERS workers. Returns (ok, failed).
    fn process_all(&self, tools: &Tools, pending: &[(i64, String)]) -> (usize, usize) {
        let next = AtomicUsize::new(0);
        let ok = AtomicUsize::new(0);
        let failed = AtomicUsize::new(0);
        self.set_scan(|s| {
            s.phase = "thumbs";
            s.total = pending.len();
            s.done = 0;
        });
        self.touch(false);
        std::thread::scope(|scope| {
            for _ in 0..WORKERS.min(pending.len()) {
                scope.spawn(|| loop {
                    if self.cancel.load(Ordering::SeqCst) {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some((id, path)) = pending.get(i) else {
                        break;
                    };
                    self.set_scan(|s| s.current = Some(path.clone()));
                    match self.process(tools, *id, Path::new(path)) {
                        Ok(()) => ok.fetch_add(1, Ordering::SeqCst),
                        Err(e) => {
                            log::warn!("video library: {path}: {e}");
                            let _ = self.with_db(|c| {
                                c.execute(
                                    "UPDATE clips SET thumbs = ?2, error = ?3 WHERE id = ?1",
                                    params![id, THUMBS_FAILED, e],
                                )
                            });
                            failed.fetch_add(1, Ordering::SeqCst)
                        }
                    };
                    self.set_scan(|s| s.done += 1);
                    self.touch(true);
                });
            }
        });
        (ok.into_inner(), failed.into_inner())
    }

    fn process(&self, tools: &Tools, id: i64, file: &Path) -> Result<(), String> {
        let fp = match self.with_db(|c| {
            c.query_row(
                "SELECT CASE redo WHEN 0 THEN fingerprint END FROM clips WHERE id = ?1",
                [id],
                |r| r.get::<_, Option<String>>(0),
            )
        })? {
            Some(f) => Some(f),
            None => tools::fingerprint(file).ok(),
        };
        let mut p = tools::probe(tools, file)?;
        if p.alpha {
            let mut seen = false;
            for k in 1..=ALPHA_CHECKS {
                let at = shot_time(p.duration, p.fps, k, ALPHA_CHECKS);
                if tools::transparent(tools, file, at)? {
                    seen = true;
                    break;
                }
            }
            p.alpha = seen;
        }
        let dir = self.thumbs.join(id.to_string());
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let shots = self.shots.load(Ordering::SeqCst);
        for k in 1..=shots {
            tools::screenshot(
                tools,
                file,
                shot_time(p.duration, p.fps, k, shots),
                THUMB_W,
                p.alpha,
                &dir.join(format!("{k}.jpg")),
            )?;
        }
        self.with_db(|c| {
            c.execute(
                "UPDATE clips SET duration = ?2, width = ?3, height = ?4, fps = ?5, codec = ?6, alpha = ?7,
                 thumbs = ?8, thumb_v = thumb_v + 1, error = NULL, fingerprint = COALESCE(?9, fingerprint),
                 shots = ?10, redo = 0
                 WHERE id = ?1",
                params![id, p.duration, p.width, p.height, p.fps, p.codec, p.alpha, THUMBS_DONE, fp, shots],
            )
        })?;
        // The large ones are made again when asked for; the ones past a smaller number go.
        for k in 1..=MAX_SHOTS {
            let _ = std::fs::remove_file(dir.join(format!("{k}-{LARGE_W}.jpg")));
            if k > shots {
                let _ = std::fs::remove_file(dir.join(format!("{k}.jpg")));
            }
        }
        Ok(())
    }

    // ---- Screenshots, paths ----

    /// The file of screenshot `n` (from 1) of clip `id`; `large`: the 960 px one, made now if needed.
    pub fn thumb(&self, id: i64, n: u32, large: bool) -> Result<PathBuf, String> {
        if !(1..=MAX_SHOTS).contains(&n) {
            return Err("no such screenshot".into());
        }
        let dir = self.thumbs.join(id.to_string());
        if !large {
            let f = dir.join(format!("{n}.jpg"));
            return if f.is_file() {
                Ok(f)
            } else {
                Err("no screenshot yet".into())
            };
        }
        let f = dir.join(format!("{n}-{LARGE_W}.jpg"));
        if f.is_file() {
            return Ok(f);
        }
        let _one = self.large.lock().unwrap_or_else(|e| e.into_inner());
        if f.is_file() {
            return Ok(f);
        }
        let row = self.with_db(|c| {
            c.query_row(
                "SELECT path, duration, fps, alpha, thumbs, shots FROM clips WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<f64>>(1)?,
                        r.get::<_, Option<f64>>(2)?,
                        r.get::<_, i64>(3)? != 0,
                        r.get::<_, i64>(4)?,
                        r.get::<_, u32>(5)?,
                    ))
                },
            )
            .optional()
        })?;
        let Some((path, Some(duration), fps, alpha, THUMBS_DONE, shots)) = row else {
            return Err("not screenshotted yet".into());
        };
        if n > shots {
            return Err("no such screenshot".into());
        }
        let tools = self.refresh_tools()?;
        tools::screenshot(
            &tools,
            Path::new(&path),
            shot_time(duration, fps, n, shots),
            LARGE_W,
            alpha,
            &f,
        )?;
        Ok(f)
    }

    /// The files of these clips that are there, and the middle screenshot of the first (for a drag).
    pub fn files(&self, ids: &[i64]) -> Result<(Vec<PathBuf>, Option<PathBuf>), String> {
        let paths: Vec<(i64, String, u32)> = self.with_db(|c| {
            let mut s = c.prepare_cached(
                "SELECT id, path, shots FROM clips WHERE id = ?1 AND missing = 0",
            )?;
            let mut out = Vec::new();
            for id in ids {
                if let Some(r) = s
                    .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                    .optional()?
                {
                    out.push(r);
                }
            }
            Ok(out)
        })?;
        let image = paths
            .first()
            .map(|(id, _, shots)| {
                let middle = shots.div_ceil(2);
                self.thumbs
                    .join(id.to_string())
                    .join(format!("{middle}.jpg"))
            })
            .filter(|p| p.is_file());
        let files = paths
            .into_iter()
            .map(|(_, p, _)| PathBuf::from(p))
            .filter(|p| p.is_file())
            .collect();
        Ok((files, image))
    }

    // ---- Tags from names (M37, SPEC §19.1) ----

    /// What the file and folder names suggest, each with the user's choice (or the default one, `new`).
    pub fn name_tags(&self) -> Result<Vec<NameTagView>, String> {
        let (names, choices) = self.with_db(|c| Ok((db::names(c)?, db::name_choices(c)?)))?;
        let a = name_tags::analyse(names.iter().map(|(id, d, n)| (*id, d.as_str(), n.as_str())));
        Ok(a.suggestions()
            .into_iter()
            .map(|s| {
                let choice = choices.get(&s.tag).copied();
                NameTagView {
                    chosen: choice.unwrap_or_else(|| default_choice(&s)),
                    new: choice.is_none(),
                    tag: s.tag,
                    kind: s.kind,
                    clips: s.clips,
                }
            })
            .collect())
    }

    /// Keeps the user's choices and puts the chosen tags on the clips (replacing the earlier name tags; tags added
    /// or removed by hand stay). Returns how many clips have a name tag.
    pub fn apply_name_tags(&self, choices: &[(String, bool)]) -> Result<usize, String> {
        let choices: Vec<(String, bool)> = choices
            .iter()
            .filter_map(|(t, on)| tags::normalise(t).map(|t| (t, *on)))
            .collect();
        let n = self.with_db(|c| {
            let tx = c.transaction()?;
            db::set_name_choices(&tx, &choices)?;
            let n = put_name_tags(&tx)?;
            tx.commit()?;
            Ok(n)
        })?;
        self.bump(true);
        Ok(n)
    }

    /// After a scan: new and renamed clips get the tags chosen before (tags not reviewed yet wait for the user).
    fn refresh_name_tags(&self) {
        let r = self.with_db(|c| {
            if db::name_choices(c)?.is_empty() {
                return Ok(None);
            }
            let tx = c.transaction()?;
            let n = put_name_tags(&tx)?;
            tx.commit()?;
            Ok(Some(n))
        });
        if let Ok(Some(n)) = r {
            log::info!("video library: name tags on {n} clips");
            self.touch(true);
        }
    }

    // ---- Make loop (M45, SPEC §19.2) ----

    /// Whether ffmpeg is there and can write DXV: `Err` says what to do.
    pub fn loop_tools(&self) -> Result<Tools, String> {
        let t = self.refresh_tools()?;
        if tools::has_dxv_encoder(&t) {
            Ok(t)
        } else {
            Err(
                "This ffmpeg can't write DXV: install a current one (winget install Gyan.FFmpeg)"
                    .into(),
            )
        }
    }

    /// Frames, frame rate, audio, alpha and the seam of these clips, for the dialog.
    pub fn loop_check(&self, ids: &[i64]) -> Result<Vec<LoopCheck>, String> {
        let t = self.loop_tools()?;
        let rows = self.loop_rows(ids)?;
        Ok(rows
            .into_iter()
            .map(|(id, path, name, alpha)| {
                let mut c = LoopCheck {
                    id,
                    name,
                    alpha,
                    ..Default::default()
                };
                match tools::frames(&t, Path::new(&path)) {
                    Err(e) => c.error = Some(e),
                    Ok(f) => {
                        if let Ok((seam, step)) = looper::seam(&t, Path::new(&path), &f) {
                            c.loops_already = looper::loops_already(seam, step);
                            (c.seam, c.step) = (
                                (seam * 100.0).round() / 100.0,
                                (step * 100.0).round() / 100.0,
                            );
                        }
                        (c.frames, c.num, c.den, c.audio, c.variable) =
                            (f.frames, f.num, f.den, f.audio, f.variable);
                    }
                }
                c
            })
            .collect())
    }

    /// (id, path, name, real transparency) of the clips that are there.
    fn loop_rows(&self, ids: &[i64]) -> Result<Vec<(i64, String, String, bool)>, String> {
        self.with_db(|c| {
            let mut s = c.prepare_cached(
                "SELECT path, name, alpha FROM clips WHERE id = ?1 AND missing = 0",
            )?;
            let mut out = Vec::new();
            for &id in ids {
                if let Some((p, n, a)) = s
                    .query_row([id], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, i64>(2)? != 0,
                        ))
                    })
                    .optional()?
                {
                    out.push((id, p, n, a));
                }
            }
            Ok(out)
        })
    }

    /// Makes a loop of each clip, one after another, on its own thread. `overlap` in seconds.
    pub fn make_loop(self: &Arc<Self>, ids: Vec<i64>, overlap: f64) -> Result<(), String> {
        let t = self.loop_tools()?;
        {
            let mut l = self.looping.lock().unwrap();
            if l.running {
                return Err("Make loop: a job is running already".into());
            }
            *l = LoopView {
                running: true,
                total: ids.len(),
                ..Default::default()
            };
        }
        self.loop_cancel.store(false, Ordering::SeqCst);
        self.bump(false);
        let lib = self.clone();
        let started = std::thread::Builder::new()
            .name("vlib-loop".into())
            .spawn(move || {
                let mut made = 0;
                for id in ids {
                    let (name, r) = lib.loop_one(&t, id, overlap);
                    let result = match r {
                        Ok((new_id, new_name)) => {
                            made += 1;
                            LoopResult {
                                id,
                                name,
                                new_id: Some(new_id),
                                new_name: Some(new_name),
                                error: None,
                            }
                        }
                        Err(e) => {
                            log::warn!("make loop {name}: {e}");
                            LoopResult {
                                id,
                                name,
                                new_id: None,
                                new_name: None,
                                error: Some(e),
                            }
                        }
                    };
                    let mut l = lib.looping.lock().unwrap();
                    l.results.push(result);
                    l.done += 1;
                    l.current = None;
                }
                {
                    let mut l = lib.looping.lock().unwrap();
                    l.running = false;
                    log::info!("make loop: {made} of {} made", l.total);
                }
                lib.bump(true);
                if made > 0 {
                    lib.scan(); // probe and screenshot the new clips
                }
            });
        if let Err(e) = started {
            self.looping.lock().unwrap().running = false;
            return Err(format!("Make loop: {e}"));
        }
        Ok(())
    }

    pub fn cancel_loop(&self) {
        self.loop_cancel.store(true, Ordering::SeqCst);
    }

    /// One clip: (its name, the new clip's id and name or an error).
    fn loop_one(
        &self,
        t: &Tools,
        id: i64,
        overlap: f64,
    ) -> (String, Result<(i64, String), String>) {
        let rows = match self.loop_rows(&[id]) {
            Ok(r) => r,
            Err(e) => return (format!("clip {id}"), Err(e)),
        };
        let Some((_, path, name, alpha)) = rows.into_iter().next() else {
            return (
                format!("clip {id}"),
                Err("not in the library any more, or missing".into()),
            );
        };
        if self.loop_cancel.load(Ordering::SeqCst) {
            return (name, Err("cancelled".into()));
        }
        {
            let mut l = self.looping.lock().unwrap();
            l.current = Some(name.clone());
            l.frames = 0;
            l.frames_total = 0;
        }
        self.loop_frames.store(0, Ordering::Relaxed);
        self.bump(false);
        let r = (|| {
            if alpha {
                return Err(
                    "it has transparency, which DXV from ffmpeg (DXT1) can't keep".to_owned(),
                );
            }
            let input = Path::new(&path);
            let f = tools::frames(t, input)?;
            if f.variable {
                return Err("variable frame rate: not supported".to_owned());
            }
            let plan = looper::plan(f.frames, f.num, f.den, overlap)?;
            self.looping.lock().unwrap().frames_total = plan.frames_out;
            let dir = input.parent().ok_or("no folder")?;
            let stem = input
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let target = looper::target(dir, &stem, plan.seconds_out, |p| p.exists());
            let temp = looper::TempFile::new(looper::temp_for(&target));
            let _ = std::fs::remove_file(temp.path()); // left over from a crash
            looper::encode(
                t,
                input,
                temp.path(),
                &plan,
                &self.loop_cancel,
                &self.loop_frames,
            )?;
            looper::finish(t, temp, &target, plan.frames_out)?;
            let new_id = self.add_loop_clip(id, &target).map_err(|e| {
                format!(
                    "made {}, but the library couldn't take it: {e}",
                    target.display()
                )
            })?;
            let new_name = target
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            Ok((new_id, new_name))
        })();
        (name, r)
    }

    /// Adds the new file next to the original (same library folder) with its tags plus `auto-loop`. Returns its id.
    fn add_loop_clip(&self, original: i64, file: &Path) -> Result<i64, String> {
        let meta = std::fs::metadata(file).map_err(|e| e.to_string())?;
        let path = file.to_str().ok_or("path is not Unicode")?.to_owned();
        let name = file
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let fp = tools::fingerprint(file).ok();
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let id = self.with_db(|c| {
            let tx = c.transaction()?;
            let (root, dir): (Option<i64>, String) =
                tx.query_row("SELECT root, dir FROM clips WHERE id = ?1", [original], |r| Ok((r.get(0)?, r.get(1)?)))?;
            tx.execute(
                "INSERT INTO clips (path, root, dir, name, size, mtime, fingerprint, added) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![path, root, dir, name, meta.len() as i64, mtime(&meta), fp, now],
            )?;
            let id = tx.last_insert_rowid();
            let mut tags: Vec<String> = db::clips(&tx)?
                .into_iter()
                .find(|v| v.id == original)
                .map(|v| v.tags)
                .unwrap_or_default();
            tags.push(looper::TAG.into());
            for t in &tags {
                db::set_tag(&tx, &[id], t, true)?;
            }
            tx.commit()?;
            Ok(id)
        })?;
        self.bump(true);
        Ok(id)
    }

    // ---- Tags and annotations ----

    /// Adds and removes tags on these clips. Returns the tags added (normal form).
    pub fn tag(
        &self,
        ids: &[i64],
        add: &[String],
        remove: &[String],
    ) -> Result<Vec<String>, String> {
        let add: Vec<String> = add.iter().filter_map(|t| tags::normalise(t)).collect();
        let remove: Vec<String> = remove.iter().filter_map(|t| tags::normalise(t)).collect();
        self.with_db(|c| {
            let tx = c.transaction()?;
            for t in &remove {
                db::set_tag(&tx, ids, t, false)?;
            }
            for t in &add {
                db::set_tag(&tx, ids, t, true)?;
            }
            tx.commit()
        })?;
        self.bump(true);
        Ok(add)
    }

    /// Renames a tag on every clip (into an existing tag: merged). Returns how many clips.
    pub fn rename_tag(&self, from: &str, to: &str) -> Result<usize, String> {
        let (Some(from), Some(to)) = (tags::normalise(from), tags::normalise(to)) else {
            return Err("A tag needs a name.".into());
        };
        if from == to {
            return Ok(0);
        }
        let n = self.with_db(|c| {
            let tx = c.transaction()?;
            let ids = db::clips_with(&tx, &from)?;
            db::set_tag(&tx, &ids, &from, false)?;
            db::set_tag(&tx, &ids, &to, true)?;
            tx.commit()?;
            Ok(ids.len())
        })?;
        self.bump(true);
        Ok(n)
    }

    /// Removes a tag from every clip. Returns how many clips.
    pub fn delete_tag(&self, tag: &str) -> Result<usize, String> {
        let Some(tag) = tags::normalise(tag) else {
            return Ok(0);
        };
        let n = self.with_db(|c| {
            let tx = c.transaction()?;
            let ids = db::clips_with(&tx, &tag)?;
            db::set_tag(&tx, &ids, &tag, false)?;
            tx.commit()?;
            Ok(ids.len())
        })?;
        self.bump(true);
        Ok(n)
    }

    /// Sets status (`draft` / `done`), rating (0–5) and notes of these clips; `None` leaves a field as it is.
    pub fn set(
        &self,
        ids: &[i64],
        status: Option<&str>,
        rating: Option<i64>,
        notes: Option<&str>,
    ) -> Result<(), String> {
        if let Some(s) = status {
            if s != "draft" && s != "done" {
                return Err(format!("unknown status {s}"));
            }
        }
        let rating = rating.map(|r| r.clamp(0, 5));
        self.with_db(|c| {
            let tx = c.transaction()?;
            for id in ids {
                if !db::exists(&tx, *id)? {
                    continue;
                }
                if let Some(s) = status {
                    tx.execute("UPDATE clips SET status = ?2 WHERE id = ?1", params![id, s])?;
                }
                if let Some(r) = rating {
                    tx.execute("UPDATE clips SET rating = ?2 WHERE id = ?1", params![id, r])?;
                }
                if let Some(n) = notes {
                    tx.execute("UPDATE clips SET notes = ?2 WHERE id = ?1", params![id, n])?;
                }
            }
            tx.commit()
        })?;
        self.bump(true);
        Ok(())
    }

    /// The clip's file, for Show in Explorer.
    pub fn path_of(&self, id: i64) -> Option<PathBuf> {
        self.with_db(|c| {
            c.query_row("SELECT path FROM clips WHERE id = ?1", [id], |r| {
                r.get::<_, String>(0)
            })
            .optional()
        })
        .ok()
        .flatten()
        .map(PathBuf::from)
    }
}

/// Sends worker progress at most every NOTIFY; ends with the library.
fn notifier(lib: Weak<VideoLibrary>) {
    loop {
        std::thread::sleep(NOTIFY);
        let Some(lib) = lib.upgrade() else { return };
        // While a loop is made, its frame count moves on its own.
        if lib.dirty.swap(false, Ordering::SeqCst) || lib.looping.lock().unwrap().running {
            lib.bump(false);
        }
    }
}

/// Time of screenshot `k` of `n`: k/(n+1) of the length (of 3: ¼, ½, ¾), but before the last frame.
fn shot_time(duration: f64, fps: Option<f64>, k: u32, n: u32) -> f64 {
    let frame = 1.0 / fps.filter(|f| *f > 0.0).unwrap_or(25.0);
    (duration * k as f64 / (n + 1) as f64)
        .min(duration - frame)
        .max(0.0)
}

fn skipped_name(name: &str) -> bool {
    name.starts_with('.')
        || name.eq_ignore_ascii_case("$RECYCLE.BIN")
        || name.eq_ignore_ascii_case("System Volume Information")
}

fn is_video(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("mov") || e.eq_ignore_ascii_case("mp4"))
}

fn mtime(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// A path as typed or pasted (Explorer's "Copy as path" adds quotes): trimmed, no quotes, no trailing `\`
/// (except a drive's own, `D:\`).
fn clean_path(raw: &str) -> String {
    let p = raw.trim().trim_matches('"').trim();
    let t = p.trim_end_matches(['\\', '/']);
    if t.ends_with(':') {
        format!("{t}\\")
    } else {
        t.to_owned()
    }
}

/// `p` is `base` or inside it (case ignored, as on Windows).
fn same_or_inside(p: &Path, base: &Path) -> bool {
    let norm = |x: &Path| -> Vec<String> {
        x.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .filter(|c| c != "\\" && c != "/")
            .collect()
    };
    let (p, b) = (norm(p), norm(base));
    p.len() >= b.len() && p[..b.len()] == b[..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_names() {
        assert_eq!(
            clean_path("  \"D:\\Videos\\Loops\\\" "),
            "D:\\Videos\\Loops"
        );
        assert_eq!(clean_path("D:\\"), "D:\\");
        assert_eq!(clean_path("D:"), "D:\\");
        assert!(same_or_inside(
            Path::new("D:\\Videos\\A"),
            Path::new("d:\\videos")
        ));
        assert!(same_or_inside(
            Path::new("D:\\Videos"),
            Path::new("D:\\Videos")
        ));
        assert!(!same_or_inside(
            Path::new("D:\\Videos2"),
            Path::new("D:\\Videos")
        ));
        assert!(!same_or_inside(Path::new("D:\\"), Path::new("D:\\Videos")));
        assert!(skipped_name("._clip.mov") && skipped_name(".git") && skipped_name("$Recycle.Bin"));
        assert!(!skipped_name("clip.mov"));
        assert!(
            is_video(Path::new("a.MOV"))
                && is_video(Path::new("a.mp4"))
                && !is_video(Path::new("a.avi"))
        );
    }

    #[test]
    fn screenshots_spread_evenly_but_before_the_end() {
        assert_eq!(shot_time(8.0, Some(25.0), 1, 3), 2.0);
        assert_eq!(shot_time(8.0, Some(25.0), 2, 3), 4.0);
        assert_eq!(shot_time(8.0, Some(25.0), 3, 3), 6.0);
        assert_eq!(shot_time(8.0, Some(25.0), 1, 1), 4.0);
        assert_eq!(shot_time(8.0, Some(25.0), 7, 7), 7.0);
        assert!((shot_time(0.1, Some(25.0), 3, 3) - 0.06).abs() < 1e-9);
        assert_eq!(shot_time(0.01, None, 1, 3), 0.0);
    }

    /// A made loop goes in next to its original, with the original's tags plus `auto-loop`, waiting for screenshots.
    #[test]
    fn a_made_loop_gets_the_tags_of_its_original() {
        let data = tempfile::tempdir().unwrap();
        let videos = tempfile::tempdir().unwrap();
        let made = videos.path().join("a_loop_7.48_seconds.mov");
        std::fs::write(&made, b"loop").unwrap();
        let lib = VideoLibrary::open(data.path());
        let original = lib
            .with_db(|c| {
                c.execute(
                    "INSERT INTO clips (path, root, dir, name, size, mtime, added, thumbs) VALUES ('Z:/v/a.mov', 7, 'v', 'a.mov', 1, 1, 0, 1)",
                    [],
                )?;
                Ok(c.last_insert_rowid())
            })
            .unwrap();
        lib.tag(&[original], &["neon".into(), "artist:x".into()], &[])
            .unwrap();
        let id = lib.add_loop_clip(original, &made).unwrap();
        let c = lib
            .clips()
            .unwrap()
            .into_iter()
            .find(|c| c.id == id)
            .unwrap();
        assert_eq!(c.tags, ["artist:x", "auto-loop", "neon"]);
        assert_eq!(
            (c.root, c.dir.as_str(), c.name.as_str(), c.thumbs),
            (Some(7), "v", "a_loop_7.48_seconds.mov", 0)
        );
    }

    /// Another number of screenshots and a re-index: which clips wait, and that they keep what they have.
    #[test]
    fn shots_and_reindex_mark_the_clips() {
        let data = tempfile::tempdir().unwrap();
        let videos = tempfile::tempdir().unwrap();
        let there = videos.path().join("there.mov");
        std::fs::write(&there, b"x").unwrap();
        let lib = VideoLibrary::open(data.path());
        lib.with_db(|c| {
            for (path, thumbs, missing) in [
                (there.to_str().unwrap(), THUMBS_DONE, 0),
                ("Z:/unplugged.mov", THUMBS_DONE, 0),
                ("Z:/failed.mov", THUMBS_FAILED, 0),
                ("Z:/gone.mov", THUMBS_DONE, 1),
            ] {
                c.execute(
                    "INSERT INTO clips (path, dir, name, size, mtime, added, thumbs, missing)
                     VALUES (?1, '', ?1, 1, 1, 0, ?2, ?3)",
                    params![path, thumbs, missing],
                )?;
            }
            Ok(())
        })
        .unwrap();
        assert_eq!((lib.view().shots, lib.view().pending), (3, 0));
        // Without a scan: only what it would work on.
        lib.shots.store(5, Ordering::SeqCst);
        assert_eq!(lib.view().pending, 2);
        assert_eq!(lib.waiting().len(), 1); // the unplugged one waits for its drive
        lib.shots.store(3, Ordering::SeqCst);
        assert_eq!(lib.mark_all().unwrap(), 3);
        let state = |name: &str| {
            let all = lib.clips().unwrap();
            all.iter().find(|c| c.path.contains(name)).unwrap().thumbs
        };
        assert_eq!(state("there"), THUMBS_DONE); // still shown
        assert_eq!(state("failed"), THUMBS_PENDING);
        assert_eq!(lib.view().pending, 3);
        assert!(lib.set_shots(0).is_err() && lib.set_shots(MAX_SHOTS + 1).is_err());
        lib.set_shots(6).unwrap();
        assert_eq!(
            crate::settings::Settings::load(data.path()).vlib_shots,
            Some(6)
        );
    }

    /// A library on a temp folder with fake clips (no ffmpeg: the walk only).
    #[test]
    fn walk_finds_new_changed_moved_and_missing_clips() {
        let data = tempfile::tempdir().unwrap();
        let videos = tempfile::tempdir().unwrap();
        let v = videos.path();
        std::fs::create_dir_all(v.join("loops/deep")).unwrap();
        std::fs::create_dir_all(v.join(".hidden")).unwrap();
        let write = |p: &str, n: u8, len: usize| std::fs::write(v.join(p), vec![n; len]).unwrap();
        write("a.mov", 1, 1000);
        write("loops/b.MP4", 2, 2000);
        write("loops/deep/c.mov", 3, 3000);
        write("loops/._c.mov", 4, 10);
        write(".hidden/d.mov", 5, 10);
        write("loops/notes.txt", 6, 10);
        let lib = VideoLibrary::open(data.path());
        // No scan thread: run the walk directly.
        lib.with_db(|c| {
            c.execute(
                "INSERT INTO roots (path) VALUES (?1)",
                [v.to_str().unwrap()],
            )
        })
        .unwrap();
        let m = lib.walk().unwrap();
        assert!(m.starts_with("3 clips found: 3 new"), "{m}");
        let clips = lib.clips().unwrap();
        let dirs: Vec<(&str, &str)> = clips
            .iter()
            .map(|c| (c.dir.as_str(), c.name.as_str()))
            .collect();
        assert_eq!(
            dirs,
            [("", "a.mov"), ("loops", "b.MP4"), ("loops/deep", "c.mov")]
        );
        let c_id = clips[2].id;
        lib.tag(&[c_id], &["Tunnel".into()], &[]).unwrap();
        // Process c (so it has a fingerprint), then move it and change b, delete a.
        lib.with_db(|c| {
            c.execute(
                "UPDATE clips SET fingerprint = ?2, thumbs = 1 WHERE id = ?1",
                params![
                    c_id,
                    tools::fingerprint(&v.join("loops/deep/c.mov")).unwrap()
                ],
            )
        })
        .unwrap();
        std::fs::rename(v.join("loops/deep/c.mov"), v.join("moved.mov")).unwrap();
        write("loops/b.MP4", 2, 2500);
        std::fs::remove_file(v.join("a.mov")).unwrap();
        let m = lib.walk().unwrap();
        assert!(
            m.starts_with("2 clips found: 0 new, 1 changed, 1 moved, 1 missing"),
            "{m}"
        );
        let clips = lib.clips().unwrap();
        let moved = clips.iter().find(|c| c.id == c_id).unwrap();
        assert_eq!(
            (moved.name.as_str(), moved.dir.as_str(), moved.missing),
            ("moved.mov", "", false)
        );
        assert_eq!(moved.tags, ["tunnel"]);
        assert_eq!(moved.thumbs, THUMBS_DONE);
        let b = clips.iter().find(|c| c.name == "b.MP4").unwrap();
        assert_eq!(b.thumbs, THUMBS_PENDING);
        assert!(clips.iter().find(|c| c.name == "a.mov").unwrap().missing);
        assert_eq!(lib.purge_missing().unwrap(), 1);
        // Removing the folder keeps the clips (missing); adding it again brings them back with their tags.
        let root = lib.view().folders[0].id;
        lib.remove_folder(root).unwrap();
        assert!(lib
            .clips()
            .unwrap()
            .iter()
            .all(|c| c.missing && c.root.is_none()));
        lib.with_db(|c| {
            c.execute(
                "INSERT INTO roots (path) VALUES (?1)",
                [v.to_str().unwrap()],
            )
        })
        .unwrap();
        lib.walk().unwrap();
        let clips = lib.clips().unwrap();
        assert!(clips.iter().all(|c| !c.missing && c.root.is_some()));
        assert_eq!(
            clips.iter().find(|c| c.id == c_id).unwrap().tags,
            ["tunnel"]
        );
    }

    #[test]
    fn folders_may_not_nest() {
        let data = tempfile::tempdir().unwrap();
        let videos = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(videos.path().join("sub")).unwrap();
        let lib = VideoLibrary::open(data.path());
        let base = videos.path().to_str().unwrap();
        lib.with_db(|c| c.execute("INSERT INTO roots (path) VALUES (?1)", [base]))
            .unwrap();
        let sub = videos.path().join("sub");
        assert!(lib
            .add_folder(sub.to_str().unwrap())
            .unwrap_err()
            .contains("already in"));
        assert!(lib
            .add_folder("relative\\path")
            .unwrap_err()
            .contains("full path"));
    }

    #[test]
    fn tag_rename_merges_and_delete_removes() {
        let data = tempfile::tempdir().unwrap();
        let lib = VideoLibrary::open(data.path());
        let ids: Vec<i64> = (0..3)
            .map(|i| {
                lib.with_db(|c| {
                    c.execute(
                        "INSERT INTO clips (path, root, dir, name, size, mtime, added) VALUES (?1, NULL, '', ?1, 1, 1, 0)",
                        [format!("c{i}.mov")],
                    )?;
                    Ok(c.last_insert_rowid())
                })
                .unwrap()
            })
            .collect();
        lib.tag(&ids[..2], &["eyes".into()], &[]).unwrap();
        lib.tag(&ids[1..], &["eye".into()], &[]).unwrap();
        assert_eq!(lib.rename_tag("eye", "Eyes").unwrap(), 2);
        let tags: Vec<Vec<String>> = lib.clips().unwrap().into_iter().map(|c| c.tags).collect();
        assert_eq!(tags, [vec!["eyes"], vec!["eyes"], vec!["eyes"]]);
        assert_eq!(lib.delete_tag("eyes").unwrap(), 3);
        lib.set(&ids, Some("done"), Some(9), Some("ok")).unwrap();
        let c = &lib.clips().unwrap()[0];
        assert_eq!(
            (c.status.as_str(), c.rating, c.notes.as_str()),
            ("done", 5, "ok")
        );
        assert!(c.tags.is_empty());
        assert!(lib.set(&ids, Some("nope"), None, None).is_err());
    }
}
