//! Codex: a personal access token, then the ChatGPT login in `auth.json`, both sent to the
//! ChatGPT usage endpoint, then a disposable `codex app-server`. This is CodexBar's automatic
//! order (`CodexProviderDescriptor.resolveStrategies`: `[pat, oauth, cli]`).

mod app_server;
mod token;

use super::{
    Failure, ParsedReading, Source, env_dir, epoch_value, length_name, number, percent_window,
};
use crate::{Window, host::Host};
use serde_json::Value;
use std::path::PathBuf;

pub(crate) fn chain() -> Vec<Box<dyn Source>> {
    vec![
        Box::new(token::AccessTokenSource),
        Box::new(token::AccountSource),
        Box::new(app_server::AppServerSource),
    ]
}

/// `$CODEX_HOME`, else `~/.codex`.
fn codex_home(host: &dyn Host) -> Option<PathBuf> {
    env_dir(host, "CODEX_HOME").or_else(|| host.home().map(|home| home.join(".codex")))
}

const SESSION_MINUTES: u64 = 5 * 60;
const WEEK_MINUTES: u64 = 7 * 24 * 60;
const MONTH_MINUTES: u64 = 30 * 24 * 60;

/// Whether a window of `minutes` is the `expected` one, with the 5 % slack Codex's own client
/// allows when it names a window (a month is 28.5 to 31.5 days).
fn is_about(minutes: u64, expected: u64) -> bool {
    (expected * 95..=expected * 105).contains(&minutes.saturating_mul(100))
}

/// The name of a window: the known lengths by name, any other by its own length, and the
/// lane's fallback only when the response gave none.
fn label(minutes: Option<u64>, fallback: &'static str) -> String {
    match minutes {
        None => fallback.to_owned(),
        Some(minutes) if is_about(minutes, WEEK_MINUTES) => "Weekly".to_owned(),
        Some(minutes) if is_about(minutes, MONTH_MINUTES) => "Monthly".to_owned(),
        Some(minutes) if is_about(minutes, SESSION_MINUTES) => {
            format!("{} window", length_name(SESSION_MINUTES))
        }
        Some(minutes) => format!("{} window", length_name(minutes)),
    }
}

/// One window with its length in minutes, before the session/week placement.
struct Lane {
    minutes: Option<u64>,
    window: Window,
}

/// CodexBar places windows by length: the shorter one is primary and the longer secondary (the
/// five hours before the week), whatever order the response used.
fn place(first: Option<Lane>, second: Option<Lane>) -> Result<ParsedReading, Failure> {
    let longer_first = |first: &Lane, second: &Lane| match (first.minutes, second.minutes) {
        (Some(first), Some(second)) => first > second,
        (Some(first), None) => is_about(first, WEEK_MINUTES),
        _ => false,
    };
    let (first, second) = match (first, second) {
        (Some(first), Some(second)) if longer_first(&first, &second) => (Some(second), Some(first)),
        (None, second) => (second, None),
        pair => pair,
    };
    let primary = first.ok_or(Failure::InvalidResponse)?.window;
    Ok(ParsedReading::windows(
        primary,
        second.map(|lane| lane.window),
    ))
}

/// The field names of one response shape.
struct Shape {
    container: &'static str,
    windows: [&'static str; 2],
    percent: &'static str,
    reset: &'static str,
    /// The window length in minutes.
    minutes: fn(&Value) -> Option<u64>,
    /// Whether the reply says credits pay for work beyond a full window.
    on_credits: fn(&Value) -> bool,
}

/// The ChatGPT usage response: `rate_limit.primary_window` and `secondary_window`, each
/// `{used_percent, reset_at (Unix seconds), limit_window_seconds}`.
const USAGE_SHAPE: Shape = Shape {
    container: "rate_limit",
    windows: ["primary_window", "secondary_window"],
    percent: "used_percent",
    reset: "reset_at",
    minutes: |value| {
        value["limit_window_seconds"]
            .as_u64()
            .map(|seconds| seconds / 60)
    },
    on_credits: |document| {
        let limits = &document["rate_limit"];
        let stopped = limits["limit_reached"] == true
            || limits["allowed"] == false
            || document["spend_control"]["reached"] == true
            || !document["rate_limit_reached_type"].is_null();
        has_credits(&document["credits"], "has_credits") && !stopped
    },
};

/// The app server's `account/rateLimits/read` result: `rateLimits.primary` and `secondary`,
/// each `{usedPercent, windowDurationMins, resetsAt (Unix seconds, a number or a string)}`.
const APP_SERVER_SHAPE: Shape = Shape {
    container: "rateLimits",
    windows: ["primary", "secondary"],
    percent: "usedPercent",
    reset: "resetsAt",
    minutes: |value| value["windowDurationMins"].as_u64(),
    on_credits: |result| {
        let limits = &result["rateLimits"];
        let stopped =
            limits["spendControlReached"] == true || !limits["rateLimitReachedType"].is_null();
        has_credits(&limits["credits"], "hasCredits") && !stopped
    },
};

/// The reply's own word that the account holds credits, under `has` or as unlimited.
fn has_credits(credits: &Value, has: &str) -> bool {
    credits[has] == true || credits["unlimited"] == true
}

fn parse_shape(document: &Value, shape: &Shape) -> Result<ParsedReading, Failure> {
    let limits = document
        .get(shape.container)
        .filter(|value| value.is_object())
        .ok_or(Failure::InvalidResponse)?;
    let on_credits = (shape.on_credits)(document);
    let lane = |key: &str, fallback: &'static str| -> Result<Option<Lane>, Failure> {
        let Some(value) = limits.get(key).filter(|value| value.is_object()) else {
            return Ok(None);
        };
        let percent = number(&value[shape.percent]).ok_or(Failure::InvalidResponse)?;
        let minutes = (shape.minutes)(value).filter(|minutes| *minutes > 0);
        let resets_at = epoch_value(&value[shape.reset]);
        let mut window = percent_window(percent, resets_at, &label(minutes, fallback))?;
        // A window drawn as 100 % that did not stop the work says why, in its name. The full
        // ring stays: the included window is used up.
        if on_credits && (window.used * 100.0).round() >= 100.0 {
            window.label.push_str(", on credits");
        }
        Ok(Some(Lane { minutes, window }))
    };
    place(
        lane(shape.windows[0], "Current window")?,
        lane(shape.windows[1], "Secondary window")?,
    )
}

fn parse_usage(document: &Value) -> Result<ParsedReading, Failure> {
    parse_shape(document, &USAGE_SHAPE)
}

fn parse_rate_limits(result: &Value) -> Result<ParsedReading, Failure> {
    parse_shape(result, &APP_SERVER_SHAPE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn usage_windows_are_placed_by_length() {
        let reading = parse_usage(&json!({"rate_limit": {
            "primary_window": {"used_percent": 61, "reset_at": 1800000000, "limit_window_seconds": 604800},
            "secondary_window": {"used_percent": 7, "reset_at": 1790000000, "limit_window_seconds": 18000}
        }}))
        .unwrap();
        assert_eq!(reading.primary.clone().unwrap().label, "5-hour window");
        assert_eq!(reading.primary.clone().unwrap().used, 0.07);
        let weekly = reading.secondary.unwrap();
        assert_eq!(weekly.label, "Weekly");
        assert_eq!(weekly.resets_at, "2027-01-15T08:00:00Z");
    }

    #[test]
    fn a_window_is_named_by_its_length_and_only_one_without_a_length_is_current() {
        let named = |minutes: Value| {
            let reading = parse_rate_limits(&json!({"rateLimits": {"primary": {
                "usedPercent": 10, "windowDurationMins": minutes, "resetsAt": 1800000000
            }}}))
            .unwrap();
            reading.primary.unwrap().label
        };
        for (minutes, name) in [
            (300, "5-hour window"),
            (299, "5-hour window"),
            (10_080, "Weekly"),
            (30 * 1440, "Monthly"),
            (31 * 1440, "Monthly"),
            (29 * 1440, "Monthly"),
            (28 * 1440, "28-day window"),
            (18 * 1440, "18-day window"),
            (36 * 60, "36-hour window"),
            (90, "90-minute window"),
        ] {
            assert_eq!(named(json!(minutes)), name, "{minutes}");
        }
        for none in [json!(null), json!(0)] {
            assert_eq!(named(none.clone()), "Current window", "{none}");
        }
    }

    #[test]
    fn a_month_listed_first_is_placed_after_the_shorter_window() {
        let reading = parse_usage(&json!({"rate_limit": {
            "primary_window": {"used_percent": 61, "limit_window_seconds": 2592000},
            "secondary_window": {"used_percent": 7, "limit_window_seconds": 18000}
        }}))
        .unwrap();
        assert_eq!(reading.primary.unwrap().label, "5-hour window");
        assert_eq!(reading.secondary.unwrap().label, "Monthly");
    }

    #[test]
    fn a_reset_time_is_unix_seconds_as_a_number_or_a_string() {
        let window = |reset: Value| {
            let reading = parse_rate_limits(&json!({"rateLimits": {"primary": {
                "usedPercent": 10, "windowDurationMins": 10080, "resetsAt": reset
            }}}))
            .unwrap();
            reading.primary.clone().unwrap().resets_at
        };
        assert_eq!(window(json!(1800000000)), "2027-01-15T08:00:00Z");
        assert_eq!(window(json!("1800000000")), "2027-01-15T08:00:00Z");
        assert_eq!(window(json!(" 1800000000 ")), "2027-01-15T08:00:00Z");
        for missing in [
            json!(null),
            json!(""),
            json!("soon"),
            json!("-5"),
            json!(-5),
            json!(1.5),
        ] {
            assert_eq!(window(missing.clone()), "", "{missing}");
        }
    }

    #[test]
    fn the_app_server_says_on_credits_only_for_a_full_window_that_nothing_stopped() {
        let named = |used: u64, extra: Value| {
            let mut limits = json!({"primary": {"usedPercent": used, "windowDurationMins": 43200}});
            for (key, value) in extra.as_object().unwrap() {
                limits[key.as_str()] = value.clone();
            }
            let reading = parse_rate_limits(&json!({"rateLimits": limits})).unwrap();
            reading.primary.unwrap().label
        };
        let pays = json!({"hasCredits": true, "unlimited": false});
        assert_eq!(
            named(100, json!({"credits": pays, "rateLimitReachedType": null})),
            "Monthly, on credits"
        );
        for (used, extra) in [
            (99, json!({"credits": pays})),
            (100, json!({})),
            (100, json!({"credits": null})),
            (100, json!({"credits": pays, "spendControlReached": true})),
            (
                100,
                json!({"credits": pays, "rateLimitReachedType": "rate_limit_reached"}),
            ),
        ] {
            assert_eq!(named(used, extra.clone()), "Monthly", "{used} {extra}");
        }
    }

    #[test]
    fn app_server_shape_reads_the_same_windows() {
        let reading = parse_rate_limits(&json!({"rateLimits": {
            "primary": {"usedPercent": 12.5, "windowDurationMins": 300, "resetsAt": 1790000000},
            "secondary": {"usedPercent": 40, "windowDurationMins": 10080, "resetsAt": 1800000000}
        }}))
        .unwrap();
        assert_eq!(reading.primary.clone().unwrap().used, 0.125);
        assert_eq!(reading.secondary.unwrap().label, "Weekly");
        assert_eq!(
            parse_rate_limits(&json!({"rateLimits": {}})),
            Err(Failure::InvalidResponse)
        );
    }
}
