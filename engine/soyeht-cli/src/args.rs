//! What the command files share: the typed engine call and the small parameter builders. The
//! `--name value` flag parser and the argument checks are `soyeht_cli::flags`.

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use soyeht_cli::{Client, Result};

pub use soyeht_cli::flags::{Flags, boolean, invalid, number};

pub fn rpc<T: DeserializeOwned + Serialize>(
    client: &mut Client,
    method: &str,
    params: Value,
) -> Result<Value> {
    Ok(serde_json::to_value(client.request::<T>(method, params)?)?)
}

pub fn insert(params: &mut Map<String, Value>, name: &str, value: &str) {
    params.insert(name.into(), json!(value));
}

pub fn optional(params: &mut Map<String, Value>, name: &str, value: Option<&str>) {
    if let Some(value) = value {
        insert(params, name, value);
    }
}
