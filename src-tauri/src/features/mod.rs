//! Built-in features: native Rust modules that sotyware starts, stops and reports
//! on.
//!
//! A feature implements [`Feature`] and is listed once in [`builtin`]. `run()`
//! builds a [`FeatureRegistry`] from that list and manages it as Tauri state; the
//! registry owns every feature, drives its lifecycle and isolates failures: an
//! error from one feature is recorded in that feature's state and never stops
//! another one. Whether a feature starts, and saving the user's choice, is the
//! job of [`FeaturePreferences`]; the registry never sees storage. The frontend
//! sees features only through the two commands below.
//! How to add a feature: docs/architecture/features.md.

mod autoclicker;
mod backup;
mod calendar;
mod coins;
mod folder_sync;
mod network;
mod notes_overlay;
mod preferences;
mod registry;
mod updates;
mod volume_mixer;

use std::fmt;

use serde::Serialize;
use tauri::State;

pub use preferences::{FeaturePreferences, PreferenceStore, StoreError};
pub use registry::FeatureRegistry;

/// The `network` feature's ID.
const NETWORK_ID: &str = "network";

/// Features whose switch belongs to this computer and is left out of the
/// sotyware account's sync in both directions: nothing about the Network
/// page leaves the computer (ADR-076).
pub(crate) const LOCAL_ONLY: &[&str] = &[NETWORK_ID];

/// Every built-in feature, in registration order: alphabetically by name, the
/// order Settings lists them in. Startup runs them in this order and exit stops
/// them in reverse; no feature depends on another having started. Adding a
/// feature means adding one line here, at its place in the alphabet; nothing
/// else in the app has to change unless the feature needs its own command.
pub fn builtin() -> Vec<Box<dyn Feature>> {
    vec![
        Box::new(autoclicker::Autoclicker),
        Box::new(updates::UpdateCheck),
        Box::new(calendar::CalendarFeature),
        Box::new(coins::CoinsFeature),
        Box::new(folder_sync::FolderSync),
        Box::new(notes_overlay::NotesOverlay),
        Box::new(network::NetworkFeature),
        Box::new(backup::BackupScheduler),
        Box::new(volume_mixer::VolumeMixerFeature),
    ]
}

/// What a feature is. Fixed at compile time; the registry copies it once, at
/// registration, so it cannot change while the app runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatureMetadata {
    /// Stable, unique, lowercase kebab-case (`backup-scheduler`, `update-check`).
    /// Never change it once released: stored preferences are keyed by it.
    pub id: &'static str,
    /// Human-readable name shown in the dashboard.
    pub name: &'static str,
    /// One sentence on what the feature does.
    pub description: &'static str,
    /// The feature's own version, independent of the app version.
    pub version: &'static str,
    /// Whether the feature starts when no preference is stored for it (see
    /// [`FeaturePreferences::enabled_at_startup`]).
    pub enabled_by_default: bool,
}

/// Why a feature could not start or stop. Shown to the user as-is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureError(String);

impl FeatureError {
    /// How a feature reports a failed start or stop (the autoclicker
    /// fails to start where the system offers no input automation).
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for FeatureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A built-in feature.
///
/// The registry calls `start` and `stop` only on valid transitions, never twice
/// in a row, and never concurrently for the same feature. Both are called
/// synchronously (at startup on the main thread, from the frontend on a Tauri
/// worker thread, at exit on the main thread), so they must return promptly:
/// long-running work belongs on a thread or task the feature spawns in `start`
/// and joins in `stop`. No polling.
pub trait Feature: Send {
    fn metadata(&self) -> FeatureMetadata;

    /// Acquires the feature's resources. On `Err` the feature must have released
    /// anything it acquired: it is then `Failed` and `stop` is not called.
    fn start(&mut self) -> Result<(), FeatureError>;

    /// Releases everything `start` acquired. Called only after a successful
    /// `start`. On `Err` the feature is still treated as stopped (`Disabled`,
    /// with the error recorded).
    fn stop(&mut self) -> Result<(), FeatureError>;
}

/// Lifecycle state of a feature. Transitions: docs/architecture/features.md.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FeatureState {
    /// Registered, startup has not decided yet whether it runs.
    Registered,
    /// Not running, by choice (or default).
    Disabled,
    /// `start` is running.
    Initializing,
    /// `start` succeeded.
    Running,
    /// `start` failed; nothing of the feature runs. Can be enabled again (retry)
    /// or disabled.
    Failed,
    /// `stop` is running.
    Stopping,
}

impl FeatureState {
    /// Whether the user's intent is "on": the feature runs, is starting, or tried
    /// to start and failed.
    fn enabled(self) -> bool {
        matches!(self, Self::Initializing | Self::Running | Self::Failed)
    }
}

/// A feature as the frontend sees it: metadata plus current state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FeatureInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub version: &'static str,
    pub state: FeatureState,
    pub enabled: bool,
    /// The last start or stop error, cleared by the next successful transition.
    pub error: Option<String>,
}

/// What `list_features` returns: every feature, and why stored preferences
/// could not be loaded, if they could not (the features then run with their
/// defaults and changes are not saved).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureList {
    pub features: Vec<FeatureInfo>,
    pub storage_error: Option<String>,
}

/// What `set_feature_enabled` returns: the feature's new state, and why the
/// choice could not be saved, if it could not. The switch itself has happened
/// either way; an unsaved choice lasts until sotyware quits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureChange {
    pub feature: FeatureInfo,
    pub save_error: Option<String>,
}

/// `list_features` without Tauri, for tests.
pub(crate) fn feature_list(registry: &FeatureRegistry, prefs: &FeaturePreferences) -> FeatureList {
    FeatureList {
        features: registry.list(),
        storage_error: prefs.load_error().map(ToString::to_string),
    }
}

/// `set_feature_enabled` without Tauri, for tests: switch, then save the result.
/// Only a switch the registry accepted is saved; a failed save is reported in
/// the result, not as an error, because the switch cannot be undone safely.
pub(crate) fn switch_feature(
    registry: &FeatureRegistry,
    prefs: &FeaturePreferences,
    id: &str,
    enabled: bool,
) -> Result<FeatureChange, String> {
    let feature = registry
        .set_enabled(id, enabled)
        .map_err(|e| e.to_string())?;
    let save_error = prefs.save_current(registry, id).err().map(|e| {
        eprintln!("sotyware: failed to save the preference for feature '{id}': {e}");
        e.to_string()
    });
    Ok(FeatureChange {
        feature,
        save_error,
    })
}

/// Lists every registered feature, in registration order, and whether stored
/// preferences were available. Allowed for the dashboard by the
/// `allow-list-features` permission.
#[tauri::command]
pub fn list_features(
    registry: State<'_, FeatureRegistry>,
    prefs: State<'_, FeaturePreferences>,
) -> FeatureList {
    feature_list(&registry, &prefs)
}

/// Enables (starts) or disables (stops) one feature, saves the choice, and
/// returns the feature's new state with any save error. A failing start is not
/// an error here: it is reported as state `failed` (and saved as enabled). The
/// command fails only for an unknown id or a transition the current state does
/// not allow; then nothing is saved. Runs on Tauri's thread pool (`async`), so
/// neither a feature's `start`/`stop` nor the database write blocks the event
/// loop. Allowed for the dashboard by the `allow-set-feature-enabled`
/// permission.
#[tauri::command(async)]
pub fn set_feature_enabled(
    registry: State<'_, FeatureRegistry>,
    prefs: State<'_, FeaturePreferences>,
    id: String,
    enabled: bool,
) -> Result<FeatureChange, String> {
    let change = switch_feature(&registry, &prefs, &id, enabled)?;
    prefs.edited();
    Ok(change)
}

/// A feature switch synced from another computer (ADR-058): switched and
/// saved like the user's, without reporting a change. A feature this
/// version does not have is left to the versions that do.
pub(crate) fn apply_synced_switch(
    registry: &FeatureRegistry,
    prefs: &FeaturePreferences,
    id: &str,
    enabled: bool,
) -> Result<(), String> {
    let Some(info) = registry.info(id) else {
        return Ok(());
    };
    if info.enabled == enabled {
        return prefs.save_current(registry, id).map_err(|e| e.to_string());
    }
    let change = switch_feature(registry, prefs, id, enabled)?;
    match change.save_error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// The dashboard's theme as Rust keeps it (ADR-058): one of
/// `preferences::THEMES`, or `null` if none was ever chosen or synced
/// here. The page keeps its own copy for the first paint. Allowed by
/// `allow-appearance-theme`.
#[tauri::command]
pub fn appearance_theme(prefs: State<'_, FeaturePreferences>) -> Option<String> {
    prefs.theme()
}

/// Saves the theme the user picked, so the sotyware account can sync it.
/// Allowed by `allow-set-appearance-theme`.
#[tauri::command(async)]
pub fn set_appearance_theme(
    prefs: State<'_, FeaturePreferences>,
    theme: String,
) -> Result<(), String> {
    prefs.save_theme(&theme).map_err(|e| e.to_string())?;
    prefs.edited();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_features_register_without_errors() {
        let mut registry = FeatureRegistry::default();
        for feature in builtin() {
            let id = feature.metadata().id;
            assert_eq!(
                registry.register(feature),
                Ok(()),
                "built-in feature '{id}'"
            );
        }
        assert!(!registry.list().is_empty());
    }

    /// Settings shows the features in registration order, so `builtin()`
    /// keeps them alphabetical by the name the user reads.
    #[test]
    fn builtin_features_are_listed_alphabetically_by_name() {
        let names: Vec<String> = builtin()
            .iter()
            .map(|f| f.metadata().name.to_lowercase())
            .collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
    }

    /// Every built-in feature starts and stops cleanly, except the volume
    /// mixer where the platform has no backend (macOS, ADR-066): it fails to
    /// start with exactly that reason and stays failed.
    #[test]
    fn builtin_features_all_start_and_stop_cleanly() {
        let unsupported = |id: &str| id == "volume-mixer" && !crate::mixer::SUPPORTED;
        let failed = || {
            (
                FeatureState::Failed,
                Some(crate::mixer::UNSUPPORTED.to_owned()),
            )
        };
        let registry = FeatureRegistry::with_features(builtin());
        registry.start_all(|_| true);
        for info in registry.list() {
            if unsupported(info.id) {
                assert_eq!((info.state, info.error), failed(), "{}", info.id);
            } else {
                assert_eq!(info.state, FeatureState::Running, "{}", info.id);
            }
        }
        registry.stop_all();
        for info in registry.list() {
            let expected = if unsupported(info.id) {
                failed()
            } else {
                (FeatureState::Disabled, None)
            };
            assert_eq!((info.state, info.error), expected, "{}", info.id);
        }
    }

    /// The frontend (`src/features.ts`) parses exactly this shape.
    #[test]
    fn frontend_receives_feature_info_in_this_shape() {
        let info = FeatureInfo {
            id: "test-feature",
            name: "Test feature",
            description: "Does nothing.",
            version: "0.1.0",
            state: FeatureState::Failed,
            enabled: true,
            error: Some("boom".into()),
        };
        assert_eq!(
            serde_json::to_value(&info).unwrap(),
            serde_json::json!({
                "id": "test-feature",
                "name": "Test feature",
                "description": "Does nothing.",
                "version": "0.1.0",
                "state": "failed",
                "enabled": true,
                "error": "boom",
            })
        );
    }

    /// `src/features.ts` parses exactly these shapes too.
    #[test]
    fn frontend_receives_the_list_and_the_change_in_this_shape() {
        let info = FeatureInfo {
            id: "test-feature",
            name: "Test feature",
            description: "Does nothing.",
            version: "0.1.0",
            state: FeatureState::Disabled,
            enabled: false,
            error: None,
        };
        let list = FeatureList {
            features: vec![info.clone()],
            storage_error: Some("file is not a database".into()),
        };
        let change = FeatureChange {
            feature: info,
            save_error: None,
        };
        let info_json = serde_json::to_value(&change.feature).unwrap();
        assert_eq!(
            serde_json::to_value(&list).unwrap(),
            serde_json::json!({
                "features": [info_json.clone()],
                "storageError": "file is not a database",
            })
        );
        assert_eq!(
            serde_json::to_value(&change).unwrap(),
            serde_json::json!({ "feature": info_json, "saveError": null })
        );
    }

    #[test]
    fn frontend_receives_the_state_names() {
        let names: Vec<_> = [
            FeatureState::Registered,
            FeatureState::Disabled,
            FeatureState::Initializing,
            FeatureState::Running,
            FeatureState::Failed,
            FeatureState::Stopping,
        ]
        .iter()
        .map(|s| serde_json::to_value(s).unwrap())
        .collect();
        assert_eq!(
            names,
            [
                "registered",
                "disabled",
                "initializing",
                "running",
                "failed",
                "stopping"
            ]
        );
    }

    #[test]
    fn enabled_means_the_user_wants_it_on() {
        use FeatureState::*;
        for (state, enabled) in [
            (Registered, false),
            (Disabled, false),
            (Initializing, true),
            (Running, true),
            (Failed, true),
            (Stopping, false),
        ] {
            assert_eq!(state.enabled(), enabled, "{state:?}");
        }
    }
}
