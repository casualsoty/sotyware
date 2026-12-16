//! The `volume-mixer` built-in feature (ADR-066): while it runs, the
//! **Volume Mixer** page reads and changes the output's volume and each
//! program's. On by default where the platform has a backend (Windows,
//! Linux); nothing is read until the page asks, and nothing runs in the
//! background. Switched off, no volume is read or changed. On macOS it
//! fails to start: there is no backend yet.
//!
//! The service lives in `crate::mixer` ([`VolumeMixer`]); this feature only
//! turns it on and off through the link `run()` sets before the event loop.
//! Without that link (unit tests), starting and stopping do nothing.
//!
//! [`VolumeMixer`]: crate::mixer::VolumeMixer

use super::{Feature, FeatureError, FeatureMetadata};
use crate::mixer::{LINK, SUPPORTED, UNSUPPORTED};

#[derive(Default)]
pub struct VolumeMixerFeature;

impl Feature for VolumeMixerFeature {
    fn metadata(&self) -> FeatureMetadata {
        FeatureMetadata {
            id: "volume-mixer",
            name: "Volume mixer",
            description: "Shows your computer's volume and each program's on the Volume Mixer page, where you can change and mute them.",
            version: "0.1.0",
            enabled_by_default: SUPPORTED,
        }
    }

    fn start(&mut self) -> Result<(), FeatureError> {
        if !SUPPORTED {
            return Err(FeatureError::new(UNSUPPORTED));
        }
        if let Some(mixer) = LINK.get() {
            mixer.set_enabled(true);
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<(), FeatureError> {
        if let Some(mixer) = LINK.get() {
            mixer.set_enabled(false);
        }
        Ok(())
    }
}
