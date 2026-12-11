//! The `calendar` built-in feature (ADR-064): while it runs, the Overview
//! page shows today's events from the linked Google Calendar and lets the
//! user add, change and delete them. On by default; nothing is read from
//! Google until the user links a calendar. Switched off, no event is read
//! or changed; the link stays, and can still be removed.
//!
//! The service lives in `crate::calendar` ([`Calendar`]); this feature only
//! turns it on and off through the link `run()` sets before the event
//! loop. Without that link (unit tests), starting and stopping do nothing.
//!
//! [`Calendar`]: crate::calendar::Calendar

use super::{Feature, FeatureError, FeatureMetadata};
use crate::calendar::LINK;

#[derive(Default)]
pub struct CalendarFeature;

impl Feature for CalendarFeature {
    fn metadata(&self) -> FeatureMetadata {
        FeatureMetadata {
            id: "calendar",
            name: "Calendar",
            description: "Shows today's events from your Google Calendar on the Overview page, where you can add, change and delete them. Signed in, the link is kept with your sotyware account.",
            version: "0.1.0",
            enabled_by_default: true,
        }
    }

    fn start(&mut self) -> Result<(), FeatureError> {
        if let Some(cal) = LINK.get() {
            cal.set_enabled(true);
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<(), FeatureError> {
        if let Some(cal) = LINK.get() {
            cal.set_enabled(false);
        }
        Ok(())
    }
}
