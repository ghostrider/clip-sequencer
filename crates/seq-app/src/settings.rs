//! User settings from the Preferences dialog, saved as `<data-dir>/settings.json`. Command-line
//! flags win over them for the run they are given in.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// At most this many saved themes.
pub const MAX_CUSTOM_THEMES: usize = 50;

/// A colour theme the user saved in Preferences (SPEC §9.7). The UI owns the meaning: `base` names a
/// built-in theme (its corners and label style), `colors` maps token names (`bg`, `accent`, …) to
/// `#RRGGBB`/`#RRGGBBAA`, `fonts` maps text roles (`ui`, `label`, `head`, `mono`) to font ids. The app
/// only checks the shape, so a newer UI can add tokens without an app change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomTheme {
    pub id: String,
    pub name: String,
    pub base: String,
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    #[serde(default)]
    pub fonts: BTreeMap<String, String>,
}

/// A lower-case letter, then lower-case letters, digits and `-`; 1..=max characters.
fn is_key(s: &str, max: usize) -> bool {
    s.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && s.len() <= max
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_hex_color(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() == 7 || b.len() == 9) && b[0] == b'#' && b[1..].iter().all(u8::is_ascii_hexdigit)
}

impl CustomTheme {
    /// Checks the shape and trims the name. Saved themes' ids start with `custom-`, so they never
    /// collide with a built-in theme.
    pub fn validated(mut self) -> Result<CustomTheme, String> {
        if !is_key(&self.id, 64) || !self.id.starts_with("custom-") {
            return Err(format!("invalid theme id {:?}", self.id));
        }
        self.name = self.name.trim().to_owned();
        if self.name.is_empty() || self.name.chars().count() > 64 {
            return Err("a theme name needs 1 to 64 characters".into());
        }
        if !is_key(&self.base, 32) {
            return Err(format!("invalid base theme {:?}", self.base));
        }
        if self.colors.len() > 128 || self.fonts.len() > 16 {
            return Err("too many theme entries".into());
        }
        for (k, v) in &self.colors {
            if !is_key(k, 32) || !is_hex_color(v) {
                return Err(format!("invalid colour {k:?} = {v:?}"));
            }
        }
        for (k, v) in &self.fonts {
            if !is_key(k, 32) || !is_key(v, 64) {
                return Err(format!("invalid font {k:?} = {v:?}"));
            }
        }
        Ok(self)
    }
}

/// Checks a theme id sent by the UI (built-in or saved).
pub fn valid_theme_id(id: &str) -> bool {
    is_key(id, 64)
}

/// Where the clock comes from (SPEC §3, §3.1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum ClockSourceKind {
    /// MIDI clock on `midi_port`.
    #[default]
    Midi,
    /// Ticks made by the app at Resolume's tempo.
    Resolume,
    /// The beat of what the DJ's decks play (SPEC §18).
    Decks,
    /// The Ableton Link session's tempo and 16-beat phase (SPEC §18).
    Link,
}

impl ClockSourceKind {
    fn is_midi(&self) -> bool {
        *self == Self::Midi
    }
}

/// How far the clock goes out ahead of each source, in ms (negative: after it), SPEC §18.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockShifts {
    pub midi: i32,
    pub resolume: i32,
    pub decks: i32,
    pub link: i32,
}

impl ClockShifts {
    pub fn get(&self, source: ClockSourceKind) -> i32 {
        match source {
            ClockSourceKind::Midi => self.midi,
            ClockSourceKind::Resolume => self.resolume,
            ClockSourceKind::Decks => self.decks,
            ClockSourceKind::Link => self.link,
        }
    }
    pub fn set(&mut self, source: ClockSourceKind, ms: i32) {
        let ms = ms.clamp(-beat_clock::MAX_SHIFT_MS, beat_clock::MAX_SHIFT_MS);
        *match source {
            ClockSourceKind::Midi => &mut self.midi,
            ClockSourceKind::Resolume => &mut self.resolume,
            ClockSourceKind::Decks => &mut self.decks,
            ClockSourceKind::Link => &mut self.link,
        } = ms;
    }
}

/// Where the clock goes besides the sequencer; all of them at once if wanted (SPEC §18).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockOutputs {
    /// MIDI output ports.
    pub midi: Vec<String>,
    /// Press Resolume's Resync when its 16-beat count is off.
    pub resync: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Clock source chosen in Preferences (default MIDI).
    #[serde(default, skip_serializing_if = "ClockSourceKind::is_midi")]
    pub clock_source: ClockSourceKind,
    /// MIDI input carrying the clock (substring of the port name, like `--midi-port`).
    #[serde(default)]
    pub midi_port: Option<String>,
    /// Resolume's plugin folder for the FFGL plugin, chosen in the install dialog (`None` = the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ffgl_dir: Option<PathBuf>,
    /// Colour theme chosen in Preferences (`None` = the default theme).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// Themes the user saved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_themes: Vec<CustomTheme>,
    /// Editor guide lines every 8, 16 or 32 bars (SPEC §9.3); `None` = off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guide_lines: Option<u32>,
    /// Check for updates at start-up (SPEC §15); `None` = on (the default), `Some(false)` = off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_check: Option<bool>,
    /// Preferences → Log debug messages: the app's own DEBUG records go to the Console tab and the log file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub debug_log: bool,
    /// Preferences → Remote: the UI server listens on every network interface, not only 127.0.0.1, so other
    /// computers can open the UI (no password; SPEC §12.2). Applies at the next start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remote_ui: bool,
    /// A version the user chose to skip at the start-up question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_skipped: Option<String>,
    /// Recording (SPEC §7.9): clicks snap to this many sixteenths (1, 2 or 4); `None` = 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_quantize: Option<u32>,
    /// Recording: clicks are taken as this many ms earlier (positive: they arrive late).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub record_latency_ms: i32,
    /// Decks tab: the DJ system Connect starts (default off). Nothing is sent on the network before Connect.
    #[serde(default, skip_serializing_if = "is_off")]
    pub deck_source: deck_link::SourceKind,
    /// Decks tab, Pioneer: the player number we announce as on Pro DJ Link to read the players' media (1..6;
    /// `None`: 6). It must be free on the DJ's network.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prolink_player: Option<u8>,
    /// Decks tab, Pioneer (Pro DJ Link): announce as player [`Self::prolink_player`], not as the PRO DJ LINK Bridge
    /// (the default: then the mixer sends its channel faders too).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prolink_as_player: bool,
    /// Deck clock: the deck that leads (`None`: the dominant one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock_deck: Option<u8>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub clock_shift_ms: ClockShifts,
    #[serde(default, skip_serializing_if = "is_default")]
    pub clock_out: ClockOutputs,
    /// Video Library (SPEC §19): ffmpeg set by hand (the file or its folder); `None` = found on PATH.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ffmpeg_path: Option<PathBuf>,
    /// Video Library: screenshots per clip (1–12); `None` = 3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vlib_shots: Option<u32>,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

fn is_off(v: &deck_link::SourceKind) -> bool {
    *v == deck_link::SourceKind::Off
}

fn is_zero(v: &i32) -> bool {
    *v == 0
}

/// Recording quantize steps (sixteenths) and the latency range (ms), SPEC §7.9.
pub const RECORD_QUANTIZE: [u32; 3] = [1, 2, 4];
pub const MAX_RECORD_LATENCY_MS: i32 = 500;

/// Bar counts the editor's guide lines can use (SPEC §9.3).
pub const GUIDE_LINES: [u32; 3] = [8, 16, 32];

/// Serialises read-modify-write of the settings file (Preferences, FFGL dialog, theme commands).
static UPDATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Settings {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("settings.json")
    }

    /// The saved settings; defaults if there are none (or they cannot be read, which is logged).
    pub fn load(data_dir: &Path) -> Settings {
        let path = Self::path(data_dir);
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                log::warn!("{}: {e}; using default settings", path.display());
                Settings::default()
            }),
            Err(_) => Settings::default(),
        }
    }

    /// Loads, changes and saves the settings under a lock, so concurrent changes do not undo each
    /// other. Blocking: call it from `spawn_blocking`. Returns what was saved.
    pub fn update<E: From<std::io::Error>>(
        data_dir: &Path,
        change: impl FnOnce(&mut Settings) -> Result<(), E>,
    ) -> Result<Settings, E> {
        let _guard = UPDATE.lock().unwrap_or_else(|e| e.into_inner());
        let mut settings = Settings::load(data_dir);
        change(&mut settings)?;
        settings.save(data_dir)?;
        Ok(settings)
    }

    /// Writes atomically (temp file, then rename).
    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(data_dir)?;
        let path = Self::path(data_dir);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(dir.path()), Settings::default());
        let s = Settings {
            clock_source: ClockSourceKind::Resolume,
            midi_port: Some("Default App Loopback (B)".into()),
            ffgl_dir: Some(PathBuf::from("D:/Resolume/plugins")),
            theme: Some("custom-1a2b".into()),
            custom_themes: vec![theme("custom-1a2b")],
            guide_lines: Some(16),
            update_check: Some(false),
            debug_log: true,
            remote_ui: true,
            update_skipped: Some("0.5.1".into()),
            record_quantize: Some(2),
            record_latency_ms: -40,
            deck_source: deck_link::SourceKind::Tcnet,
            prolink_player: Some(5),
            prolink_as_player: true,
            clock_deck: Some(2),
            clock_shift_ms: ClockShifts {
                midi: 200,
                ..ClockShifts::default()
            },
            clock_out: ClockOutputs {
                midi: vec!["A".into(), "B".into()],
                resync: true,
            },
            ffmpeg_path: Some(PathBuf::from("C:/ffmpeg/bin")),
            vlib_shots: Some(6),
        };
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);
        std::fs::write(Settings::path(dir.path()), "not json").unwrap();
        assert_eq!(Settings::load(dir.path()), Settings::default());
    }

    fn theme(id: &str) -> CustomTheme {
        CustomTheme {
            id: id.into(),
            name: " Club Night ".into(),
            base: "rack".into(),
            colors: [
                ("accent".to_owned(), "#2FD8F0".to_owned()),
                ("scrim".to_owned(), "#000000AA".to_owned()),
            ]
            .into(),
            fonts: [("ui".to_owned(), "manrope".to_owned())].into(),
        }
    }

    #[test]
    fn older_settings_files_still_load() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            Settings::path(dir.path()),
            r#"{"midi_port":"Clock Shifter"}"#,
        )
        .unwrap();
        let s = Settings::load(dir.path());
        assert_eq!(s.midi_port.as_deref(), Some("Clock Shifter"));
        assert_eq!(s.clock_source, ClockSourceKind::Midi);
        assert_eq!(s.theme, None);
        assert!(s.custom_themes.is_empty());
    }

    #[test]
    fn clock_source_is_saved_only_when_not_midi() {
        let s = Settings::default();
        assert!(!serde_json::to_string(&s).unwrap().contains("clock_source"));
        let s = Settings {
            clock_source: ClockSourceKind::Resolume,
            ..Settings::default()
        };
        assert!(serde_json::to_string(&s)
            .unwrap()
            .contains(r#""clock_source":"resolume""#));
    }

    #[test]
    fn update_keeps_other_fields() {
        let dir = tempfile::tempdir().unwrap();
        Settings::update::<std::io::Error>(dir.path(), |s| {
            s.midi_port = Some("A".into());
            Ok(())
        })
        .unwrap();
        let saved = Settings::update::<std::io::Error>(dir.path(), |s| {
            s.theme = Some("ink".into());
            Ok(())
        })
        .unwrap();
        assert_eq!(saved.midi_port.as_deref(), Some("A"));
        assert_eq!(Settings::load(dir.path()), saved);
    }

    #[test]
    fn theme_validation() {
        let t = theme("custom-1a2b").validated().unwrap();
        assert_eq!(t.name, "Club Night");
        let bad = |f: fn(&mut CustomTheme)| {
            let mut t = theme("custom-1a2b");
            f(&mut t);
            t.validated().is_err()
        };
        assert!(bad(|t| t.id = "Custom 1".into()));
        assert!(bad(|t| t.id = String::new()));
        assert!(bad(|t| t.id = "rack".into())); // built-in ids are not for saved themes
        assert!(bad(|t| t.name = "   ".into()));
        assert!(bad(|t| t.name = "x".repeat(65)));
        assert!(bad(|t| t.base = "../rack".into()));
        assert!(bad(|t| {
            t.colors.insert("accent".into(), "red".into());
        }));
        assert!(bad(|t| {
            t.colors.insert("accent".into(), "#12345".into());
        }));
        assert!(bad(|t| {
            t.colors.insert("--accent".into(), "#123456".into());
        }));
        assert!(bad(|t| {
            t.fonts.insert("ui".into(), "Comic Sans".into());
        }));
        assert!(valid_theme_id("rack") && valid_theme_id("custom-0f"));
        assert!(!valid_theme_id("") && !valid_theme_id("a b"));
    }
}
