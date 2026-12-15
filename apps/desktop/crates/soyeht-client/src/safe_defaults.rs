//! What the window says about the safe defaults (contract 25): the permission mode chip of an agent
//! pane's header, the trust chip of the workspace's folder and the Privacy page of Preferences. The
//! rules are the cases of `contracts/vectors/safe-defaults.json`, which the Mac passes too, and
//! every sentence is a text of the shared client policy.

use soyeht_protocol::{
    ConfigOperation, ConfigOption, ConfigType, ConfigValue, ProjectTrust,
    client_policy::{
        self, PERMISSION_CHIP_HELP, PERMISSION_FULL_ACCESS_KIND, PERMISSION_FULL_ACCESS_NOTE,
        PROJECT_TRUST_CHIP_HELP, PROJECT_TRUST_RESTRICTED_NOTE, PROJECT_TRUST_STATE_RESTRICTED,
        PROJECT_TRUST_STATE_TRUSTED, PROJECT_TRUST_TRUSTED_NOTE,
    },
};

/// One permission mode as the harness announced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mode {
    pub value: String,
    pub name: String,
    /// Approves every action without asking.
    pub full_access: bool,
}

/// The permission mode chip: the harness's own name for the confirmed mode, or for the one still
/// being applied, and whether the confirmed mode approves every action without asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionChip {
    pub config_id: String,
    pub modes: Vec<Mode>,
    pub current: Option<String>,
    pub title: String,
    pub full_access: bool,
    /// A change is being applied; the chip waits for the harness to confirm it.
    pub applying: bool,
    pub help: String,
}

/// The chip of `option`, the agent's permission selector, while `operation` is the change in
/// flight. None when the selector offers nothing to show.
pub fn permission_chip(
    option: &ConfigOption,
    operation: Option<&ConfigOperation>,
) -> Option<PermissionChip> {
    if option.r#type != ConfigType::Select || option.options.is_empty() {
        return None;
    }
    let text = |value: &ConfigValue| match value {
        ConfigValue::V0(value) => Some(value.clone()),
        ConfigValue::V1(_) => None,
    };
    let current = text(&option.current_value);
    let pending = operation
        .filter(|operation| operation.config_id == option.id)
        .and_then(|operation| text(&operation.value));
    let modes: Vec<Mode> = option
        .options
        .iter()
        .map(|choice| Mode {
            value: choice.value.clone(),
            name: choice.name.clone(),
            full_access: choice.kind.as_deref() == Some(PERMISSION_FULL_ACCESS_KIND),
        })
        .collect();
    let named = |value: &Option<String>| {
        modes
            .iter()
            .find(|mode| Some(&mode.value) == value.as_ref())
    };
    let title = named(&pending)
        .or_else(|| named(&current))
        .map(|mode| mode.name.clone())
        .or_else(|| pending.clone())
        .or_else(|| current.clone())?;
    let full_access = named(&current).is_some_and(|mode| mode.full_access);
    let help = if full_access {
        format!("{PERMISSION_FULL_ACCESS_NOTE} {PERMISSION_CHIP_HELP}")
    } else {
        PERMISSION_CHIP_HELP.to_owned()
    };
    Some(PermissionChip {
        config_id: option.id.clone(),
        applying: pending.is_some(),
        modes,
        current,
        title,
        full_access,
        help,
    })
}

/// The trust chip of a workspace's folder. An undecided folder runs as a restricted one, so it
/// reads "Restricted".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustChip {
    pub label: &'static str,
    pub restricted: bool,
    pub help: String,
}

/// None while the engine has said nothing.
pub fn trust_chip(trust: Option<&ProjectTrust>) -> Option<TrustChip> {
    let (label, restricted, note) = match trust? {
        ProjectTrust::Trusted => (
            PROJECT_TRUST_STATE_TRUSTED,
            false,
            PROJECT_TRUST_TRUSTED_NOTE,
        ),
        ProjectTrust::Undecided | ProjectTrust::Restricted => (
            PROJECT_TRUST_STATE_RESTRICTED,
            true,
            PROJECT_TRUST_RESTRICTED_NOTE,
        ),
    };
    Some(TrustChip {
        label,
        restricted,
        help: format!("{note} {PROJECT_TRUST_CHIP_HELP}"),
    })
}

/// One line of the Privacy page; a heading introduces the lines after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrivacyLine {
    pub text: &'static str,
    pub heading: bool,
}

/// The Privacy page, top to bottom: the lines the Mac shows, in the same order, except the speech
/// line, which is this platform's (the Apple recogniser is not here).
pub const PRIVACY: [PrivacyLine; 16] = [
    line(client_policy::PRIVACY_NO_TELEMETRY),
    line(client_policy::PRIVACY_LOCAL),
    line(client_policy::PRIVACY_LISTENING),
    heading(client_policy::PRIVACY_NETWORK_HEADING),
    line(client_policy::PRIVACY_NETWORK_UPDATES),
    line(client_policy::PRIVACY_NETWORK_MODELS),
    line(client_policy::PRIVACY_NETWORK_USAGE),
    line(client_policy::PRIVACY_NETWORK_ADAPTERS),
    line(client_policy::PRIVACY_NETWORK_SPEECH_DESKTOP),
    line(client_policy::PRIVACY_NETWORK_AGENTS),
    line(client_policy::PRIVACY_NETWORK_PROVIDERS),
    line(client_policy::PRIVACY_NETWORK_WEB),
    line(client_policy::PRIVACY_CRASHES),
    line(client_policy::PRIVACY_LICENCE),
    line(client_policy::PRIVACY_PLATFORMS),
    line(client_policy::PRIVACY_POLICY_POINTER),
];

const fn line(text: &'static str) -> PrivacyLine {
    PrivacyLine {
        text,
        heading: false,
    }
}

const fn heading(text: &'static str) -> PrivacyLine {
    PrivacyLine {
        text,
        heading: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cases, text};
    use serde_json::{Value, json};

    fn option(case: &Value) -> ConfigOption {
        serde_json::from_value(json!({
            "id": "mode", "name": "Mode", "category": "mode", "type": "select",
            "currentValue": if case["current"].is_null() { json!(false) } else { case["current"].clone() },
            "options": case["options"],
        }))
        .unwrap()
    }

    fn operation(case: &Value) -> Option<ConfigOperation> {
        let value = case["pending"].as_str()?;
        Some(
            serde_json::from_value(json!({
                "operationId": "o", "configId": "mode", "value": value, "startedAt": "now",
            }))
            .unwrap(),
        )
    }

    #[test]
    fn the_permission_chip_is_the_cases_of_the_vector() {
        for case in cases("safe-defaults", "permissionChip") {
            let name = &case["name"];
            let shown = permission_chip(&option(&case), operation(&case).as_ref());
            let expected = case["shown"].as_bool().unwrap_or(true);
            assert_eq!(shown.is_some(), expected, "{name}");
            let Some(chip) = shown else { continue };
            assert_eq!(chip.title, text(&case["title"]), "{name}");
            assert_eq!(chip.full_access, case["fullAccess"], "{name}");
            assert_eq!(chip.applying, case["applying"], "{name}");
            assert_eq!(
                chip.help.starts_with(PERMISSION_FULL_ACCESS_NOTE),
                chip.full_access,
                "{name}: only a full access chip leads with the warning"
            );
            assert!(chip.help.ends_with(PERMISSION_CHIP_HELP), "{name}");
        }
    }

    #[test]
    fn a_selector_with_nothing_to_choose_has_no_chip() {
        let mut empty = option(&cases("safe-defaults", "permissionChip")[0]);
        empty.options.clear();
        assert_eq!(permission_chip(&empty, None), None);
    }

    #[test]
    fn the_trust_chip_is_the_cases_of_the_vector() {
        for case in cases("safe-defaults", "trustChip") {
            let name = &case["name"];
            let trust: Option<ProjectTrust> = (!case["trust"].is_null())
                .then(|| serde_json::from_value(case["trust"].clone()).unwrap());
            let chip = trust_chip(trust.as_ref());
            assert_eq!(chip.is_some(), case["shown"], "{name}");
            let Some(chip) = chip else { continue };
            assert_eq!(chip.restricted, case["restricted"], "{name}");
            assert_eq!(chip.label, text(&case["label"]), "{name}");
            assert!(chip.help.ends_with(PROJECT_TRUST_CHIP_HELP), "{name}");
        }
    }

    #[test]
    fn the_privacy_page_has_one_heading_and_ends_on_the_policy() {
        let headings: Vec<_> = PRIVACY.iter().filter(|line| line.heading).collect();
        assert_eq!(headings.len(), 1);
        assert_eq!(headings[0].text, client_policy::PRIVACY_NETWORK_HEADING);
        assert!(PRIVACY.iter().all(|line| !line.text.is_empty()));
        assert!(
            PRIVACY
                .iter()
                .all(|line| line.text != client_policy::PRIVACY_NETWORK_SPEECH),
            "there is no Apple speech on this platform"
        );
        assert_eq!(PRIVACY[0].text, client_policy::PRIVACY_NO_TELEMETRY);
        assert_eq!(PRIVACY[15].text, client_policy::PRIVACY_POLICY_POINTER);
    }
}
