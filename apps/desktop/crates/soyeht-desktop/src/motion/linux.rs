//! The desktop portal (`org.freedesktop.portal.Settings`), which GPUI reads the appearance from.

use ashpd::desktop::settings::{ReducedMotion, Settings};

/// The portal's `reduced-motion` preference; a portal without that key is asked for GNOME's
/// animations switch.
pub(super) async fn reduced() -> Option<bool> {
    let settings = match Settings::new().await {
        Ok(settings) => settings,
        Err(_error) => {
            // No session bus or no portal: there is no setting to follow.
            soyeht_platform::log::event("desktop.motion_setting_unavailable", &[]);
            return None;
        }
    };
    if let Ok(preference) = settings.reduced_motion().await {
        return Some(preference == ReducedMotion::ReducedMotion);
    }
    // An older portal has no such key.
    let animations = settings
        .read::<bool>("org.gnome.desktop.interface", "enable-animations")
        .await;
    match animations {
        Ok(animations) => Some(!animations),
        Err(_error) => None,
    }
}
