//! Codex: a personal access token, then the ChatGPT login in `auth.json`, both sent to the
//! ChatGPT usage endpoint, then a disposable `codex app-server`. This is CodexBar's automatic
//! order (`CodexProviderDescriptor.resolveStrategies`: `[pat, oauth, cli]`).

mod app_server;
mod token;

use super::{
    Failure, ParsedReading, Source, WEEK_MINUTES, env_dir, epoch_value, is_about, number,
    percent_window, window_name,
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

/// One window with its length in minutes, before the session/week placement.
struct Lane {
    minutes: Option<u64>,
    window: Window,
}

/// CodexBar places windows by length: when both state one, the shorter is primary and the
/// longer secondary (the five hours before the week), whatever order the response used. When
/// one states none, the response's order stands, except that a weekly window goes second.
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
        let credits = &document["credits"];
        // Every yes is one the reply states: a missing, null or unreadable field is not one.
        let going_on = limits["allowed"] == true
            && limits["limit_reached"] == false
            && matches!(
                document["spend_control"]["reached"],
                Value::Null | Value::Bool(false)
            )
            && document["rate_limit_reached_type"].is_null();
        let credits_left = credits["unlimited"] == true
            || number(&credits["balance"]).is_some_and(|balance| balance > 0.0);
        going_on && credits["has_credits"] == true && credits_left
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
    // No `allowed` in this shape, and no reply of it has been seen with a full window while
    // credits pay, so its windows keep their plain names (contract 10).
    on_credits: |_| false,
};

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
        let mut name = minutes.map_or_else(|| fallback.to_owned(), window_name);
        // A window drawn as 100 % that did not stop the work says why, in its name. The full
        // ring stays: the included window is used up.
        if on_credits && percent.round() >= 100.0 {
            name.push_str(", on credits");
        }
        let window = percent_window(percent, resets_at, &name)?;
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
        assert_eq!(reading.primary.clone().unwrap().label, "5-hour");
        assert_eq!(reading.primary.clone().unwrap().used, 0.07);
        let weekly = reading.secondary.unwrap();
        assert_eq!(weekly.label, "Weekly");
        assert_eq!(weekly.resets_at, "2027-01-15T08:00:00Z");
    }

    /// The names of the windows a reply lists, each given as its length in minutes.
    fn names(first: Option<u64>, second: Option<u64>) -> (String, Option<String>) {
        let lane = |minutes: Option<u64>| json!({"usedPercent": 10, "windowDurationMins": minutes});
        let reading = parse_rate_limits(&json!({"rateLimits": {
            "primary": lane(first), "secondary": lane(second)
        }}))
        .unwrap();
        let secondary = reading.secondary.map(|window| window.label);
        (reading.primary.unwrap().label, secondary)
    }

    #[test]
    fn only_a_window_without_a_length_is_current() {
        for none in [None, Some(0)] {
            let (primary, secondary) = names(none, none);
            assert_eq!(primary, "Current window", "{none:?}");
            assert_eq!(secondary.as_deref(), Some("Secondary window"), "{none:?}");
        }
    }

    #[test]
    fn the_shorter_of_two_stated_lengths_is_primary() {
        let month = Some(30 * 1440);
        for (first, second, primary, secondary) in [
            (month, Some(300), "5-hour", "Monthly"),
            (Some(300), month, "5-hour", "Monthly"),
            (Some(10_080), Some(10_079), "Weekly", "Weekly"),
        ] {
            let read = names(first, second);
            assert_eq!(read, (primary.into(), Some(secondary.into())));
        }
    }

    #[test]
    fn equal_lengths_and_a_missing_one_keep_the_reply_order_except_for_a_week() {
        for (first, second, primary, secondary) in [
            (Some(300), Some(300), "5-hour", "5-hour"),
            // A weekly window goes second even beside one that states no length.
            (Some(10_080), None, "Secondary window", "Weekly"),
            (Some(30 * 1440), None, "Monthly", "Secondary window"),
            (None, Some(300), "Current window", "5-hour"),
            (None, Some(10_080), "Current window", "Weekly"),
        ] {
            let read = names(first, second);
            assert_eq!(read, (primary.into(), Some(secondary.into())));
        }
        let lane = |used: u64| json!({"usedPercent": used, "windowDurationMins": 300});
        let reading = parse_rate_limits(&json!({"rateLimits": {
            "primary": lane(1), "secondary": lane(2)
        }}))
        .unwrap();
        assert_eq!(reading.primary.unwrap().used, 0.01);
    }

    #[test]
    fn a_month_listed_first_is_placed_after_the_shorter_window() {
        let reading = parse_usage(&json!({"rate_limit": {
            "primary_window": {"used_percent": 61, "limit_window_seconds": 2592000},
            "secondary_window": {"used_percent": 7, "limit_window_seconds": 18000}
        }}))
        .unwrap();
        assert_eq!(reading.primary.unwrap().label, "5-hour");
        assert_eq!(reading.secondary.unwrap().label, "Monthly");
    }

    #[test]
    fn the_app_server_shape_never_says_on_credits() {
        let reading = parse_rate_limits(&json!({"rateLimits": {
            "primary": {"usedPercent": 100, "windowDurationMins": 43200},
            "credits": {"hasCredits": true, "unlimited": true, "balance": "7"},
            "spendControlReached": false,
            "rateLimitReachedType": null
        }}))
        .unwrap();
        let primary = reading.primary.unwrap();
        assert_eq!((primary.used, primary.label.as_str()), (1.0, "Monthly"));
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
