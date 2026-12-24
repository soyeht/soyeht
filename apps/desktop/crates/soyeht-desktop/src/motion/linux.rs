//! The desktop portal (`org.freedesktop.portal.Settings`), which GPUI reads the appearance from.

use ashpd::desktop::settings::{ReducedMotion, Settings};
use std::sync::Once;

/// A system with no portal fails at every read, and the window reads at every activation: it is
/// said once a run.
static SAID: Once = Once::new();

/// The portal's `reduced-motion` preference; a portal without that key is asked for GNOME's
/// animations switch.
pub(super) async fn reduced() -> Option<bool> {
    let settings = match Settings::new().await {
        Ok(settings) => settings,
        Err(error) => {
            // No session bus or no portal: there is no setting to follow.
            say(&error);
            return None;
        }
    };
    // A portal older than the key answers with an error, and GNOME's switch is asked instead.
    if let Ok(preference) = settings.reduced_motion().await {
        return Some(preference == ReducedMotion::ReducedMotion);
    }
    let animations = settings
        .read::<bool>("org.gnome.desktop.interface", "enable-animations")
        .await;
    match animations {
        Ok(animations) => Some(!animations),
        Err(error) => {
            // Neither key answers: there is no setting to follow.
            say(&error);
            None
        }
    }
}

fn say(error: &ashpd::Error) {
    let kind = match error {
        ashpd::Error::Portal(_) => "portal",
        ashpd::Error::PortalNotFound(_) => "no_portal",
        ashpd::Error::Zbus(_) => "bus",
        _ => "other",
    };
    SAID.call_once(|| {
        soyeht_platform::log::event("desktop.motion_setting_unavailable", &[("kind", kind)]);
    });
}
