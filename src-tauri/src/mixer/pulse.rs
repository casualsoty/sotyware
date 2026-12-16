//! The volume mixer on Linux (ADR-066): PulseAudio, or PipeWire through
//! its PulseAudio server (`pipewire-pulse`), driven with `pactl`, the
//! command-line client both ship. Its JSON output (`-f json`, PulseAudio
//! 16 and later, and PipeWire's) is parsed here; no client library is
//! linked. The output is the default sink, the programs are the sink
//! inputs.

use std::io::ErrorKind as IoErrorKind;
use std::process::Command;

use serde_json::Value;

use super::model::{self, AudioError, Channel, ChannelId, MAX_LEVEL, Mixer, OUTPUT_ID, Session};

/// PulseAudio's 100 % (`PA_VOLUME_NORM`).
const VOLUME_NORM: f64 = 65536.0;

/// The `pactl` backend.
pub struct Pulse;

impl super::AudioBackend for Pulse {
    fn read(&self) -> Result<Mixer, AudioError> {
        let info = json(&pactl(&["-f", "json", "info"])?)?;
        let sinks = json(&pactl(&["-f", "json", "list", "sinks"])?)?;
        let inputs = json(&pactl(&["-f", "json", "list", "sink-inputs"])?)?;
        let default = info
            .get("default_sink_name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        Ok(Mixer {
            output: output_of(&sinks, default),
            apps: model::group_sessions(&sessions_of(&inputs)),
        })
    }

    fn set_level(&self, id: &ChannelId, level: u8) -> Result<(), AudioError> {
        let percent = format!("{}%", level.min(MAX_LEVEL));
        match id {
            ChannelId::Output => pactl(&["set-sink-volume", "@DEFAULT_SINK@", &percent]).map(drop),
            ChannelId::App(key) => {
                for index in self.inputs_of(key)? {
                    pactl(&["set-sink-input-volume", &index, &percent])?;
                }
                Ok(())
            }
        }
    }

    fn set_muted(&self, id: &ChannelId, muted: bool) -> Result<(), AudioError> {
        let flag = if muted { "1" } else { "0" };
        match id {
            ChannelId::Output => pactl(&["set-sink-mute", "@DEFAULT_SINK@", flag]).map(drop),
            ChannelId::App(key) => {
                for index in self.inputs_of(key)? {
                    pactl(&["set-sink-input-mute", &index, flag])?;
                }
                Ok(())
            }
        }
    }
}

impl Pulse {
    /// The indexes of the sink inputs of one program; `Gone` if none.
    fn inputs_of(&self, key: &str) -> Result<Vec<String>, AudioError> {
        let inputs = json(&pactl(&["-f", "json", "list", "sink-inputs"])?)?;
        let found = indexes_of(&inputs, key);
        if found.is_empty() {
            Err(AudioError::Gone)
        } else {
            Ok(found)
        }
    }
}

/// Runs `pactl` in the C locale (its messages are matched below) and
/// returns what it printed.
fn pactl(args: &[&str]) -> Result<String, AudioError> {
    let out = Command::new("pactl")
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(spawn_error)?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    Err(failure(&String::from_utf8_lossy(&out.stderr)))
}

/// Why `pactl` could not be started. A search of `PATH` that meets a
/// folder it may not read ends in "permission denied" rather than "not
/// found" when no `pactl` exists (seen on WSL2): both mean there is no
/// `pactl` to use here.
fn spawn_error(e: std::io::Error) -> AudioError {
    match e.kind() {
        IoErrorKind::NotFound => AudioError::Unavailable(NO_PACTL.to_owned()),
        IoErrorKind::PermissionDenied => {
            AudioError::Unavailable(format!("{NO_PACTL} (pactl could not be run: {e})"))
        }
        _ => AudioError::Failed(format!("pactl could not be started: {e}")),
    }
}

const NO_PACTL: &str = "the volume mixer needs pactl, PulseAudio's command-line client (package pulseaudio-utils), with PulseAudio or PipeWire";

/// What a failed `pactl` said, sorted into "nothing to use here" and
/// other failures.
fn failure(stderr: &str) -> AudioError {
    let line = stderr
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let line: String = line.chars().take(200).collect();
    if line.contains("Connection failure") || line.contains("Connection refused") {
        AudioError::Unavailable(format!(
            "no PulseAudio or PipeWire sound server answered ({line})"
        ))
    } else if line.contains("unrecognized option") || line.contains("invalid option") {
        AudioError::Unavailable(
            "this pactl is too old: the volume mixer needs PulseAudio 16 or PipeWire 0.3.40 or later".to_owned(),
        )
    } else if line.contains("No such entity") {
        AudioError::Gone
    } else if line.is_empty() {
        AudioError::Failed("pactl failed without saying why".to_owned())
    } else {
        AudioError::Failed(format!("pactl: {line}"))
    }
}

fn json(text: &str) -> Result<Value, AudioError> {
    serde_json::from_str(text)
        .map_err(|e| AudioError::Failed(format!("pactl printed something that is not JSON: {e}")))
}

/// A level from PulseAudio's per-channel volumes: their average, in
/// percent, at most [`MAX_LEVEL`].
fn level_of(volume: Option<&Value>) -> u8 {
    let values: Vec<f64> = volume
        .and_then(Value::as_object)
        .map(|channels| {
            channels
                .values()
                .filter_map(|c| c.get("value").and_then(Value::as_f64))
                .collect()
        })
        .unwrap_or_default();
    if values.is_empty() {
        return 0;
    }
    let average = values.iter().sum::<f64>() / values.len() as f64;
    // Clamped first, so the cast cannot truncate.
    (average / VOLUME_NORM * 100.0)
        .round()
        .clamp(0.0, f64::from(MAX_LEVEL)) as u8
}

/// The default sink as the output channel.
fn output_of(sinks: &Value, default: &str) -> Option<Channel> {
    let sink = sinks
        .as_array()?
        .iter()
        .find(|s| s.get("name").and_then(Value::as_str) == Some(default))?;
    let name = sink
        .get("description")
        .and_then(Value::as_str)
        .filter(|d| !d.is_empty())
        .unwrap_or(default);
    Some(Channel {
        id: OUTPUT_ID.to_owned(),
        name: name.to_owned(),
        level: level_of(sink.get("volume")),
        muted: sink.get("mute").and_then(Value::as_bool).unwrap_or(false),
        active: true,
    })
}

fn property<'a>(input: &'a Value, name: &str) -> Option<&'a str> {
    input
        .get("properties")
        .and_then(|p| p.get(name))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// The program a sink input belongs to: its process, else its
/// application name, else the input alone.
fn key_of(input: &Value) -> Option<String> {
    if let Some(pid) =
        property(input, "application.process.id").filter(|p| p.bytes().all(|b| b.is_ascii_digit()))
    {
        return Some(format!("pid-{pid}"));
    }
    if let Some(name) = property(input, "application.name") {
        return Some(format!("name-{name}"));
    }
    input
        .get("index")
        .and_then(Value::as_u64)
        .map(|i| format!("input-{i}"))
}

fn sessions_of(inputs: &Value) -> Vec<Session> {
    let Some(list) = inputs.as_array() else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|input| {
            let name = property(input, "application.name")
                .or_else(|| property(input, "application.process.binary"))
                .unwrap_or("Unknown program");
            Some(Session {
                key: key_of(input)?,
                name: name.to_owned(),
                level: level_of(input.get("volume")),
                muted: input.get("mute").and_then(Value::as_bool).unwrap_or(false),
                active: !input
                    .get("corked")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect()
}

fn indexes_of(inputs: &Value, key: &str) -> Vec<String> {
    inputs
        .as_array()
        .map(|list| {
            list.iter()
                .filter(|i| key_of(i).as_deref() == Some(key))
                .filter_map(|i| i.get("index").and_then(Value::as_u64))
                .map(|i| i.to_string())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Shaped like `pactl -f json list sinks` / `list sink-inputs` from
    // PulseAudio 16 (fields the parser does not read left out).
    const SINKS: &str = r#"[
      {"index":0,"name":"hdmi","description":"HDMI Output","mute":false,
       "volume":{"front-left":{"value":32768,"value_percent":"50%","db":"-18.06 dB"},
                 "front-right":{"value":32768,"value_percent":"50%","db":"-18.06 dB"}}},
      {"index":1,"name":"alsa_output.analog","description":"Built-in Audio Analog Stereo","mute":true,
       "volume":{"front-left":{"value":45875,"value_percent":"70%","db":"-9.29 dB"},
                 "front-right":{"value":39321,"value_percent":"60%","db":"-13.31 dB"}}}
    ]"#;

    const INPUTS: &str = r#"[
      {"index":12,"sink":1,"corked":false,"mute":false,
       "volume":{"front-left":{"value":65536},"front-right":{"value":65536}},
       "properties":{"application.name":"Firefox","application.process.id":"4242","application.process.binary":"firefox"}},
      {"index":13,"sink":1,"corked":true,"mute":true,
       "volume":{"front-left":{"value":32768},"front-right":{"value":32768}},
       "properties":{"application.name":"Firefox","application.process.id":"4242"}},
      {"index":20,"sink":1,"corked":false,"mute":false,
       "volume":{"mono":{"value":98304}},
       "properties":{"application.process.binary":"mpv"}},
      {"index":21,"sink":0,"corked":false,"mute":false,
       "volume":{"mono":{"value":0}},
       "properties":{"application.name":"speech-dispatcher","application.process.id":"not-a-pid"}}
    ]"#;

    fn parse(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn the_output_is_the_default_sink() {
        let out = output_of(&parse(SINKS), "alsa_output.analog").unwrap();
        assert_eq!(out.id, OUTPUT_ID);
        assert_eq!(out.name, "Built-in Audio Analog Stereo");
        assert_eq!(out.level, 65, "the average of its channels");
        assert!(out.muted);
        assert_eq!(output_of(&parse(SINKS), "hdmi").unwrap().level, 50);
        assert!(output_of(&parse(SINKS), "gone").is_none());
        assert!(output_of(&parse("{}"), "hdmi").is_none());
    }

    #[test]
    fn sink_inputs_become_one_channel_per_program() {
        let apps = model::group_sessions(&sessions_of(&parse(INPUTS)));
        let summary: Vec<(&str, &str, u8, bool, bool)> = apps
            .iter()
            .map(|c| (c.id.as_str(), c.name.as_str(), c.level, c.muted, c.active))
            .collect();
        assert_eq!(
            summary,
            [
                ("app:pid-4242", "Firefox", 100, false, true),
                ("app:input-20", "mpv", 100, false, true),
                (
                    "app:name-speech-dispatcher",
                    "speech-dispatcher",
                    0,
                    false,
                    true
                ),
            ],
            "a boosted level (150 %) shows as 100; a corked input is not active"
        );
    }

    #[test]
    fn a_program_is_changed_through_each_of_its_inputs() {
        let inputs = parse(INPUTS);
        assert_eq!(indexes_of(&inputs, "pid-4242"), ["12", "13"]);
        assert_eq!(indexes_of(&inputs, "input-20"), ["20"]);
        assert!(indexes_of(&inputs, "pid-1").is_empty());
    }

    #[test]
    fn pactl_failures_are_sorted() {
        assert!(matches!(
            failure("Connection failure: Connection refused\n"),
            AudioError::Unavailable(_)
        ));
        assert!(matches!(
            failure("pactl: unrecognized option '-f'\n"),
            AudioError::Unavailable(_)
        ));
        assert_eq!(failure("Failure: No such entity\n"), AudioError::Gone);
        assert_eq!(
            failure("\nFailure: Access denied\n"),
            AudioError::Failed("pactl: Failure: Access denied".to_owned())
        );
        assert!(matches!(failure(""), AudioError::Failed(_)));
    }

    #[test]
    fn no_pactl_to_run_is_unavailable() {
        use std::io::Error;
        for kind in [IoErrorKind::NotFound, IoErrorKind::PermissionDenied] {
            assert!(
                matches!(spawn_error(Error::from(kind)), AudioError::Unavailable(_)),
                "{kind:?}"
            );
        }
        assert!(matches!(
            spawn_error(Error::from(IoErrorKind::Interrupted)),
            AudioError::Failed(_)
        ));
    }

    #[test]
    fn missing_volumes_read_as_silent() {
        assert_eq!(level_of(None), 0);
        assert_eq!(level_of(Some(&parse("{}"))), 0);
        assert_eq!(level_of(Some(&parse(r#"{"mono":{"value":655}}"#))), 1);
    }
}
