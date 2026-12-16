//! The volume mixer (ADR-066): the default output device's volume and one
//! volume per program playing sound, read and changed from the dashboard's
//! **Volume Mixer** page.
//!
//! Rust reads and sets every level through the platform's audio API (an
//! [`AudioBackend`]): Core Audio on Windows (`wasapi`); on Linux
//! PulseAudio or PipeWire through `pactl` (`pulse`), else PipeWire through
//! `pw-dump` and `wpctl` (`pipewire`), whichever is installed (`Linux`);
//! macOS has none yet. Nothing
//! runs in the background: the system is asked only when the page reads or
//! changes a volume, and only while the `volume-mixer` feature runs. No
//! level is stored; the system keeps them.

pub mod model;
#[cfg(target_os = "linux")]
mod pipewire;
#[cfg(target_os = "linux")]
mod pulse;
#[cfg(windows)]
mod wasapi;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use serde::Serialize;
use tauri::State;

use crate::cloud::dashboard::{CommandError, ErrorKind};
use model::{AudioError, Channel, ChannelId, Mixer};

/// One platform's way to the system's volumes. Every call blocks (it may
/// run a process or enter COM), so the commands run it on a blocking
/// thread.
pub trait AudioBackend: Send + Sync {
    /// The output and the programs now.
    fn read(&self) -> Result<Mixer, AudioError>;
    /// Sets a channel to `level` percent (every session of a program).
    fn set_level(&self, id: &ChannelId, level: u8) -> Result<(), AudioError>;
    /// Mutes or unmutes a channel (every session of a program).
    fn set_muted(&self, id: &ChannelId, muted: bool) -> Result<(), AudioError>;
}

/// Where no backend exists.
#[cfg(not(any(windows, target_os = "linux")))]
struct Unsupported;

#[cfg(not(any(windows, target_os = "linux")))]
impl AudioBackend for Unsupported {
    fn read(&self) -> Result<Mixer, AudioError> {
        Err(AudioError::Unavailable(UNSUPPORTED.to_owned()))
    }
    fn set_level(&self, _: &ChannelId, _: u8) -> Result<(), AudioError> {
        Err(AudioError::Unavailable(UNSUPPORTED.to_owned()))
    }
    fn set_muted(&self, _: &ChannelId, _: bool) -> Result<(), AudioError> {
        Err(AudioError::Unavailable(UNSUPPORTED.to_owned()))
    }
}

/// Why the feature cannot start on this platform, if it cannot.
pub const UNSUPPORTED: &str = "the volume mixer works on Windows and on Linux with PulseAudio or PipeWire; not on this system yet";

/// Whether this platform has a backend.
pub const SUPPORTED: bool = cfg!(any(windows, target_os = "linux"));

/// This platform's backend.
pub fn native() -> Arc<dyn AudioBackend> {
    #[cfg(windows)]
    {
        Arc::new(wasapi::Wasapi)
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(Linux)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Arc::new(Unsupported)
    }
}

/// The Linux backend: `pactl` where it is installed (PulseAudio, or
/// PipeWire with `pulseaudio-utils`), else `pw-dump` and `wpctl`, which
/// stock PipeWire systems such as Ubuntu and Fedora ship without `pactl`.
/// Chosen again on every call, so a tool installed while sotyware runs is
/// used at the next read.
#[cfg(target_os = "linux")]
struct Linux;

#[cfg(target_os = "linux")]
impl Linux {
    fn backend(&self) -> Result<&'static dyn AudioBackend, AudioError> {
        match linux_tool(on_path) {
            Some(LinuxTool::Pactl) => Ok(&pulse::Pulse),
            Some(LinuxTool::Wpctl) => Ok(&pipewire::Wpctl),
            None => Err(AudioError::Unavailable(NO_LINUX_TOOL.to_owned())),
        }
    }
}

#[cfg(target_os = "linux")]
impl AudioBackend for Linux {
    fn read(&self) -> Result<Mixer, AudioError> {
        self.backend()?.read()
    }
    fn set_level(&self, id: &ChannelId, level: u8) -> Result<(), AudioError> {
        self.backend()?.set_level(id, level)
    }
    fn set_muted(&self, id: &ChannelId, muted: bool) -> Result<(), AudioError> {
        self.backend()?.set_muted(id, muted)
    }
}

#[cfg(any(target_os = "linux", test))]
const NO_LINUX_TOOL: &str = "the volume mixer needs pactl (package pulseaudio-utils) with PulseAudio or PipeWire, or wpctl and pw-dump with PipeWire and WirePlumber";

/// Which command-line tools the Linux backend drives.
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinuxTool {
    Pactl,
    Wpctl,
}

/// `pactl` first, as before; `wpctl` only with `pw-dump` beside it.
#[cfg(any(target_os = "linux", test))]
fn linux_tool(installed: impl Fn(&str) -> bool) -> Option<LinuxTool> {
    if installed("pactl") {
        Some(LinuxTool::Pactl)
    } else if installed("wpctl") && installed("pw-dump") {
        Some(LinuxTool::Wpctl)
    } else {
        None
    }
}

/// Whether an executable file of that name is in a folder of `PATH`, as
/// the process spawn would find it.
#[cfg(target_os = "linux")]
fn on_path(tool: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| {
            std::fs::metadata(dir.join(tool))
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    })
}

/// What `volume_mixer` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MixerStatus {
    /// The `volume-mixer` feature runs.
    pub enabled: bool,
    /// Why there is nothing to show (no sound server, no device, an
    /// unsupported platform); then `output` is `None` and `apps` empty.
    pub unavailable: Option<String>,
    pub output: Option<Channel>,
    pub apps: Vec<Channel>,
}

/// The volume mixer, managed state.
pub struct VolumeMixer {
    enabled: AtomicBool,
    backend: Arc<dyn AudioBackend>,
}

/// The link the `volume-mixer` feature turns the mixer on and off
/// through; set once in `run()`.
pub static LINK: OnceLock<Arc<VolumeMixer>> = OnceLock::new();

fn command_error(e: AudioError) -> CommandError {
    match e {
        AudioError::Unavailable(m) | AudioError::Failed(m) => {
            CommandError::new(ErrorKind::Other, m)
        }
        AudioError::Gone => CommandError::new(
            ErrorKind::InvalidInput,
            "this program is no longer playing sound",
        ),
    }
}

impl VolumeMixer {
    pub fn new(backend: Arc<dyn AudioBackend>) -> Arc<Self> {
        Arc::new(Self {
            enabled: AtomicBool::new(false),
            backend,
        })
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::SeqCst);
    }

    fn enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    fn require_enabled(&self) -> Result<(), CommandError> {
        if self.enabled() {
            Ok(())
        } else {
            Err(CommandError::new(
                ErrorKind::InvalidInput,
                "the volume mixer is turned off in Settings › Features",
            ))
        }
    }

    /// The volumes now. Turned off, nothing is read.
    pub fn status(&self) -> Result<MixerStatus, CommandError> {
        let off = MixerStatus {
            enabled: false,
            unavailable: None,
            output: None,
            apps: Vec::new(),
        };
        if !self.enabled() {
            return Ok(off);
        }
        match self.backend.read() {
            Ok(m) => Ok(MixerStatus {
                enabled: true,
                unavailable: None,
                output: m.output,
                apps: m.apps,
            }),
            Err(AudioError::Unavailable(why)) => Ok(MixerStatus {
                enabled: true,
                unavailable: Some(why),
                ..off
            }),
            Err(e) => Err(command_error(e)),
        }
    }

    /// Sets a channel's level and returns it as the system now has it.
    pub fn set_level(&self, id: &str, level: u32) -> Result<Channel, CommandError> {
        self.require_enabled()?;
        let invalid = |e: String| CommandError::new(ErrorKind::InvalidInput, e);
        let id = ChannelId::parse(id).map_err(invalid)?;
        let level = model::check_level(level).map_err(invalid)?;
        self.backend.set_level(&id, level).map_err(command_error)?;
        self.read_back(&id)
    }

    /// Mutes or unmutes a channel and returns it as the system now has it.
    pub fn set_muted(&self, id: &str, muted: bool) -> Result<Channel, CommandError> {
        self.require_enabled()?;
        let id = ChannelId::parse(id).map_err(|e| CommandError::new(ErrorKind::InvalidInput, e))?;
        self.backend.set_muted(&id, muted).map_err(command_error)?;
        self.read_back(&id)
    }

    fn read_back(&self, id: &ChannelId) -> Result<Channel, CommandError> {
        let mixer = self.backend.read().map_err(command_error)?;
        mixer
            .channel(id)
            .cloned()
            .ok_or_else(|| command_error(AudioError::Gone))
    }
}

type Mixers<'a> = State<'a, Arc<VolumeMixer>>;

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| CommandError::new(ErrorKind::Other, e.to_string()))?
}

/// Allowed by `allow-volume-mixer`.
#[tauri::command]
pub async fn volume_mixer(state: Mixers<'_>) -> Result<MixerStatus, CommandError> {
    let mixer = Arc::clone(&state);
    blocking(move || mixer.status()).await
}

/// Allowed by `allow-set-mixer-level`.
#[tauri::command]
pub async fn set_mixer_level(
    state: Mixers<'_>,
    channel: String,
    level: u32,
) -> Result<Channel, CommandError> {
    let mixer = Arc::clone(&state);
    blocking(move || mixer.set_level(&channel, level)).await
}

/// Allowed by `allow-set-mixer-muted`.
#[tauri::command]
pub async fn set_mixer_muted(
    state: Mixers<'_>,
    channel: String,
    muted: bool,
) -> Result<Channel, CommandError> {
    let mixer = Arc::clone(&state);
    blocking(move || mixer.set_muted(&channel, muted)).await
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use model::{OUTPUT_ID, Session};

    /// A system with an output and the sessions given, recording what was
    /// set.
    struct Fake {
        output: Mutex<Channel>,
        sessions: Mutex<Vec<Session>>,
        unavailable: Option<String>,
    }

    impl Fake {
        fn new(sessions: Vec<Session>) -> Arc<Self> {
            Arc::new(Self {
                output: Mutex::new(Channel {
                    id: OUTPUT_ID.to_owned(),
                    name: "Speakers".to_owned(),
                    level: 50,
                    muted: false,
                    active: true,
                }),
                sessions: Mutex::new(sessions),
                unavailable: None,
            })
        }

        fn change(&self, id: &ChannelId, f: impl Fn(&mut u8, &mut bool)) -> Result<(), AudioError> {
            match id {
                ChannelId::Output => {
                    let mut out = self.output.lock().unwrap();
                    let o = &mut *out;
                    f(&mut o.level, &mut o.muted);
                    Ok(())
                }
                ChannelId::App(key) => {
                    let mut list = self.sessions.lock().unwrap();
                    let mut any = false;
                    for s in list.iter_mut().filter(|s| &s.key == key) {
                        f(&mut s.level, &mut s.muted);
                        any = true;
                    }
                    if any { Ok(()) } else { Err(AudioError::Gone) }
                }
            }
        }
    }

    impl AudioBackend for Fake {
        fn read(&self) -> Result<Mixer, AudioError> {
            if let Some(why) = &self.unavailable {
                return Err(AudioError::Unavailable(why.clone()));
            }
            Ok(Mixer {
                output: Some(self.output.lock().unwrap().clone()),
                apps: model::group_sessions(&self.sessions.lock().unwrap()),
            })
        }
        fn set_level(&self, id: &ChannelId, level: u8) -> Result<(), AudioError> {
            self.change(id, |l, _| *l = level)
        }
        fn set_muted(&self, id: &ChannelId, muted: bool) -> Result<(), AudioError> {
            self.change(id, |_, m| *m = muted)
        }
    }

    fn session(key: &str, level: u8) -> Session {
        Session {
            key: key.to_owned(),
            name: key.to_owned(),
            level,
            muted: false,
            active: true,
        }
    }

    #[test]
    fn turned_off_nothing_is_read_or_changed() {
        let fake = Fake::new(vec![session("pid-1", 30)]);
        let mixer = VolumeMixer::new(fake.clone());
        let status = mixer.status().unwrap();
        assert!(!status.enabled);
        assert!(status.output.is_none() && status.apps.is_empty());
        let err = mixer.set_level(OUTPUT_ID, 10).unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidInput);
        assert!(mixer.set_muted(OUTPUT_ID, true).is_err());
        assert_eq!(fake.output.lock().unwrap().level, 50);
    }

    #[test]
    fn levels_and_mutes_reach_every_session_of_a_program() {
        let fake = Fake::new(vec![
            session("pid-1", 30),
            session("pid-1", 70),
            session("pid-2", 5),
        ]);
        let mixer = VolumeMixer::new(fake.clone());
        mixer.set_enabled(true);
        let status = mixer.status().unwrap();
        assert_eq!(status.output.as_ref().map(|o| o.level), Some(50));
        assert_eq!(status.apps.len(), 2);

        let ch = mixer.set_level("app:pid-1", 42).unwrap();
        assert_eq!((ch.id.as_str(), ch.level), ("app:pid-1", 42));
        assert!(
            fake.sessions
                .lock()
                .unwrap()
                .iter()
                .filter(|s| s.key == "pid-1")
                .all(|s| s.level == 42)
        );
        let ch = mixer.set_muted("app:pid-1", true).unwrap();
        assert!(ch.muted);
        let out = mixer.set_level(OUTPUT_ID, 100).unwrap();
        assert_eq!(out.level, 100);
        assert!(mixer.set_muted(OUTPUT_ID, true).unwrap().muted);
    }

    #[test]
    fn bad_requests_change_nothing() {
        let fake = Fake::new(vec![session("pid-1", 30)]);
        let mixer = VolumeMixer::new(fake.clone());
        mixer.set_enabled(true);
        assert_eq!(
            mixer.set_level(OUTPUT_ID, 101).unwrap_err().kind,
            ErrorKind::InvalidInput
        );
        assert_eq!(
            mixer.set_level("speakers", 10).unwrap_err().kind,
            ErrorKind::InvalidInput
        );
        let gone = mixer.set_level("app:pid-9", 10).unwrap_err();
        assert_eq!(gone.kind, ErrorKind::InvalidInput);
        assert!(gone.message.contains("no longer"));
        assert_eq!(fake.output.lock().unwrap().level, 50);
    }

    #[test]
    fn linux_prefers_pactl_then_wpctl_with_pw_dump() {
        let with = |tools: &'static [&'static str]| move |t: &str| tools.contains(&t);
        assert_eq!(
            linux_tool(with(&["pactl", "wpctl", "pw-dump"])),
            Some(LinuxTool::Pactl)
        );
        assert_eq!(
            linux_tool(with(&["wpctl", "pw-dump"])),
            Some(LinuxTool::Wpctl)
        );
        assert_eq!(
            linux_tool(with(&["wpctl"])),
            None,
            "wpctl alone cannot list"
        );
        assert_eq!(linux_tool(with(&[])), None);
        assert!(NO_LINUX_TOOL.contains("pactl") && NO_LINUX_TOOL.contains("wpctl"));
    }

    #[test]
    fn an_unavailable_system_is_a_status_not_an_error() {
        let fake = Arc::new(Fake {
            unavailable: Some("no sound server".to_owned()),
            ..Arc::into_inner(Fake::new(Vec::new())).unwrap()
        });
        let mixer = VolumeMixer::new(fake);
        mixer.set_enabled(true);
        let status = mixer.status().unwrap();
        assert_eq!(status.unavailable.as_deref(), Some("no sound server"));
        assert!(status.output.is_none());
    }
    /// The platform's own backend on this computer's real audio: each
    /// change is read back through the service, then undone. Changes the
    /// volumes for a moment, so it runs only when asked for.
    #[test]
    #[ignore = "opt-in: changes this computer's real volumes for a moment, then restores them"]
    fn the_native_backend_sets_real_volumes_and_restores_them() {
        let mixer = VolumeMixer::new(native());
        mixer.set_enabled(true);
        let status = mixer.status().expect("the volumes are read");
        if let Some(why) = &status.unavailable {
            eprintln!("volume mixer unavailable here: {why}");
            return;
        }
        let output = status.output.clone().expect("an output device");
        eprintln!(
            "output: {} at {}%, muted {}",
            output.name, output.level, output.muted
        );
        for app in &status.apps {
            eprintln!(
                "program: {} ({}) at {}%, muted {}, active {}",
                app.name, app.id, app.level, app.muted, app.active
            );
        }

        let mut checked = vec![output.clone()];
        checked.extend(status.apps.first().cloned());
        let mut failures = Vec::new();
        for before in &checked {
            let target = if before.level >= 50 {
                before.level - 10
            } else {
                before.level + 10
            };
            let changed = mixer.set_level(&before.id, u32::from(target));
            let muted = mixer.set_muted(&before.id, !before.muted);
            // Undone before anything is asserted, so a failure leaves the
            // computer as it was.
            let restored_level = mixer.set_level(&before.id, u32::from(before.level));
            let restored_mute = mixer.set_muted(&before.id, before.muted);
            eprintln!(
                "{}: set {target}% -> {:?}; mute {} -> {:?}; restored {:?} / {:?}",
                before.id,
                changed.as_ref().map(|c| c.level),
                !before.muted,
                muted.as_ref().map(|c| c.muted),
                restored_level.as_ref().map(|c| c.level),
                restored_mute.as_ref().map(|c| c.muted),
            );
            match changed {
                Ok(c) if c.level == target => {}
                other => failures.push(format!(
                    "{}: level {target} read back as {other:?}",
                    before.id
                )),
            }
            match muted {
                Ok(c) if c.muted != before.muted => {}
                other => failures.push(format!("{}: mute read back as {other:?}", before.id)),
            }
            match (restored_level, restored_mute) {
                (Ok(l), Ok(m)) if l.level == before.level && m.muted == before.muted => {}
                other => failures.push(format!("{}: not restored: {other:?}", before.id)),
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }
}
