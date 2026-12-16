//! The volume mixer's pure rules (ADR-066): channel ids, volume levels,
//! and how the system's audio sessions become one channel per program.
//! No platform code here; the backends (`wasapi`, `pulse`) only read and
//! write what this module describes.

use serde::Serialize;

/// The highest level a channel is set to: 100 %. Boosting above it (which
/// PulseAudio and PipeWire allow) is not offered; a level read above it is
/// shown as 100.
pub const MAX_LEVEL: u8 = 100;

/// The channel id of the default output device's own volume.
pub const OUTPUT_ID: &str = "output";
/// The prefix of a program's channel id: `app:<key>`.
const APP_PREFIX: &str = "app:";
/// The longest key a backend makes (a PulseAudio application name may be
/// long; anything longer is not one of ours).
const MAX_KEY_LEN: usize = 256;

/// Which volume a command changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChannelId {
    /// The default output device (the system's master volume).
    Output,
    /// Every audio session of one program on that device, by group key.
    App(String),
}

impl ChannelId {
    /// Reads an id the page sent back; refuses anything a backend could
    /// not have made.
    pub fn parse(id: &str) -> Result<Self, String> {
        if id == OUTPUT_ID {
            return Ok(Self::Output);
        }
        match id.strip_prefix(APP_PREFIX) {
            Some(key) if valid_key(key) => Ok(Self::App(key.to_owned())),
            _ => Err(format!("unknown mixer channel '{}'", shorten(id))),
        }
    }

    /// The id as the page receives it.
    pub fn to_id(&self) -> String {
        match self {
            Self::Output => OUTPUT_ID.to_owned(),
            Self::App(key) => format!("{APP_PREFIX}{key}"),
        }
    }
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= MAX_KEY_LEN && !key.chars().any(char::is_control)
}

fn shorten(s: &str) -> String {
    let mut out: String = s.chars().filter(|c| !c.is_control()).take(40).collect();
    if s.chars().count() > 40 {
        out.push('…');
    }
    out
}

/// A level the page asked for: whole percent, 0 to [`MAX_LEVEL`].
pub fn check_level(level: u32) -> Result<u8, String> {
    u8::try_from(level)
        .ok()
        .filter(|l| *l <= MAX_LEVEL)
        .ok_or_else(|| format!("a volume level is 0 to {MAX_LEVEL}, not {level}"))
}

/// A level from a 0.0–1.0 scalar (Windows), rounded to whole percent.
#[cfg(any(windows, test))]
pub fn level_from_scalar(scalar: f32) -> u8 {
    if scalar.is_nan() {
        return 0;
    }
    // Clamped first, so the cast cannot truncate.
    (scalar.clamp(0.0, 1.0) * 100.0).round() as u8
}

/// The 0.0–1.0 scalar of a level (Windows).
#[cfg(any(windows, test))]
pub fn scalar_from_level(level: u8) -> f32 {
    f32::from(level.min(MAX_LEVEL)) / 100.0
}

/// One volume as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    /// [`ChannelId::to_id`].
    pub id: String,
    /// The device's or the program's name.
    pub name: String,
    /// Whole percent, 0 to [`MAX_LEVEL`].
    pub level: u8,
    pub muted: bool,
    /// The program is playing sound now (always true for the output).
    pub active: bool,
}

/// One audio session as a backend found it: a stream of one program
/// (Windows: an audio session; PulseAudio: a sink input).
#[cfg_attr(not(any(windows, target_os = "linux", test)), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// The program it belongs to; sessions with the same key are one
    /// channel ([`SYSTEM_KEY`] for the system's own sounds).
    pub key: String,
    pub name: String,
    pub level: u8,
    pub muted: bool,
    pub active: bool,
}

/// The group key of the system's own sounds (Windows), listed first.
#[cfg_attr(not(any(windows, target_os = "linux", test)), allow(dead_code))]
pub const SYSTEM_KEY: &str = "system";

/// One channel per program: its sessions' highest level, muted only if all
/// of them are, active if any is. The system's sounds come first, then the
/// programs by name. Setting a channel later sets every session of it, so
/// the levels agree again.
#[cfg_attr(not(any(windows, target_os = "linux", test)), allow(dead_code))]
pub fn group_sessions(sessions: &[Session]) -> Vec<Channel> {
    let mut channels: Vec<Channel> = Vec::new();
    for s in sessions.iter().filter(|s| valid_key(&s.key)) {
        let id = ChannelId::App(s.key.clone()).to_id();
        match channels.iter_mut().find(|c| c.id == id) {
            Some(c) => {
                c.level = c.level.max(s.level);
                c.muted &= s.muted;
                c.active |= s.active;
                if c.name.is_empty() {
                    c.name.clone_from(&s.name);
                }
            }
            None => channels.push(Channel {
                id,
                name: s.name.clone(),
                level: s.level.min(MAX_LEVEL),
                muted: s.muted,
                active: s.active,
            }),
        }
    }
    let system = ChannelId::App(SYSTEM_KEY.to_owned()).to_id();
    channels.sort_by(|a, b| {
        (b.id == system)
            .cmp(&(a.id == system))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    channels
}

/// A program's name from its executable path: the file name without
/// `.exe`, as Windows' own mixer shows a program with no display name.
#[cfg(any(windows, test))]
pub fn name_from_path(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let stem = file
        .len()
        .checked_sub(4)
        .filter(|&i| file.is_char_boundary(i) && file[i..].eq_ignore_ascii_case(".exe"))
        .map_or(file, |i| &file[..i]);
    stem.to_owned()
}

/// What the system's audio looks like now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mixer {
    /// The default output device, if there is one.
    pub output: Option<Channel>,
    /// One channel per program playing (or ready to play) on it.
    pub apps: Vec<Channel>,
}

impl Mixer {
    /// The channel with this id.
    pub fn channel(&self, id: &ChannelId) -> Option<&Channel> {
        let id = id.to_id();
        self.output
            .iter()
            .chain(self.apps.iter())
            .find(|c| c.id == id)
    }
}

/// Why the backend could not read or change a volume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    /// The system offers nothing sotyware can use (no sound server, no
    /// output device, an unsupported platform). Shown on the page instead
    /// of the mixer.
    Unavailable(String),
    /// The channel is gone (the program ended, the device was removed).
    Gone,
    /// Anything else, with the system's own words.
    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
    Failed(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(key: &str, name: &str, level: u8, muted: bool, active: bool) -> Session {
        Session {
            key: key.to_owned(),
            name: name.to_owned(),
            level,
            muted,
            active,
        }
    }

    #[test]
    fn ids_round_trip_and_refuse_anything_else() {
        assert_eq!(ChannelId::parse("output"), Ok(ChannelId::Output));
        let app = ChannelId::App("pid-42".to_owned());
        assert_eq!(ChannelId::parse(&app.to_id()), Ok(app));
        for bad in ["", "app:", "Output", "pid-42", "app:a\nb"] {
            assert!(ChannelId::parse(bad).is_err(), "{bad:?}");
        }
        let long = format!("app:{}", "x".repeat(MAX_KEY_LEN + 1));
        let err = ChannelId::parse(&long).unwrap_err();
        assert!(err.len() < 100, "the message shortens the id: {err}");
    }

    #[test]
    fn levels_are_whole_percent_up_to_100() {
        assert_eq!(check_level(0), Ok(0));
        assert_eq!(check_level(100), Ok(100));
        assert!(check_level(101).is_err());
        assert!(check_level(u32::MAX).is_err());
        assert_eq!(level_from_scalar(0.333), 33);
        assert_eq!(level_from_scalar(0.995), 100);
        assert_eq!(level_from_scalar(1.7), 100);
        assert_eq!(level_from_scalar(-0.1), 0);
        assert_eq!(level_from_scalar(f32::NAN), 0);
        assert!((scalar_from_level(42) - 0.42).abs() < f32::EPSILON);
        assert!((scalar_from_level(200) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn sessions_of_one_program_are_one_channel() {
        let apps = group_sessions(&[
            session("pid-7", "firefox", 40, true, false),
            session("pid-9", "Discord", 80, false, true),
            session("pid-7", "firefox", 65, false, true),
            session(SYSTEM_KEY, "System sounds", 100, false, false),
            session("", "ignored", 10, false, false),
        ]);
        let ids: Vec<&str> = apps.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["app:system", "app:pid-9", "app:pid-7"]);
        let firefox = &apps[2];
        assert_eq!(firefox.level, 65, "the highest level of its sessions");
        assert!(!firefox.muted, "muted only when every session is");
        assert!(firefox.active);
        let muted = group_sessions(&[
            session("k", "a", 10, true, false),
            session("k", "a", 20, true, false),
        ]);
        assert!(muted[0].muted);
        assert!(!muted[0].active);
    }

    #[test]
    fn a_program_is_named_after_its_executable() {
        assert_eq!(
            name_from_path(r"C:\Program Files\Mozilla Firefox\firefox.exe"),
            "firefox"
        );
        assert_eq!(name_from_path("/usr/bin/mpv"), "mpv");
        assert_eq!(name_from_path("Game.EXE"), "Game");
        assert_eq!(name_from_path(".exe"), "");
        assert_eq!(name_from_path("é.exe"), "é");
    }

    #[test]
    fn a_channel_is_found_by_id() {
        let mixer = Mixer {
            output: Some(Channel {
                id: OUTPUT_ID.to_owned(),
                name: "Speakers".to_owned(),
                level: 50,
                muted: false,
                active: true,
            }),
            apps: group_sessions(&[session("pid-1", "a", 5, false, true)]),
        };
        assert_eq!(mixer.channel(&ChannelId::Output).map(|c| c.level), Some(50));
        let app = ChannelId::App("pid-1".to_owned());
        assert_eq!(mixer.channel(&app).map(|c| c.level), Some(5));
        assert!(mixer.channel(&ChannelId::App("pid-2".to_owned())).is_none());
    }
}
