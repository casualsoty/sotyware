//! The volume mixer on Linux with PipeWire but without `pactl` (ADR-066):
//! what stock Ubuntu and Fedora install. `pw-dump` (PipeWire's own tool)
//! lists the default sink and the programs' streams as JSON; `wpctl`
//! (WirePlumber's) reads and sets their volumes. Levels go through `wpctl`
//! rather than the nodes' `Props` because WirePlumber's mixer resolves
//! where a volume really lives: a Bluetooth output's default sink, for
//! one, is a loopback whose own volume stays at 100 % while the device's
//! is set on an internal node behind it. `wpctl`'s scale is cubic, like
//! `pactl`'s percent, so both backends show the same levels.

use std::collections::HashMap;
use std::io::ErrorKind as IoErrorKind;
use std::process::Command;

use serde_json::Value;

use super::model::{self, AudioError, Channel, ChannelId, MAX_LEVEL, Mixer, OUTPUT_ID, Session};

/// `wpctl`'s name for the default output.
const DEFAULT_SINK: &str = "@DEFAULT_AUDIO_SINK@";

/// The `pw-dump` + `wpctl` backend.
pub struct Wpctl;

impl super::AudioBackend for Wpctl {
    fn read(&self) -> Result<Mixer, AudioError> {
        let graph = Graph::parse(&run("pw-dump", &[])?)?;
        let output = match graph.default_sink_name() {
            Some(name) => {
                let (level, muted) = volume_of(DEFAULT_SINK)?.ok_or(AudioError::Unavailable(
                    "PipeWire names a default output that WirePlumber does not know".to_owned(),
                ))?;
                Some(Channel {
                    id: OUTPUT_ID.to_owned(),
                    name: graph.sink_description(name).unwrap_or(name).to_owned(),
                    level,
                    muted,
                    active: true,
                })
            }
            None => None,
        };
        let mut sessions = Vec::new();
        for stream in graph.streams() {
            // A stream that ended between the listing and now is left out.
            if let Some((level, muted)) = volume_of(&stream.id.to_string())? {
                sessions.push(Session {
                    key: stream.key,
                    name: stream.name,
                    level,
                    muted,
                    active: stream.active,
                });
            }
        }
        Ok(Mixer {
            output,
            apps: model::group_sessions(&sessions),
        })
    }

    fn set_level(&self, id: &ChannelId, level: u8) -> Result<(), AudioError> {
        let value = volume_arg(level);
        for target in targets(id)? {
            run("wpctl", &["set-volume", &target, &value])?;
        }
        Ok(())
    }

    fn set_muted(&self, id: &ChannelId, muted: bool) -> Result<(), AudioError> {
        let flag = if muted { "1" } else { "0" };
        for target in targets(id)? {
            run("wpctl", &["set-mute", &target, flag])?;
        }
        Ok(())
    }
}

/// What `wpctl` is given for a channel: the default sink, or the node ids
/// of every stream of one program (`Gone` if none is left).
fn targets(id: &ChannelId) -> Result<Vec<String>, AudioError> {
    match id {
        ChannelId::Output => Ok(vec![DEFAULT_SINK.to_owned()]),
        ChannelId::App(key) => {
            let graph = Graph::parse(&run("pw-dump", &[])?)?;
            let ids: Vec<String> = graph
                .streams()
                .into_iter()
                .filter(|s| &s.key == key)
                .map(|s| s.id.to_string())
                .collect();
            if ids.is_empty() {
                Err(AudioError::Gone)
            } else {
                Ok(ids)
            }
        }
    }
}

/// A level as `wpctl set-volume` takes it (1.0 is 100 %).
fn volume_arg(level: u8) -> String {
    format!("{:.2}", f64::from(level.min(MAX_LEVEL)) / 100.0)
}

/// One node's level and mute from `wpctl get-volume`; `None` if the node
/// is gone (`wpctl` then prints so and still exits 0).
fn volume_of(target: &str) -> Result<Option<(u8, bool)>, AudioError> {
    parse_volume(&run("wpctl", &["get-volume", target])?)
}

/// `Volume: 0.45` or `Volume: 0.45 [MUTED]`.
fn parse_volume(text: &str) -> Result<Option<(u8, bool)>, AudioError> {
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    if line.contains("not found") {
        return Ok(None);
    }
    let value = line
        .strip_prefix("Volume:")
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .ok_or_else(|| {
            let shown: String = line.chars().take(200).collect();
            AudioError::Failed(format!("wpctl printed an unexpected volume: '{shown}'"))
        })?;
    // Clamped first, so the cast cannot truncate.
    let level = (value * 100.0).round().clamp(0.0, f64::from(MAX_LEVEL)) as u8;
    Ok(Some((level, line.contains("[MUTED]"))))
}

/// Runs `pw-dump` or `wpctl` in the C locale (their messages are matched
/// below) and returns what it printed on both outputs: `wpctl get-volume`
/// reports a missing node on its error output with status 0.
fn run(tool: &str, args: &[&str]) -> Result<String, AudioError> {
    let out = Command::new(tool)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| spawn_error(tool, e))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.status.success() {
        return Ok(if stdout.trim().is_empty() {
            stderr.into_owned()
        } else {
            stdout.into_owned()
        });
    }
    Err(failure(tool, &stderr))
}

fn spawn_error(tool: &str, e: std::io::Error) -> AudioError {
    match e.kind() {
        IoErrorKind::NotFound | IoErrorKind::PermissionDenied => {
            AudioError::Unavailable(format!("{tool} could not be run: {e}"))
        }
        _ => AudioError::Failed(format!("{tool} could not be started: {e}")),
    }
}

/// What a failed `pw-dump` or `wpctl` said, sorted into "nothing to use
/// here" and other failures.
fn failure(tool: &str, stderr: &str) -> AudioError {
    let line = stderr
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let line: String = line.chars().take(200).collect();
    if line.contains("connect") {
        // wpctl: "Could not connect to PipeWire"; pw-dump: "can't connect: …".
        AudioError::Unavailable(format!("no PipeWire sound server answered ({line})"))
    } else if line.contains("not found") {
        AudioError::Gone
    } else if line.is_empty() {
        AudioError::Failed(format!("{tool} failed without saying why"))
    } else {
        AudioError::Failed(format!("{tool}: {line}"))
    }
}

/// A program's stream as `pw-dump` lists it.
#[derive(Debug, PartialEq, Eq)]
struct Stream {
    id: u64,
    key: String,
    name: String,
    active: bool,
}

/// What `pw-dump` printed: every object of the PipeWire graph.
struct Graph {
    objects: Vec<Value>,
}

impl Graph {
    fn parse(text: &str) -> Result<Self, AudioError> {
        let value: Value = serde_json::from_str(text).map_err(|e| {
            AudioError::Failed(format!("pw-dump printed something that is not JSON: {e}"))
        })?;
        match value {
            Value::Array(objects) => Ok(Self { objects }),
            _ => Err(AudioError::Failed(
                "pw-dump printed something that is not a list".to_owned(),
            )),
        }
    }

    fn of_type<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Value> {
        self.objects
            .iter()
            .filter(move |o| o.get("type").and_then(Value::as_str) == Some(kind))
    }

    /// `default.audio.sink` in the `default` metadata.
    fn default_sink_name(&self) -> Option<&str> {
        self.of_type("PipeWire:Interface:Metadata")
            .filter(|m| {
                m.pointer("/props/metadata.name").and_then(Value::as_str) == Some("default")
            })
            .filter_map(|m| m.get("metadata").and_then(Value::as_array))
            .flatten()
            .find(|e| e.get("key").and_then(Value::as_str) == Some("default.audio.sink"))
            .and_then(|e| e.pointer("/value/name"))
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty())
    }

    fn sink_description(&self, name: &str) -> Option<&str> {
        self.of_type("PipeWire:Interface:Node")
            .filter_map(props)
            .find(|p| text(p, "node.name") == Some(name))
            .and_then(|p| text(p, "node.description"))
    }

    /// The programs' playback streams. Filter and loopback nodes (a
    /// `node.link-group`, such as a Bluetooth output's) are not programs.
    fn streams(&self) -> Vec<Stream> {
        let clients: HashMap<u64, &Value> = self
            .of_type("PipeWire:Interface:Client")
            .filter_map(|c| Some((c.get("id")?.as_u64()?, props(c)?)))
            .collect();
        self.of_type("PipeWire:Interface:Node")
            .filter_map(|node| {
                let id = node.get("id")?.as_u64()?;
                let p = props(node)?;
                if text(p, "media.class") != Some("Stream/Output/Audio")
                    || text(p, "node.link-group").is_some()
                {
                    return None;
                }
                // A native PipeWire program names its process on its
                // client; one through pipewire-pulse on the node too.
                let client = p
                    .get("client.id")
                    .and_then(Value::as_u64)
                    .and_then(|c| clients.get(&c).copied());
                let either =
                    |name: &str| text(p, name).or_else(|| client.and_then(|c| text(c, name)));
                let pid = number(p, "application.process.id")
                    .or_else(|| client.and_then(|c| number(c, "application.process.id")));
                let key = match (pid, either("application.name")) {
                    (Some(pid), _) => format!("pid-{pid}"),
                    (None, Some(name)) => format!("name-{name}"),
                    (None, None) => format!("node-{id}"),
                };
                let name = either("application.name")
                    .or_else(|| either("application.process.binary"))
                    .or_else(|| text(p, "node.name"))
                    .unwrap_or("Unknown program");
                Some(Stream {
                    id,
                    key,
                    name: name.to_owned(),
                    active: node.pointer("/info/state").and_then(Value::as_str) == Some("running"),
                })
            })
            .collect()
    }
}

fn props(object: &Value) -> Option<&Value> {
    object.pointer("/info/props")
}

fn text<'a>(props: &'a Value, name: &str) -> Option<&'a str> {
    props
        .get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// A property PipeWire writes as a number on a client and as a string on
/// a node (`application.process.id`).
fn number(props: &Value, name: &str) -> Option<u64> {
    let value = props.get(name)?;
    value.as_u64().or_else(|| {
        value
            .as_str()
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse().ok())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Shaped like `pw-dump` from PipeWire 1.6.2 with a Bluetooth output
    // (default sink 127, a loopback in front of internal sink 95), a
    // native program (pw-play, process on its client), one through
    // pipewire-pulse (Firefox, two streams, process on the node) and a
    // stream with neither; fields the parser does not read left out.
    const DUMP: &str = r#"[
      {"id":0,"type":"PipeWire:Interface:Metadata","props":{"metadata.name":"default"},
       "metadata":[
         {"subject":0,"key":"default.configured.audio.sink","type":"Spa:String:JSON","value":{"name":"old"}},
         {"subject":0,"key":"default.audio.sink","type":"Spa:String:JSON","value":{"name":"bluez_output.FC:58"}}]},
      {"id":40,"type":"PipeWire:Interface:Metadata","props":{"metadata.name":"sm-settings"},
       "metadata":[{"subject":0,"key":"default.audio.sink","value":{"name":"wrong"}}]},
      {"id":100,"type":"PipeWire:Interface:Client","info":{"props":{
         "application.name":"pw-cat","application.process.binary":"pw-cat","application.process.id":1327736}}},
      {"id":101,"type":"PipeWire:Interface:Client","info":{"props":{"application.name":"Firefox"}}},
      {"id":127,"type":"PipeWire:Interface:Node","info":{"state":"suspended","props":{
         "media.class":"Audio/Sink","node.name":"bluez_output.FC:58","node.description":"Clam ELITE"}}},
      {"id":95,"type":"PipeWire:Interface:Node","info":{"state":"suspended","props":{
         "media.class":"Audio/Sink/Internal","node.name":"bluez_output.FC_58.1","node.description":"Clam ELITE"}}},
      {"id":93,"type":"PipeWire:Interface:Node","info":{"state":"running","props":{
         "media.class":"Stream/Output/Audio/Internal","node.link-group":"loopback-1-18"}}},
      {"id":94,"type":"PipeWire:Interface:Node","info":{"state":"running","props":{
         "media.class":"Stream/Output/Audio","node.link-group":"filter-chain-2","node.name":"eq"}}},
      {"id":105,"type":"PipeWire:Interface:Node","info":{"state":"running","props":{
         "media.class":"Stream/Output/Audio","application.name":"pw-play","node.name":"pw-play","client.id":100}}},
      {"id":110,"type":"PipeWire:Interface:Node","info":{"state":"running","props":{
         "media.class":"Stream/Output/Audio","application.name":"Firefox","application.process.id":"4242","client.id":101}}},
      {"id":111,"type":"PipeWire:Interface:Node","info":{"state":"idle","props":{
         "media.class":"Stream/Output/Audio","application.name":"Firefox","application.process.id":"4242","client.id":101}}},
      {"id":120,"type":"PipeWire:Interface:Node","info":{"state":"idle","props":{
         "media.class":"Stream/Output/Audio","node.name":"stray"}}},
      {"id":130,"type":"PipeWire:Interface:Node","info":{"state":"running","props":{
         "media.class":"Stream/Input/Audio","application.name":"Recorder"}}}
    ]"#;

    fn stream(id: u64, key: &str, name: &str, active: bool) -> Stream {
        Stream {
            id,
            key: key.to_owned(),
            name: name.to_owned(),
            active,
        }
    }

    #[test]
    fn the_default_sink_is_named_by_the_default_metadata() {
        let graph = Graph::parse(DUMP).unwrap();
        assert_eq!(graph.default_sink_name(), Some("bluez_output.FC:58"));
        assert_eq!(
            graph.sink_description("bluez_output.FC:58"),
            Some("Clam ELITE")
        );
        assert_eq!(graph.sink_description("gone"), None);
        assert_eq!(Graph::parse("[]").unwrap().default_sink_name(), None);
    }

    #[test]
    fn playback_streams_are_the_programs() {
        assert_eq!(
            Graph::parse(DUMP).unwrap().streams(),
            [
                stream(105, "pid-1327736", "pw-play", true),
                stream(110, "pid-4242", "Firefox", true),
                stream(111, "pid-4242", "Firefox", false),
                stream(120, "node-120", "stray", false),
            ],
            "loopbacks, filters and recording streams are left out; \
             the process comes from the node, else its client"
        );
    }

    #[test]
    fn a_listing_that_is_not_a_list_fails() {
        assert!(matches!(Graph::parse("{}"), Err(AudioError::Failed(_))));
        assert!(matches!(Graph::parse("nope"), Err(AudioError::Failed(_))));
    }

    #[test]
    fn wpctl_volumes_are_read_as_levels() {
        assert_eq!(parse_volume("Volume: 0.05\n").unwrap(), Some((5, false)));
        assert_eq!(
            parse_volume("Volume: 0.30 [MUTED]\n").unwrap(),
            Some((30, true))
        );
        assert_eq!(
            parse_volume("Volume: 1.50\n").unwrap(),
            Some((100, false)),
            "a boosted volume shows as 100"
        );
        assert_eq!(parse_volume("Node '999' not found\n").unwrap(), None);
        assert!(matches!(parse_volume(""), Err(AudioError::Failed(_))));
        assert!(matches!(
            parse_volume("Volume: nan"),
            Err(AudioError::Failed(_))
        ));
    }

    #[test]
    fn levels_are_written_on_wpctls_scale() {
        assert_eq!(volume_arg(0), "0.00");
        assert_eq!(volume_arg(5), "0.05");
        assert_eq!(volume_arg(100), "1.00");
        assert_eq!(volume_arg(200), "1.00");
    }

    #[test]
    fn failures_are_sorted() {
        assert!(matches!(
            failure("wpctl", "Could not connect to PipeWire\n"),
            AudioError::Unavailable(_)
        ));
        assert!(matches!(
            failure("pw-dump", "can't connect: Host is down\n"),
            AudioError::Unavailable(_)
        ));
        assert_eq!(
            failure("wpctl", "Object '999' not found\n"),
            AudioError::Gone
        );
        assert_eq!(
            failure("wpctl", "\nsomething odd\n"),
            AudioError::Failed("wpctl: something odd".to_owned())
        );
        assert!(matches!(failure("wpctl", ""), AudioError::Failed(_)));
    }

    #[test]
    fn a_tool_that_cannot_run_is_unavailable() {
        use std::io::Error;
        for kind in [IoErrorKind::NotFound, IoErrorKind::PermissionDenied] {
            assert!(matches!(
                spawn_error("wpctl", Error::from(kind)),
                AudioError::Unavailable(_)
            ));
        }
        assert!(matches!(
            spawn_error("wpctl", Error::from(IoErrorKind::Interrupted)),
            AudioError::Failed(_)
        ));
    }
}
