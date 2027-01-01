//! The Video Library's SQLite store (SPEC §19): roots, clips, tags by hand, automatic tags.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use super::tags::{self, Change};

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS roots (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE COLLATE NOCASE
);
CREATE TABLE IF NOT EXISTS clips (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE COLLATE NOCASE,
    root INTEGER,
    dir TEXT NOT NULL,
    name TEXT NOT NULL,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    fingerprint TEXT,
    duration REAL,
    width INTEGER,
    height INTEGER,
    fps REAL,
    codec TEXT,
    alpha INTEGER NOT NULL DEFAULT 0,
    thumbs INTEGER NOT NULL DEFAULT 0,
    thumb_v INTEGER NOT NULL DEFAULT 0,
    shots INTEGER NOT NULL DEFAULT 3,
    redo INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    missing INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'draft',
    rating INTEGER NOT NULL DEFAULT 0,
    notes TEXT NOT NULL DEFAULT '',
    added INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS clips_root ON clips(root);
CREATE TABLE IF NOT EXISTS tags (
    clip INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    state INTEGER NOT NULL,
    PRIMARY KEY (clip, tag)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS auto_tags (
    clip INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    score REAL NOT NULL,
    source TEXT NOT NULL,
    PRIMARY KEY (clip, tag)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS name_tag_choices (
    tag TEXT PRIMARY KEY,
    chosen INTEGER NOT NULL
) WITHOUT ROWID;
"#;

/// `auto_tags.source` of the tags from file and folder names (M37).
pub const NAME_SOURCE: &str = "name";

/// Version 2: how many screenshots a clip has (`shots`; every clip had 3 before), and `redo` (re-index asked for).
const TO_V2: &str = "
ALTER TABLE clips ADD COLUMN shots INTEGER NOT NULL DEFAULT 3;
ALTER TABLE clips ADD COLUMN redo INTEGER NOT NULL DEFAULT 0;
";

/// The clips to probe and screenshot (`?1` = the wanted number of screenshots): the new and changed ones, and those
/// that keep their old screenshots until the new ones are made (another number wanted, re-index).
pub const WAITING: &str =
    "missing = 0 AND (thumbs = 0 OR (thumbs = 1 AND (redo = 1 OR shots <> ?1)))";

/// Screenshot state of a clip (`clips.thumbs`).
pub const THUMBS_PENDING: i64 = 0;
pub const THUMBS_DONE: i64 = 1;
pub const THUMBS_FAILED: i64 = 2;

pub fn open(file: &Path) -> rusqlite::Result<Connection> {
    let mut c = Connection::open(file)?;
    c.pragma_update(None, "journal_mode", "WAL")?;
    c.pragma_update(None, "synchronous", "NORMAL")?;
    c.pragma_update(None, "foreign_keys", "ON")?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    let tx = c.transaction()?;
    tx.execute_batch(SCHEMA)?;
    let has_shots = tx
        .prepare("SELECT 1 FROM pragma_table_info('clips') WHERE name = 'shots'")?
        .exists([])?;
    if !has_shots {
        tx.execute_batch(TO_V2)?;
    }
    tx.pragma_update(None, "user_version", 2)?;
    tx.commit()?;
    Ok(c)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Root {
    pub id: i64,
    pub path: String,
}

pub fn roots(c: &Connection) -> rusqlite::Result<Vec<Root>> {
    let mut s = c.prepare("SELECT id, path FROM roots ORDER BY path COLLATE NOCASE")?;
    let rows = s.query_map([], |r| {
        Ok(Root {
            id: r.get(0)?,
            path: r.get(1)?,
        })
    })?;
    rows.collect()
}

/// One clip as the UI gets it (`GET /api/vlib/clips`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClipView {
    pub id: i64,
    pub root: Option<i64>,
    /// Folder relative to the root, `/` between names, `""` for the root itself.
    pub dir: String,
    pub name: String,
    pub path: String,
    pub size: i64,
    pub duration: Option<f64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub fps: Option<f64>,
    pub codec: Option<String>,
    pub alpha: bool,
    /// 0 waiting, 1 done, 2 failed.
    pub thumbs: i64,
    /// Screenshots it has (once `thumbs` is 1).
    pub shots: u32,
    /// Version of the screenshots (part of their URL).
    pub v: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub missing: bool,
    pub status: String,
    pub rating: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// The clip's tags (automatic + added − removed).
    pub tags: Vec<String>,
    /// Which of `tags` are automatic.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub auto: Vec<String>,
}

type TagMaps = (
    HashMap<i64, Vec<String>>,
    HashMap<i64, Vec<(String, Change)>>,
);

fn tag_maps(c: &Connection) -> rusqlite::Result<TagMaps> {
    let mut auto: HashMap<i64, Vec<String>> = HashMap::new();
    let mut s = c.prepare("SELECT clip, tag FROM auto_tags")?;
    for r in s.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (id, t) = r?;
        auto.entry(id).or_default().push(t);
    }
    let mut changes: HashMap<i64, Vec<(String, Change)>> = HashMap::new();
    let mut s = c.prepare("SELECT clip, tag, state FROM tags")?;
    for r in s.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })? {
        let (id, t, st) = r?;
        if let Some(ch) = Change::from_state(st) {
            changes.entry(id).or_default().push((t, ch));
        }
    }
    Ok((auto, changes))
}

fn effective_of(maps: &TagMaps, id: i64) -> (BTreeSet<String>, Vec<String>) {
    let auto = maps.0.get(&id).map(Vec::as_slice).unwrap_or(&[]);
    let changes = maps.1.get(&id).map(Vec::as_slice).unwrap_or(&[]);
    let tags = tags::effective(
        auto.iter().map(String::as_str),
        changes.iter().map(|(t, c)| (t.as_str(), *c)),
    );
    let auto_kept = auto.iter().filter(|t| tags.contains(*t)).cloned().collect();
    (tags, auto_kept)
}

pub fn clips(c: &Connection) -> rusqlite::Result<Vec<ClipView>> {
    let maps = tag_maps(c)?;
    let mut s = c.prepare(
        "SELECT id, root, dir, name, path, size, duration, width, height, fps, codec, alpha, thumbs, thumb_v,
                error, missing, status, rating, notes, shots
         FROM clips ORDER BY dir COLLATE NOCASE, name COLLATE NOCASE",
    )?;
    let rows = s.query_map([], |r| {
        Ok(ClipView {
            id: r.get(0)?,
            root: r.get(1)?,
            dir: r.get(2)?,
            name: r.get(3)?,
            path: r.get(4)?,
            size: r.get(5)?,
            duration: r.get(6)?,
            width: r.get(7)?,
            height: r.get(8)?,
            fps: r.get(9)?,
            codec: r.get(10)?,
            alpha: r.get::<_, i64>(11)? != 0,
            thumbs: r.get(12)?,
            v: r.get(13)?,
            error: r.get(14)?,
            missing: r.get::<_, i64>(15)? != 0,
            status: r.get(16)?,
            rating: r.get(17)?,
            notes: r.get(18)?,
            shots: r.get(19)?,
            tags: Vec::new(),
            auto: Vec::new(),
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        let mut v = r?;
        let (tags, auto) = effective_of(&maps, v.id);
        v.tags = tags.into_iter().collect();
        v.auto = auto;
        out.push(v);
    }
    Ok(out)
}

/// Sets or clears `tag` on each clip in `ids` (`want`), storing it as a change on top of its automatic tags.
pub fn set_tag(c: &Connection, ids: &[i64], tag: &str, want: bool) -> rusqlite::Result<()> {
    let mut is_auto = c.prepare_cached("SELECT 1 FROM auto_tags WHERE clip = ?1 AND tag = ?2")?;
    for &id in ids {
        let auto = is_auto.exists(params![id, tag])?;
        match tags::change_for(auto, want) {
            None => {
                c.execute(
                    "DELETE FROM tags WHERE clip = ?1 AND tag = ?2",
                    params![id, tag],
                )?;
            }
            Some(ch) => {
                c.execute(
                    "INSERT INTO tags (clip, tag, state) VALUES (?1, ?2, ?3)
                     ON CONFLICT (clip, tag) DO UPDATE SET state = excluded.state",
                    params![id, tag, ch.state()],
                )?;
            }
        }
    }
    Ok(())
}

/// The clips that have `tag` (automatic + added − removed).
pub fn clips_with(c: &Connection, tag: &str) -> rusqlite::Result<Vec<i64>> {
    let mut s = c.prepare(
        "SELECT clip FROM auto_tags WHERE tag = ?1
           AND clip NOT IN (SELECT clip FROM tags WHERE tag = ?1 AND state = -1)
         UNION SELECT clip FROM tags WHERE tag = ?1 AND state = 1",
    )?;
    let rows = s.query_map([tag], |r| r.get(0))?;
    rows.collect()
}

/// Every clip's id, folder and file name.
pub fn names(c: &Connection) -> rusqlite::Result<Vec<(i64, String, String)>> {
    let mut s = c.prepare("SELECT id, dir, name FROM clips")?;
    let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    rows.collect()
}

/// The user's choices of name tags: tag → chosen.
pub fn name_choices(c: &Connection) -> rusqlite::Result<HashMap<String, bool>> {
    let mut s = c.prepare("SELECT tag, chosen FROM name_tag_choices")?;
    let rows = s.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0))
    })?;
    rows.collect()
}

pub fn set_name_choices(c: &Connection, choices: &[(String, bool)]) -> rusqlite::Result<()> {
    let mut s = c.prepare_cached(
        "INSERT INTO name_tag_choices (tag, chosen) VALUES (?1, ?2)
         ON CONFLICT (tag) DO UPDATE SET chosen = excluded.chosen",
    )?;
    for (t, on) in choices {
        s.execute(params![t, i64::from(*on)])?;
    }
    Ok(())
}

/// Replaces the name tags: each clip gets those of `per_clip` that are chosen. Returns how many clips have one.
pub fn put_name_tags(
    c: &Connection,
    per_clip: &HashMap<i64, BTreeSet<String>>,
    chosen: &HashMap<String, bool>,
) -> rusqlite::Result<usize> {
    c.execute("DELETE FROM auto_tags WHERE source = ?1", [NAME_SOURCE])?;
    let mut s = c.prepare_cached(
        "INSERT OR IGNORE INTO auto_tags (clip, tag, score, source) VALUES (?1, ?2, 1.0, ?3)",
    )?;
    let mut n = 0;
    for (id, tags) in per_clip {
        let mut any = false;
        for t in tags.iter().filter(|t| chosen.get(*t) == Some(&true)) {
            s.execute(params![id, t, NAME_SOURCE])?;
            any = true;
        }
        n += usize::from(any);
    }
    Ok(n)
}

pub fn exists(c: &Connection, id: i64) -> rusqlite::Result<bool> {
    c.query_row("SELECT 1 FROM clips WHERE id = ?1", [id], |_| Ok(()))
        .optional()
        .map(|r| r.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(c: &Connection, path: &str) -> i64 {
        c.execute(
            "INSERT INTO clips (path, root, dir, name, size, mtime, added) VALUES (?1, 1, '', ?1, 1, 1, 0)",
            [path],
        )
        .unwrap();
        c.last_insert_rowid()
    }

    #[test]
    fn a_version_1_store_gets_the_new_columns() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("t.db");
        {
            let c = Connection::open(&file).unwrap();
            let v1 = SCHEMA
                .replace("    shots INTEGER NOT NULL DEFAULT 3,\n", "")
                .replace("    redo INTEGER NOT NULL DEFAULT 0,\n", "");
            assert!(!v1.contains("shots") && !v1.contains("redo"));
            c.execute_batch(&v1).unwrap();
            clip(&c, "a.mov");
        }
        for _ in 0..2 {
            let c = open(&file).unwrap();
            let all = clips(&c).unwrap();
            assert_eq!((all.len(), all[0].shots), (1, 3));
            let v: i64 = c
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .unwrap();
            assert_eq!(v, 2);
        }
    }

    #[test]
    fn tags_by_hand_on_top_of_auto_tags() {
        let dir = tempfile::tempdir().unwrap();
        let c = open(&dir.path().join("t.db")).unwrap();
        let (a, b) = (clip(&c, "a.mov"), clip(&c, "b.mov"));
        c.execute(
            "INSERT INTO auto_tags VALUES (?1, 'face', 0.9, 'yunet'), (?2, 'face', 0.8, 'yunet')",
            [a, b],
        )
        .unwrap();
        set_tag(&c, &[a, b], "tunnel", true).unwrap();
        set_tag(&c, &[a], "face", false).unwrap();
        let all = clips(&c).unwrap();
        assert_eq!(all[0].tags, ["tunnel"]);
        assert!(all[0].auto.is_empty());
        assert_eq!(all[1].tags, ["face", "tunnel"]);
        assert_eq!(all[1].auto, ["face"]);
        assert_eq!(clips_with(&c, "face").unwrap(), [b]);
        // Adding the auto tag back drops the change instead of storing +1.
        set_tag(&c, &[a], "face", true).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM tags WHERE tag = 'face'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(n, 0);
        // Deleting a clip deletes its tags.
        c.execute("DELETE FROM clips WHERE id = ?1", [a]).unwrap();
        assert_eq!(clips_with(&c, "tunnel").unwrap(), [b]);
    }

    #[test]
    fn name_tags_are_replaced_as_chosen_and_changes_by_hand_stay() {
        let dir = tempfile::tempdir().unwrap();
        let c = open(&dir.path().join("t.db")).unwrap();
        let (a, b) = (clip(&c, "a.mov"), clip(&c, "b.mov"));
        let per_clip: HashMap<i64, BTreeSet<String>> = [
            (a, ["neon", "artist:x"].map(String::from).into()),
            (b, ["neon", "tunnel"].map(String::from).into()),
        ]
        .into();
        set_name_choices(
            &c,
            &[
                ("neon".into(), true),
                ("artist:x".into(), true),
                ("tunnel".into(), false),
            ],
        )
        .unwrap();
        assert_eq!(
            put_name_tags(&c, &per_clip, &name_choices(&c).unwrap()).unwrap(),
            2
        );
        set_tag(&c, &[a], "neon", false).unwrap(); // removed by hand
        set_name_choices(&c, &[("tunnel".into(), true), ("artist:x".into(), false)]).unwrap();
        put_name_tags(&c, &per_clip, &name_choices(&c).unwrap()).unwrap();
        let all = clips(&c).unwrap();
        assert!(
            all[0].tags.is_empty(),
            "neon stays removed, artist:x not chosen any more: {:?}",
            all[0].tags
        );
        assert_eq!(all[1].tags, ["neon", "tunnel"]);
    }
}
