//! Tag rules of the Video Library (SPEC §19): normal form, and a clip's tags from the automatic ones and the
//! user's changes. Pure.

use std::collections::BTreeSet;

/// Longest tag, in characters.
pub const MAX_TAG: usize = 64;

/// The normal form of a tag: lower case, trimmed, inner spaces collapsed, no spaces around the group's `:`.
/// `None` for an empty tag or a group without a name (`mood:`).
pub fn normalise(raw: &str) -> Option<String> {
    let lower = raw.trim().to_lowercase();
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let tag = match lower.split_once(':') {
        Some((group, name)) => {
            let (group, name) = (words(group), words(name));
            if name.is_empty() {
                return None;
            }
            if group.is_empty() {
                name
            } else {
                format!("{group}:{name}")
            }
        }
        None => words(&lower),
    };
    if tag.is_empty() {
        return None;
    }
    Some(
        tag.chars()
            .take(MAX_TAG)
            .collect::<String>()
            .trim()
            .to_owned(),
    )
}

/// A user's change to one tag of one clip, as stored (`tags.state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Added by hand (`+1`).
    Added,
    /// An automatic tag the user removed (`-1`).
    Removed,
}

impl Change {
    pub fn state(self) -> i64 {
        match self {
            Change::Added => 1,
            Change::Removed => -1,
        }
    }

    pub fn from_state(s: i64) -> Option<Change> {
        match s {
            1 => Some(Change::Added),
            -1 => Some(Change::Removed),
            _ => None,
        }
    }
}

/// A clip's tags: the automatic ones, plus those added, minus those removed by hand.
pub fn effective<'a>(
    auto: impl IntoIterator<Item = &'a str>,
    changes: impl IntoIterator<Item = (&'a str, Change)>,
) -> BTreeSet<String> {
    let mut tags: BTreeSet<String> = auto.into_iter().map(str::to_owned).collect();
    for (t, c) in changes {
        match c {
            Change::Added => {
                tags.insert(t.to_owned());
            }
            Change::Removed => {
                tags.remove(t);
            }
        }
    }
    tags
}

/// What to store for `tag` on a clip so that it has (`want`) or lacks it: `Some(change)` = that row,
/// `None` = no row. `auto`: whether the tag is one of the clip's automatic tags.
pub fn change_for(auto: bool, want: bool) -> Option<Change> {
    match (auto, want) {
        (true, true) | (false, false) => None,
        (false, true) => Some(Change::Added),
        (true, false) => Some(Change::Removed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_form() {
        assert_eq!(normalise("  Eyes "), Some("eyes".into()));
        assert_eq!(normalise("Light   Tunnel"), Some("light tunnel".into()));
        assert_eq!(
            normalise(" Mood : Dark  Blue"),
            Some("mood:dark blue".into())
        );
        assert_eq!(normalise(":eyes"), Some("eyes".into()));
        assert_eq!(normalise("mood:"), None);
        assert_eq!(normalise("   "), None);
        assert_eq!(normalise(&"x".repeat(100)).unwrap().len(), MAX_TAG);
    }

    #[test]
    fn user_changes_lie_on_top_of_auto_tags() {
        let t = effective(
            ["face", "dark"],
            [("dark", Change::Removed), ("tunnel", Change::Added)],
        );
        assert_eq!(t.into_iter().collect::<Vec<_>>(), ["face", "tunnel"]);
        assert_eq!(change_for(true, false), Some(Change::Removed));
        assert_eq!(change_for(false, true), Some(Change::Added));
        assert_eq!(change_for(true, true), None);
        assert_eq!(change_for(false, false), None);
    }
}
