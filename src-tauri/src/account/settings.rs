//! Settings synced through the sotyware account (ADR-058): small records in
//! the vault, beside storage accounts and backup jobs.
//!
//! | Kind | Id | Data |
//! | --- | --- | --- |
//! | `overlay-settings:` | `default` | the notes overlay's settings without the size and corner it opens at |
//! | `autoclicker-settings:` | `default` | the autoclicker's shared settings |
//! | `autoclicker-profile:` | profile id | one profile (not the first start's untouched "Default") |
//! | `feature:` | feature id | `{ "enabled": bool }`, only for features the user switched |
//! | `appearance:` | `theme` | `{ "theme": "system" \| "light" \| "dark" }` |
//! | `favorite:` | hash of account and path | `{ "account", "bucket", "path" }` |
//!
//! A setting a computer never set is not exported, so a computer joining
//! the account takes the account's settings instead of offering its
//! defaults; only profiles and favorites can be deleted. When two
//! computers changed one setting differently, the vault's value wins
//! (`vault::merge`). A synced value this computer cannot take (from a newer
//! sotyware, say) is held: this computer's value is not offered back until
//! the user changes it, so two versions cannot undo each other's settings.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use tauri::Manager;

use super::crypto::sha256_hex;

/// One kind of setting and where it lives on this computer.
pub trait SettingSource: Send + Sync {
    /// The record key prefix, one of `vault::SETTING_KINDS`.
    fn kind(&self) -> &'static str;
    /// Whether a record this computer does not export was deleted here
    /// (profiles, favorites); otherwise it was never set here.
    fn deletes(&self) -> bool {
        false
    }
    /// What this computer has set, by id.
    fn export(&self) -> Result<BTreeMap<String, Value>, String>;
    /// Takes a synced value.
    fn apply(&self, id: &str, data: &Value) -> Result<(), String>;
    /// Removes what was deleted elsewhere; `data` is this computer's
    /// record of it.
    fn remove(&self, _id: &str, _data: &Value) -> Result<(), String> {
        Ok(())
    }
}

/// A setting record in words.
pub fn label(key: &str, data: &Value) -> Option<String> {
    let s = |v: &Value| v.as_str().unwrap_or("?").to_owned();
    Some(match key.split_once(':')?.0 {
        "overlay-settings" => "The notes overlay's settings".to_owned(),
        "autoclicker-settings" => "The autoclicker's settings".to_owned(),
        "autoclicker-profile" => format!("Autoclicker profile \"{}\"", s(&data["name"])),
        "feature" => format!("The switch of feature \"{}\"", key.split_once(':')?.1),
        "appearance" => "The theme".to_owned(),
        "favorite" => format!("Favorite \"{}\"", s(&data["path"])),
        _ => return None,
    })
}

const SINGLE: &str = "default";

/// The notes overlay's settings (ADR-052).
pub struct OverlaySettings(pub Arc<crate::overlay::NotesOverlay>);

impl SettingSource for OverlaySettings {
    fn kind(&self) -> &'static str {
        "overlay-settings:"
    }

    fn export(&self) -> Result<BTreeMap<String, Value>, String> {
        let v = self.0.synced_settings().map_err(|e| e.message)?;
        Ok(v.into_iter().map(|v| (SINGLE.to_owned(), v)).collect())
    }

    fn apply(&self, _id: &str, data: &Value) -> Result<(), String> {
        self.0.apply_synced_settings(data).map_err(|e| e.message)
    }
}

/// The autoclicker's shared settings (ADR-050).
pub struct AutoclickerSettings(pub Arc<crate::automation::Automation>);

impl SettingSource for AutoclickerSettings {
    fn kind(&self) -> &'static str {
        "autoclicker-settings:"
    }

    fn export(&self) -> Result<BTreeMap<String, Value>, String> {
        let s = self.0.synced_settings().map_err(|e| e.message)?;
        Ok(s.into_iter()
            .map(|s| {
                (
                    SINGLE.to_owned(),
                    serde_json::to_value(s).expect("serializes"),
                )
            })
            .collect())
    }

    fn apply(&self, _id: &str, data: &Value) -> Result<(), String> {
        let s = serde_json::from_value(data.clone())
            .map_err(|e| format!("they cannot be used by this sotyware: {e}"))?;
        self.0.apply_synced_settings(s).map_err(|e| e.message)
    }
}

/// The autoclicker's profiles (ADR-050).
pub struct AutoclickerProfiles(pub Arc<crate::automation::Automation>);

impl SettingSource for AutoclickerProfiles {
    fn kind(&self) -> &'static str {
        "autoclicker-profile:"
    }

    fn deletes(&self) -> bool {
        true
    }

    fn export(&self) -> Result<BTreeMap<String, Value>, String> {
        Ok(self
            .0
            .synced_profiles()
            .into_iter()
            .map(|p| (p.id.clone(), serde_json::to_value(p).expect("serializes")))
            .collect())
    }

    fn apply(&self, id: &str, data: &Value) -> Result<(), String> {
        let p: crate::automation::model::Profile = serde_json::from_value(data.clone())
            .map_err(|e| format!("it cannot be used by this sotyware: {e}"))?;
        if p.id != id {
            return Err("it is malformed".to_owned());
        }
        self.0.apply_synced_profile(p).map_err(|e| e.message)
    }

    fn remove(&self, id: &str, _data: &Value) -> Result<(), String> {
        self.0.remove_synced_profile(id).map_err(|e| e.message)
    }
}

/// The file manager's favorites (ADR-026); recent items stay here.
pub struct Favorites(pub Arc<crate::cloud::places::CloudPlaces>);

/// A favorite's record id: the same on every computer, without the path in
/// the key.
pub fn favorite_id(account: &str, path: &str) -> String {
    sha256_hex(format!("{}:{account}\n{path}", account.len()).as_bytes())[..32].to_owned()
}

impl SettingSource for Favorites {
    fn kind(&self) -> &'static str {
        "favorite:"
    }

    fn deletes(&self) -> bool {
        true
    }

    fn export(&self) -> Result<BTreeMap<String, Value>, String> {
        Ok(self
            .0
            .synced_favorites()
            .map_err(|e| e.message)?
            .into_iter()
            .map(|(account, path, bucket)| {
                (
                    favorite_id(&account, &path),
                    json!({ "account": account, "bucket": bucket, "path": path }),
                )
            })
            .collect())
    }

    fn apply(&self, _id: &str, data: &Value) -> Result<(), String> {
        let (Some(account), Some(bucket), Some(path)) = (
            data["account"].as_str(),
            data["bucket"].as_str(),
            data["path"].as_str(),
        ) else {
            return Err("it is malformed".to_owned());
        };
        self.0
            .apply_synced_favorite(account, bucket, path)
            .map_err(|e| e.message)
    }

    fn remove(&self, _id: &str, data: &Value) -> Result<(), String> {
        match (data["account"].as_str(), data["path"].as_str()) {
            (Some(account), Some(path)) => self
                .0
                .remove_synced_favorite(account, path)
                .map_err(|e| e.message),
            _ => Ok(()),
        }
    }
}

/// The features the user switched (ADR-015).
pub struct FeatureSwitches(pub tauri::AppHandle);

impl SettingSource for FeatureSwitches {
    fn kind(&self) -> &'static str {
        "feature:"
    }

    fn export(&self) -> Result<BTreeMap<String, Value>, String> {
        let prefs = self
            .0
            .try_state::<crate::features::FeaturePreferences>()
            .ok_or("feature preferences are not loaded")?;
        Ok(prefs
            .chosen()
            .into_iter()
            .map(|(id, enabled)| (id, json!({ "enabled": enabled })))
            .collect())
    }

    fn apply(&self, id: &str, data: &Value) -> Result<(), String> {
        let enabled = data["enabled"].as_bool().ok_or("it is malformed")?;
        let (Some(registry), Some(prefs)) = (
            self.0.try_state::<crate::features::FeatureRegistry>(),
            self.0.try_state::<crate::features::FeaturePreferences>(),
        ) else {
            return Err("features are not loaded".to_owned());
        };
        crate::features::apply_synced_switch(&registry, &prefs, id, enabled)
    }
}

/// The dashboard's theme (ADR-035).
pub struct Theme(pub tauri::AppHandle);

impl SettingSource for Theme {
    fn kind(&self) -> &'static str {
        "appearance:"
    }

    fn export(&self) -> Result<BTreeMap<String, Value>, String> {
        let prefs = self
            .0
            .try_state::<crate::features::FeaturePreferences>()
            .ok_or("preferences are not loaded")?;
        Ok(prefs
            .theme()
            .into_iter()
            .map(|t| ("theme".to_owned(), json!({ "theme": t })))
            .collect())
    }

    fn apply(&self, id: &str, data: &Value) -> Result<(), String> {
        if id != "theme" {
            return Ok(());
        }
        let theme = data["theme"].as_str().ok_or("it is malformed")?;
        self.0
            .try_state::<crate::features::FeaturePreferences>()
            .ok_or("preferences are not loaded")?
            .save_theme(theme)
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorites_have_the_same_id_everywhere_and_settings_have_words() {
        assert_eq!(favorite_id("a", "x/"), favorite_id("a", "x/"));
        assert_ne!(favorite_id("a", "x/"), favorite_id("b", "x/"));
        assert_ne!(favorite_id("a\nx", "/"), favorite_id("a", "x\n/"));
        assert_eq!(favorite_id("a", "x/").len(), 32);
        assert_eq!(
            label("autoclicker-profile:p", &json!({ "name": "Farm" })).as_deref(),
            Some("Autoclicker profile \"Farm\"")
        );
        assert_eq!(
            label("feature:autoclicker", &Value::Null).as_deref(),
            Some("The switch of feature \"autoclicker\"")
        );
        assert_eq!(label("storage-account:a", &Value::Null), None);
    }
}
