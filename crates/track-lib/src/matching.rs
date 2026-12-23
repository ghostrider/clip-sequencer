//! Which library entry a DJ deck's track is (SPEC §17, strongest rule first).

use crate::model::{Entry, Source};

/// A deck's track as the DJ system reports it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeckTrack {
    /// The source this track would be in an entry (`Engine { uri }` or `Tcnet { media, track_id }`).
    pub source: Option<Source>,
    pub title: String,
    pub artist: String,
    /// 0 if unknown.
    pub length_s: f64,
}

/// How an entry was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    /// The entry has this exact source (a link made by hand, or an earlier match that was saved).
    Source,
    /// The Engine URI's file name is the file name of the entry's audio.
    FileName,
    /// Title, artist and duration (±1 s).
    Names,
}

/// Same key; offsets don't matter. A TCNet ID without its media only matches the identical source.
fn same_source(a: &Source, b: &Source) -> bool {
    match (a, b) {
        (Source::Engine { uri: x, .. }, Source::Engine { uri: y, .. }) => x == y,
        (
            Source::Tcnet {
                media: m1,
                track_id: t1,
                ..
            },
            Source::Tcnet {
                media: m2,
                track_id: t2,
                ..
            },
        ) => t1 == t2 && m1 == m2,
        (Source::File { path: x, .. }, Source::File { path: y, .. }) => x == y,
        _ => false,
    }
}

/// Last path element of a path or URI, percent-decoded, lower case ("" if none).
fn file_name(p: &str) -> String {
    let last = p.rsplit(['/', '\\']).next().unwrap_or("");
    decode(last).to_lowercase()
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// For comparing names: lower case, runs of whitespace as one space, trimmed.
pub fn normalise(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Title and artist of a deck track, normalised. A player without tags shows the file name as the title
/// ("Five Seven - Move.wav", no artist): then the extension goes and the name splits like at import.
/// Only the file extension is dropped, never a mix suffix.
fn deck_names(deck: &DeckTrack) -> (String, String) {
    let ext = |x: &str| (1..=4).contains(&x.len()) && x.bytes().all(|c| c.is_ascii_alphanumeric());
    if deck.artist.trim().is_empty() {
        if let Some((stem, _)) = deck
            .title
            .rsplit_once('.')
            .filter(|(s, x)| !s.is_empty() && ext(x))
        {
            let (a, t) = crate::names_from_file(stem);
            return (normalise(&t), normalise(&a));
        }
    }
    (normalise(&deck.title), normalise(&deck.artist))
}

/// The entry the deck's track is, by the strongest rule that finds one (the first entry on a tie).
pub fn find<'a, I>(entries: I, deck: &DeckTrack) -> Option<(&'a Entry, Match)>
where
    I: IntoIterator<Item = &'a Entry>,
    I::IntoIter: Clone,
{
    let entries = entries.into_iter();
    if let Some(src) = &deck.source {
        if let Some(e) = entries
            .clone()
            .find(|e| e.sources.iter().any(|s| same_source(s, src)))
        {
            return Some((e, Match::Source));
        }
        if let Source::Engine { uri, .. } = src {
            let name = file_name(uri);
            // Only URIs that end in a file name with an extension (not "streaming://…/Track/123").
            if name
                .rsplit_once('.')
                .is_some_and(|(b, x)| !b.is_empty() && !x.is_empty())
            {
                if let Some(e) = entries.clone().find(|e| {
                    e.sources
                        .iter()
                        .any(|s| matches!(s, Source::File { path, .. } if file_name(path) == name))
                }) {
                    return Some((e, Match::FileName));
                }
            }
        }
    }
    let (t, a) = deck_names(deck);
    if t.is_empty() {
        return None;
    }
    entries
        .clone()
        .find(|e| {
            normalise(&e.title) == t
                && normalise(&e.artist) == a
                && deck.length_s > 0.0
                && e.duration_s > 0.0
                && (deck.length_s - e.duration_s).abs() <= 1.0
        })
        .map(|e| (e, Match::Names))
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn entry(n: u128, title: &str, artist: &str, dur: f64, sources: Vec<Source>) -> Entry {
        let mut e = Entry::new(Uuid::from_u128(n));
        e.title = title.into();
        e.artist = artist.into();
        e.duration_s = dur;
        e.sources = sources;
        e
    }

    fn lib() -> Vec<Entry> {
        vec![
            entry(
                1,
                "Move",
                "Five Seven",
                300.0,
                vec![Source::File {
                    path: "C:/Music/Five Seven - Move.wav".into(),
                    hash: None,
                    beat_offset: 0,
                }],
            ),
            entry(
                2,
                "Easy",
                "Danny Shields",
                200.0,
                vec![
                    Source::Engine {
                        uri: "streaming://Beatport%20LINK/Track/42".into(),
                        beat_offset: 1,
                    },
                    Source::Tcnet {
                        media: None,
                        track_id: 7,
                        beat_offset: 0,
                    },
                ],
            ),
        ]
    }

    fn deck(source: Option<Source>, title: &str, artist: &str, len: f64) -> DeckTrack {
        DeckTrack {
            source,
            title: title.into(),
            artist: artist.into(),
            length_s: len,
        }
    }

    fn id(r: Option<(&Entry, Match)>) -> Option<(u128, Match)> {
        r.map(|(e, m)| (e.id.as_u128(), m))
    }

    #[test]
    fn by_source() {
        let l = lib();
        let uri = Source::Engine {
            uri: "streaming://Beatport%20LINK/Track/42".into(),
            beat_offset: 0,
        };
        assert_eq!(
            id(find(&l, &deck(Some(uri), "", "", 0.0))),
            Some((2, Match::Source))
        );
        let tc = Source::Tcnet {
            media: None,
            track_id: 7,
            beat_offset: 3,
        };
        assert_eq!(
            id(find(&l, &deck(Some(tc), "", "", 0.0))),
            Some((2, Match::Source))
        );
        let other_media = Source::Tcnet {
            media: Some("usb1".into()),
            track_id: 7,
            beat_offset: 0,
        };
        assert_eq!(id(find(&l, &deck(Some(other_media), "", "", 0.0))), None);
    }

    #[test]
    fn by_file_name() {
        let l = lib();
        let uri = Source::Engine {
            uri: "file:///media/SD/Music/five%20seven%20-%20MOVE.wav".into(),
            beat_offset: 0,
        };
        assert_eq!(
            id(find(&l, &deck(Some(uri), "", "", 0.0))),
            Some((1, Match::FileName))
        );
        let streaming = Source::Engine {
            uri: "streaming://Beatport%20LINK/Track/99".into(),
            beat_offset: 0,
        };
        assert_eq!(id(find(&l, &deck(Some(streaming), "", "", 0.0))), None);
    }

    #[test]
    fn by_names() {
        let l = lib();
        assert_eq!(
            id(find(&l, &deck(None, " move ", "FIVE  seven", 300.8))),
            Some((1, Match::Names))
        );
        assert_eq!(id(find(&l, &deck(None, "Move", "Five Seven", 301.5))), None);
        assert_eq!(id(find(&l, &deck(None, "Move", "Five Seven", 0.0))), None);
        assert_eq!(id(find(&l, &deck(None, "", "", 300.0))), None);
        // A Denon player shows an untagged file by its name (probe on the GO+).
        assert_eq!(
            id(find(&l, &deck(None, "Five Seven - Move.wav", "", 300.0))),
            Some((1, Match::Names))
        );
        assert_eq!(
            id(find(
                &l,
                &deck(None, "Five Seven - Move (Edit).wav", "", 300.0)
            )),
            None
        );
        assert_eq!(id(find(&l, &deck(None, "Mr. Move", "", 300.0))), None);
    }

    #[test]
    fn by_player_path() {
        // StageLinQ TrackName of a local file (no TrackUri): its path on the player.
        let l = lib();
        let uri = Source::Engine {
            uri: "/media/9C33-6BBD/Five Seven - Move.wav".into(),
            beat_offset: 0,
        };
        assert_eq!(
            id(find(
                &l,
                &deck(Some(uri), "Five Seven - Move.wav", "", 115.0)
            )),
            Some((1, Match::FileName))
        );
    }

    #[test]
    fn decodes_percent() {
        assert_eq!(decode("a%20b%zz%2"), "a b%zz%2");
        assert_eq!(decode("%C3%A4%ä"), "ä%ä"); // no panic on a multi-byte char after %
        assert_eq!(file_name("C:\\x\\Y.WAV"), "y.wav");
    }
}
