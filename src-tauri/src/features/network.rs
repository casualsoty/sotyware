//! The `network` built-in feature (ADR-076): while it runs, the **Network**
//! page shows this computer's network, and one timer reads the traffic
//! counters once a minute for its history. On by default. Switched off (or
//! at exit), what was counted is saved and nothing is read; the history
//! stays. Its switch is this computer's own: it never syncs
//! (`super::LOCAL_ONLY`).
//!
//! The service lives in `crate::network` ([`Network`]); this feature only
//! starts and stops it through the link `run()` sets before the event
//! loop. Without that link (unit tests), starting and stopping do nothing.
//!
//! [`Network`]: crate::network::Network

use super::{Feature, FeatureError, FeatureMetadata, NETWORK_ID};
use crate::network::LINK;

#[derive(Default)]
pub struct NetworkFeature;

impl Feature for NetworkFeature {
    fn metadata(&self) -> FeatureMetadata {
        FeatureMetadata {
            id: NETWORK_ID,
            name: "Network",
            description: "Shows your network's speed, addresses, connections and data usage on the Network page. Usage is counted while sotyware runs and stays on this computer.",
            version: "0.1.0",
            enabled_by_default: true,
        }
    }

    fn start(&mut self) -> Result<(), FeatureError> {
        if let Some(network) = LINK.get() {
            network.start();
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<(), FeatureError> {
        if let Some(network) = LINK.get() {
            network.stop();
        }
        Ok(())
    }
}
