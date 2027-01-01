//! Tags from file and folder names (SPEC §19.1, M37). Pure: the clips' folders and names go in, tags per clip and
//! counts come out.
//!
//! - **Artlist** files, `<id>_<title>_By_<artist>[_By_<artist>…]_Artlist_<res>`: `source:artlist`, one
//!   `artist:<name>` per `_By_`, and the words of the title.
//! - A folder whose name is an artist's (`thomas_gellert`): that `artist:` tag (artists come from the Artlist names).
//! - `3_Resolume Buy/<Pack>_DXV…`: `source:resolume` and `pack:<pack>`; their files are named after the pack.
//! - Every other folder and file name: its words.
//!
//! Words: split at anything that is not a letter or digit and at camelCase, lower case, plurals merged (`glitches`
//! → `glitch`), without words under 3 letters, words with digits, [`STOP`] words, and the clip's own artist and
//! pack names.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;

/// Words that say nothing about a clip: filler, formats, encoder settings.
pub const STOP: &[&str] = &[
    "the",
    "and",
    "for",
    "with",
    "from",
    "into",
    "onto",
    "over",
    "this",
    "that",
    "all",
    "are",
    "its",
    "your",
    "new",
    "final",
    "copy",
    "loop",
    "looped",
    "looping",
    "seamless",
    "clip",
    "video",
    "vjs",
    "pack",
    "mov",
    "mp4",
    "avi",
    "mkv",
    "webm",
    "wmv",
    "m4v",
    "hap",
    "dxv",
    "prores",
    "hevc",
    "png",
    "jpg",
    "gif",
    "version",
    "ver",
    "edit",
    "render",
    "master",
    "export",
    "untitled",
    "file",
    "folder",
    "fps",
    "sec",
    "part",
    "background",
    "stock",
    "footage",
    "buy",
    "normal",
    "quality",
    "alpha",
    "low",
    "high",
    "artlist",
    "resolume",
    "looking",
    "across",
    "org",
];

/// Shown as chosen at first for a word tag from this many clips on; artists, sources and packs always.
pub const WORD_MIN_CLIPS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Source,
    Artist,
    Pack,
    Word,
}

/// A tag the names suggest, with how many clips would get it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Suggestion {
    pub tag: String,
    pub kind: Kind,
    pub clips: usize,
}

/// What the names say about a set of clips.
#[derive(Debug, Default)]
pub struct Analysis {
    pub per_clip: HashMap<i64, BTreeSet<String>>,
}

impl Analysis {
    /// Every tag once, most clips first (then by name); artists, sources and packs before words of the same count.
    pub fn suggestions(&self) -> Vec<Suggestion> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for tags in self.per_clip.values() {
            for t in tags {
                *counts.entry(t).or_default() += 1;
            }
        }
        let mut out: Vec<Suggestion> = counts
            .into_iter()
            .map(|(tag, clips)| Suggestion {
                tag: tag.to_owned(),
                kind: kind_of(tag),
                clips,
            })
            .collect();
        out.sort_by(|a, b| {
            b.clips
                .cmp(&a.clips)
                .then(a.kind.cmp(&b.kind))
                .then(a.tag.cmp(&b.tag))
        });
        out
    }
}

pub fn kind_of(tag: &str) -> Kind {
    match tag.split_once(':').map(|(g, _)| g) {
        Some("source") => Kind::Source,
        Some("artist") => Kind::Artist,
        Some("pack") => Kind::Pack,
        _ => Kind::Word,
    }
}

/// `dir`: the folder relative to the library folder, `/` between names; `name`: the file name.
pub fn analyse<'a>(clips: impl IntoIterator<Item = (i64, &'a str, &'a str)> + Clone) -> Analysis {
    // First the artists, so that their folders are known wherever they are.
    let mut artists: HashMap<String, String> = HashMap::new();
    for (_, _, name) in clips.clone() {
        if let Some(a) = artlist(stem(name)) {
            for n in a.artists {
                artists.insert(squash(&n), n);
            }
        }
    }
    let mut per_clip = HashMap::new();
    for (id, dir, name) in clips {
        per_clip.insert(id, clip_tags(dir, name, &artists));
    }
    Analysis { per_clip }
}

fn clip_tags(dir: &str, name: &str, artists: &HashMap<String, String>) -> BTreeSet<String> {
    let mut tags = BTreeSet::new();
    let stem = stem(name);
    let parts: Vec<&str> = dir.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    let mut texts: Vec<&str> = Vec::new();
    let mut own: BTreeSet<String> = BTreeSet::new();
    match artlist(stem) {
        Some(a) => {
            tags.insert("source:artlist".to_owned());
            for n in &a.artists {
                own.extend(words(n));
                tags.insert(format!("artist:{n}"));
            }
            texts.push(a.title);
        }
        None => texts.push(stem),
    }
    let resolume = parts
        .first()
        .is_some_and(|p| p.to_lowercase().starts_with("3_resolume"));
    for (i, p) in parts.iter().enumerate() {
        if let Some(n) = artists.get(&squash(p)) {
            own.extend(words(n));
            tags.insert(format!("artist:{n}"));
        } else if resolume && i == 0 {
            tags.insert("source:resolume".to_owned());
        } else if resolume && i == 1 {
            let pack = pack_name(p);
            // The pack's files are named after it (`NeonRoom_01`): no words from them.
            if squash(stem).starts_with(&squash(&pack)) {
                texts.retain(|t| *t != stem);
            }
            tags.insert(format!("pack:{}", pack.to_lowercase()));
        } else {
            texts.push(p);
        }
    }
    for t in texts {
        for w in words(t) {
            if !own.contains(&w) {
                tags.insert(w);
            }
        }
    }
    tags.into_iter()
        .filter_map(|t| super::tags::normalise(&t))
        .collect()
}

struct Artlist<'a> {
    title: &'a str,
    artists: Vec<String>,
}

/// `<id>_<title>_By_<a>[_By_<b>]_Artlist[_<res>]`.
fn artlist(stem: &str) -> Option<Artlist<'_>> {
    let (head, _) = stem.rsplit_once("_Artlist")?;
    let (id, rest) = head.split_once('_')?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut pieces = rest.split("_By_");
    let title = pieces.next()?;
    let artists: Vec<String> = pieces
        .map(|a| {
            a.replace(['_', '-'], " ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        })
        .filter(|a| !a.is_empty())
        .collect();
    (!artists.is_empty()).then_some(Artlist { title, artists })
}

/// `NeonRoom_DXV_720p` → `NeonRoom`.
fn pack_name(folder: &str) -> String {
    let upper = folder.to_uppercase();
    let cut = ["_DXV", "_HAP", " DXV", " HAP"]
        .iter()
        .filter_map(|m| upper.find(m))
        .min()
        .unwrap_or(folder.len());
    folder[..cut].replace('_', " ").trim().to_owned()
}

fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((s, ext)) if (2..=4).contains(&ext.len()) && !s.is_empty() => s,
        _ => name,
    }
}

/// Letters and digits only, lower case: `Thomas_Gellert` and `thomas gellert` are the same.
fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The words of a name, as described in the module comment.
pub fn words(s: &str) -> Vec<String> {
    let mut spaced = String::with_capacity(s.len() + 8);
    let mut prev: Option<char> = None;
    for c in s.chars() {
        if let Some(p) = prev {
            if p.is_lowercase() && c.is_uppercase() {
                spaced.push(' ');
            }
        }
        spaced.push(c);
        prev = Some(c);
    }
    spaced
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !w.chars().any(|c| c.is_ascii_digit()))
        .filter(|w| !STOP.contains(&w.as_str()))
        .map(|w| singular(&w))
        .filter(|w| !STOP.contains(&w.as_str()))
        .collect()
}

fn singular(w: &str) -> String {
    let n = w.chars().count();
    if n > 4 && w.ends_with("ies") {
        return format!("{}y", &w[..w.len() - 3]);
    }
    if n > 4
        && ["ches", "shes", "xes", "sses"]
            .iter()
            .any(|e| w.ends_with(e))
    {
        return w[..w.len() - 2].to_owned();
    }
    if n > 3 && w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") && !w.ends_with("is") {
        return w[..w.len() - 1].to_owned();
    }
    w.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(dir: &str, name: &str) -> Vec<String> {
        let a = analyse([(1, dir, name)]);
        a.per_clip[&1].iter().cloned().collect()
    }

    #[test]
    fn artlist_names_give_source_artists_and_title_words() {
        assert_eq!(
            tags(
                "background_dark",
                "608264_Flashing Lights Looking At Camera_By_Thomas_Gellert_Artlist_5K.mov"
            ),
            [
                "artist:thomas gellert",
                "camera",
                "dark",
                "flashing",
                "light",
                "source:artlist"
            ]
        );
        let two = tags(
            "kammgarn_overlays",
            "6051681_Loop Laser Pillars_By_Moving-Art_By_Lior_Sadeh_Artlist_4K.mov",
        );
        assert!(
            two.contains(&"artist:moving art".to_owned())
                && two.contains(&"artist:lior sadeh".to_owned())
        );
        assert!(two.contains(&"laser".to_owned()) && two.contains(&"pillar".to_owned()));
        assert!(
            !two.iter()
                .any(|t| t == "art" || t == "moving" || t == "sadeh"),
            "{two:?}"
        );
    }

    #[test]
    fn an_artists_folder_is_that_artist_and_its_words_are_not_words() {
        let a = analyse([
            (1, "x", "1_Tunnel_By_Roma_Black_Artlist_4K.mov"),
            (2, "roma_black/the_witch", "Witch Dance.mov"),
            (3, "misc", "Black Smoke.mov"),
        ]);
        let t = |id| a.per_clip[&id].iter().cloned().collect::<Vec<_>>();
        assert_eq!(t(2), ["artist:roma black", "dance", "witch"]);
        assert_eq!(
            t(3),
            ["black", "misc", "smoke"],
            "black stays a word elsewhere"
        );
    }

    #[test]
    fn resolume_packs_are_a_source_and_a_pack_without_file_words() {
        assert_eq!(
            tags("3_Resolume Buy/NeonRoom_DXV_720p", "NeonRoom_01.mov"),
            ["pack:neonroom", "source:resolume"]
        );
        assert_eq!(
            tags("3_Resolume Buy/MNMLv2_DXV_720p", "Grid Lines.mov"),
            ["grid", "line", "pack:mnmlv2", "source:resolume"]
        );
    }

    #[test]
    fn words_split_camel_case_merge_plurals_and_drop_noise() {
        assert_eq!(words("GlitchesAndNoise_v2 4K"), ["glitch", "noise"]);
        assert_eq!(
            words("Cities_abyss bus crosses"),
            ["city", "abyss", "bus", "cross"]
        );
        assert_eq!(
            words("x1 DXV Normal Quality No Alpha acea5456"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn suggestions_count_clips_most_first() {
        let a = analyse([
            (1, "neon", "a.mov"),
            (2, "neon", "b.mov"),
            (3, "glitch", "c.mov"),
        ]);
        let s = a.suggestions();
        assert_eq!(
            (s[0].tag.as_str(), s[0].clips, s[0].kind),
            ("neon", 2, Kind::Word)
        );
        assert_eq!(s.len(), 2);
    }
}
