//! The usage rings of the app rail, as the Mac and the iPhone draw them. The window a ring follows, its band, its
//! opacities and its percentage are `soyeht_client::usage::Presentation`'s, which the thresholds of
//! `x-clientPolicy` drive.

use soyeht_client::{
    State,
    usage::{Band, Presentation},
};
use soyeht_protocol::{UsageProvider, UsageReading};

/// The colour band of the arc, which the view resolves to a palette role.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum GaugeBand {
    Success,
    Warning,
    Danger,
}

/// What the ring draws.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct UsageGauge {
    /// The provider's name, for the ring's description.
    pub provider: String,
    /// The name of the provider's logo (`claude`), the one the Mac and the iPhone draw it from.
    pub icon: String,
    /// The used fraction of the window the ring follows, when the reading has one.
    pub fraction: Option<f64>,
    pub band: Option<GaugeBand>,
    pub arc_opacity: f32,
    pub ring_opacity: f32,
    /// "42%", or a dash when there is no reading to say.
    pub percentage: String,
}

/// The logo a provider is drawn with: the resource names of `ProviderGlyph`.
pub(crate) fn icon_key(provider: &UsageProvider) -> &'static str {
    match provider {
        UsageProvider::Claude => "claude",
        UsageProvider::Codex => "codex",
        UsageProvider::Cursor => "cursor",
        UsageProvider::Opencode => "opencode",
        UsageProvider::Antigravity => "antigravity",
    }
}

fn reading_gauge(reading: &UsageReading) -> UsageGauge {
    let presentation = Presentation(reading);
    let emphasis = presentation.emphasis();
    UsageGauge {
        provider: reading.provider.display_name().to_owned(),
        icon: icon_key(&reading.provider).to_owned(),
        fraction: presentation.fraction(),
        band: presentation.band().map(|band| match band {
            Band::Success => GaugeBand::Success,
            Band::Warning => GaugeBand::Warning,
            Band::Danger => GaugeBand::Danger,
        }),
        arc_opacity: emphasis.arc_opacity(),
        ring_opacity: emphasis.ring_opacity(),
        percentage: presentation.percentage(),
    }
}

/// Every provider's meter, in the engine's order: the rings of the app rail.
pub(crate) fn gauges(state: &State) -> Vec<UsageGauge> {
    state.usage().iter().map(reading_gauge).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use soyeht_client::Event;

    fn reading(provider: &str, state: &str, used: f64) -> Value {
        json!({
            "provider": provider, "state": state, "source": "claude_cli_usage",
            "fetchedAt": "2026-11-04T12:00:00Z",
            "primary": {"label": "Weekly", "used": used, "resetsAt": "2026-11-10T00:00:00Z"},
        })
    }

    fn rings(readings: Vec<Value>) -> Vec<UsageGauge> {
        let mut state = State::default();
        let readings = readings
            .into_iter()
            .map(|value| serde_json::from_value(value).unwrap())
            .collect();
        state.apply(Event::Usage(readings));
        gauges(&state)
    }

    #[test]
    fn the_rail_has_a_ring_for_every_meter_in_the_engines_order() {
        let rings = rings(vec![
            reading("claude", "ok", 0.1),
            reading("codex", "ok", 0.6),
        ]);
        let names: Vec<_> = rings.iter().map(|ring| ring.provider.as_str()).collect();
        assert_eq!(names, ["Claude", "Codex"]);
        assert_eq!(rings[1].icon, "codex");
        assert_eq!(rings[1].fraction, Some(0.6));
        assert_eq!(rings[1].percentage, "60%");
        assert_eq!((rings[1].arc_opacity, rings[1].ring_opacity), (1.0, 1.0));
        assert!(gauges(&State::default()).is_empty());
    }

    #[test]
    fn the_band_follows_the_thresholds_of_the_contract() {
        for (used, band) in [
            (0.1, GaugeBand::Success),
            (0.5, GaugeBand::Warning),
            (0.8, GaugeBand::Warning),
            (0.95, GaugeBand::Danger),
        ] {
            let shown = &rings(vec![reading("claude", "ok", used)])[0];
            assert_eq!(shown.band, Some(band), "{used}");
        }
    }

    #[test]
    fn a_stale_reading_keeps_its_percentage_and_mutes_the_arc() {
        let shown = &rings(vec![reading("claude", "stale", 0.3)])[0];
        assert_eq!(shown.percentage, "30%");
        assert!(shown.arc_opacity < 1.0 && shown.arc_opacity > 0.0);
    }

    #[test]
    fn a_reading_with_no_window_is_a_dimmed_ring_and_a_dash() {
        let unavailable = json!({
            "provider": "claude", "state": "unavailable", "unavailableReason": "login_needed",
            "source": "claude_cli_usage", "fetchedAt": "2026-11-04T12:00:00Z",
        });
        let shown = &rings(vec![unavailable])[0];
        assert_eq!((shown.fraction, shown.band), (None, None));
        assert_eq!(shown.percentage, "\u{2014}");
        assert!(shown.ring_opacity < 1.0);
    }
}
