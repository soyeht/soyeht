// Generated from contracts/protocol.json. Do not edit.

use serde_json::Value;

/// Why the engine refuses a `settings.get` or `settings.set`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingError {
    /// The key is not one of `x-settings`.
    Unknown,
    /// The value has the wrong type or is out of bounds.
    Invalid,
}

pub const TERMINAL_DEFAULT_COLS: &str = "terminal.defaultCols";
pub const TERMINAL_DEFAULT_ROWS: &str = "terminal.defaultRows";
pub const RECORD_DEFAULT: &str = "record.default";
pub const POWER_KEEP_AWAKE: &str = "power.keepAwake";
pub const POWER_KEEP_AWAKE_ONLY_WHILE_AGENTS_WORK: &str = "power.keepAwakeOnlyWhileAgentsWork";
pub const POWER_BATTERY_FLOOR_PERCENT: &str = "power.batteryFloorPercent";
/// What `power.batteryFloorPercent` may be: the choices a client offers, and the only values stored.
pub const POWER_BATTERY_FLOOR_PERCENT_CHOICES: &[i64] = &[10, 20, 30, 50, 100];
pub const HARNESS_PREFERRED_ID: &str = "harness.preferredId";
pub const HARNESS_DEFAULT_MODE_PREFIX: &str = "harness.defaultMode.";

/// Every setting that stands alone.
pub const KEYS: &[&str] = &[
    TERMINAL_DEFAULT_COLS,
    TERMINAL_DEFAULT_ROWS,
    RECORD_DEFAULT,
    POWER_KEEP_AWAKE,
    POWER_KEEP_AWAKE_ONLY_WHILE_AGENTS_WORK,
    POWER_BATTERY_FLOOR_PERCENT,
    HARNESS_PREFERRED_ID,
];

/// The key of the `harness.defaultMode.<harnessId>` setting for `harness_id`.
pub fn harness_default_mode_key(harness_id: &str) -> String {
    format!("{HARNESS_DEFAULT_MODE_PREFIX}{harness_id}")
}

/// The `harnessId` of a `harness.defaultMode.<harnessId>` key, when `key` is one.
pub fn harness_default_mode_key_parameter(key: &str) -> Option<&str> {
    key.strip_prefix(HARNESS_DEFAULT_MODE_PREFIX)
        .filter(|harness_id| (1..=128).contains(&harness_id.len()))
}

/// The value a setting has until someone changes it.
pub fn default_value(key: &str) -> Result<Value, SettingError> {
    Ok(match key {
        TERMINAL_DEFAULT_COLS => Value::from(80),
        TERMINAL_DEFAULT_ROWS => Value::from(24),
        RECORD_DEFAULT => Value::Bool(true),
        POWER_KEEP_AWAKE => Value::Bool(false),
        POWER_KEEP_AWAKE_ONLY_WHILE_AGENTS_WORK => Value::Bool(false),
        POWER_BATTERY_FLOOR_PERCENT => Value::from(20),
        HARNESS_PREFERRED_ID => Value::String("".into()),
        key if harness_default_mode_key_parameter(key).is_some() => Value::String("".into()),
        _ => return Err(SettingError::Unknown),
    })
}

/// Whether `value` may be stored under `key`.
pub fn validate(key: &str, value: &Value) -> Result<(), SettingError> {
    let accepted = match key {
        TERMINAL_DEFAULT_COLS => value.as_i64().is_some_and(|n| (1..=1000).contains(&n)),
        TERMINAL_DEFAULT_ROWS => value.as_i64().is_some_and(|n| (1..=1000).contains(&n)),
        RECORD_DEFAULT => value.is_boolean(),
        POWER_KEEP_AWAKE => value.is_boolean(),
        POWER_KEEP_AWAKE_ONLY_WHILE_AGENTS_WORK => value.is_boolean(),
        POWER_BATTERY_FLOOR_PERCENT => value
            .as_i64()
            .is_some_and(|n| [10, 20, 30, 50, 100].contains(&n)),
        HARNESS_PREFERRED_ID => value
            .as_str()
            .is_some_and(|text| text.len() <= 128 && !text.contains('\0')),
        key if harness_default_mode_key_parameter(key).is_some() => value
            .as_str()
            .is_some_and(|text| text.len() <= 128 && !text.contains('\0')),
        _ => return Err(SettingError::Unknown),
    };
    if accepted {
        Ok(())
    } else {
        Err(SettingError::Invalid)
    }
}
