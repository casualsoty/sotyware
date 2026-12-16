//! The `gold-coins` built-in feature (ADR-063): while it runs, coins
//! appear on the dashboard now and then, and clicking one collects 10
//! Coins. On by default, except in a test-profile build (ADR-027): its
//! desktop drivers click by screen position, and a coin there would take
//! the click. Switched off, no coin appears and the one waiting
//! goes; the Coins collected stay, and the sidebar still shows them.
//!
//! The service lives in `crate::coins` ([`Coins`]); this feature only turns
//! its coins on and off through the link `run()` sets before the event
//! loop. Without that link (unit tests), starting and stopping do nothing.
//!
//! [`Coins`]: crate::coins::Coins

use super::{Feature, FeatureError, FeatureMetadata};
use crate::coins::LINK;

#[derive(Default)]
pub struct CoinsFeature;

impl Feature for CoinsFeature {
    fn metadata(&self) -> FeatureMetadata {
        FeatureMetadata {
            // The id keeps the currency's old name (ADR-071): saved choices
            // are keyed by it.
            id: "gold-coins",
            name: "Coins",
            description: "Coins appear on the dashboard now and then; click one to collect 10 Coins. Signed in, your Coins are kept with your sotyware account.",
            version: "0.1.0",
            enabled_by_default: !cfg!(feature = "test-profile"),
        }
    }

    fn start(&mut self) -> Result<(), FeatureError> {
        if let Some(coins) = LINK.get() {
            coins.start_coins();
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<(), FeatureError> {
        if let Some(coins) = LINK.get() {
            coins.stop_coins();
        }
        Ok(())
    }
}
