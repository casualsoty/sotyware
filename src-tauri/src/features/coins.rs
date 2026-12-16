//! The `gold-coins` built-in feature (ADR-063): while it runs, gold coins
//! appear on the dashboard now and then, and clicking one collects 10
//! gold. On by default, except in a test-profile build (ADR-027): its
//! desktop drivers click by screen position, and a coin there would take
//! the click. Switched off, no coin appears and the one waiting
//! goes; the gold collected stays, and the sidebar still shows it.
//!
//! The service lives in `crate::gold` ([`Gold`]); this feature only turns
//! its coins on and off through the link `run()` sets before the event
//! loop. Without that link (unit tests), starting and stopping do nothing.
//!
//! [`Gold`]: crate::gold::Gold

use super::{Feature, FeatureError, FeatureMetadata};
use crate::gold::LINK;

#[derive(Default)]
pub struct GoldCoins;

impl Feature for GoldCoins {
    fn metadata(&self) -> FeatureMetadata {
        FeatureMetadata {
            id: "gold-coins",
            name: "Gold coins",
            description: "Gold coins appear on the dashboard now and then; click one to collect 10 gold. Signed in, your gold is kept with your sotyware account.",
            version: "0.1.0",
            enabled_by_default: !cfg!(feature = "test-profile"),
        }
    }

    fn start(&mut self) -> Result<(), FeatureError> {
        if let Some(gold) = LINK.get() {
            gold.start_coins();
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<(), FeatureError> {
        if let Some(gold) = LINK.get() {
            gold.stop_coins();
        }
        Ok(())
    }
}
