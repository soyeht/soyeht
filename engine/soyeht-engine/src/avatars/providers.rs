//! The image providers of the catalogue and the keys the person gives them (ADR 0181, contract 19
//! section 11): the same catalogue and the same vault `soyeht avatar providers` and `soyeht avatar
//! key set` use, reached by every client of the person.
//!
//! The key is the one secret here. It is read from the request into a [`Secret`] (which prints
//! nothing), written to the vault and dropped; it is in no reply, event, receipt or log line (a
//! failure says its kind), and the engine passes it to no program. The reads and writes touch a
//! few small files and so run as the work of a request, off the Core lock.

use crate::core::Core;
use crate::dispatch::Outcome;
use crate::errors::{self, Result};
use crate::{model, offload::Offload};
use serde_json::Value;
use soyeht_image::{Descriptor, Error as ImageError, Secret, Vault};
use soyeht_protocol::{
    AvatarImageLicense, AvatarImageProvider, AvatarProviderKeyResult, AvatarProvidersResult,
    limits, method,
};
use std::{path::PathBuf, time::Duration};

/// How long a read or write of the vault may take before the request is answered with an error.
const WORK_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) fn handles(method: &str) -> bool {
    matches!(
        method,
        method::AVATAR_PROVIDERS
            | method::AVATAR_PROVIDER_KEY_SET
            | method::AVATAR_PROVIDER_KEY_CLEAR
    )
}

pub(crate) fn request(core: &Core, method: &str, params: &Value) -> Result<Outcome> {
    let data = core.directory.clone();
    match method {
        method::AVATAR_PROVIDERS => Ok(providers(data)),
        method::AVATAR_PROVIDER_KEY_SET => key_set(data, params),
        method::AVATAR_PROVIDER_KEY_CLEAR => key_clear(data, params),
        _ => Err(errors::internal("Method is not an image provider method")),
    }
}

/// What went wrong with a provider or a key, in a fixed phrase: the image crate's errors carry no
/// key and no path (their text is fixed), so they may be said. A failure of the vault's files
/// says `failed` (what the engine was doing when it did not work), and the log gets its kind.
fn refused_when(error: ImageError, failed: &'static str) -> errors::Error {
    match error {
        ImageError::UnknownProvider(_) => errors::not_found("No image provider has that id"),
        ImageError::Io(kind) => {
            soyeht_platform::log::event(
                "engine.avatar_provider_vault_failed",
                &[("kind", &format!("{kind:?}"))],
            );
            errors::internal(failed)
        }
        ImageError::Data(_) => errors::internal(failed),
        other => errors::invalid(other.to_string()),
    }
}

fn refused(error: ImageError) -> errors::Error {
    refused_when(error, "The image providers could not be read")
}

/// The provider as a client reads it: the entry, and whether and where the vault has a key for it.
fn wire(descriptor: &Descriptor, vault: &Vault) -> Result<AvatarImageProvider> {
    let hosts = vault.hosts(&descriptor.id).map_err(refused)?;
    let entry = model::to_value(descriptor)?;
    let words = |field: &str| -> Vec<String> {
        match &entry[field] {
            Value::Array(items) => items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect(),
            Value::String(word) => vec![word.clone()],
            _ => Vec::new(),
        }
    };
    Ok(AvatarImageProvider {
        id: descriptor.id.clone(),
        name: descriptor.name.clone(),
        summary: descriptor.summary.clone(),
        locality: words("locality").pop().unwrap_or_default(),
        sends: words("sends"),
        license: AvatarImageLicense {
            name: descriptor.license.name.clone(),
            commercial_use: descriptor.license.commercial_use,
        },
        needs_key: descriptor.needs_key,
        key_set: !hosts.is_empty(),
        key_hosts: hosts,
        endpoint: descriptor.endpoint.clone(),
        model: descriptor.model.clone(),
        takes_model: descriptor.adapter.takes_model(),
    })
}

/// A reply the work makes, applied as it is.
fn reply(message: &'static str, work: impl FnOnce() -> Result<Value> + Send + 'static) -> Outcome {
    Outcome::Offload(Offload::new(
        message,
        WORK_TIMEOUT,
        work,
        |_core, answer| Ok(Outcome::Reply(answer?)),
    ))
}

fn providers(data: PathBuf) -> Outcome {
    let listed = reply("Reading the image providers took too long", move || {
        let vault = Vault::new(&data);
        let providers = soyeht_image::registry()
            .map_err(refused)?
            .iter()
            .map(|descriptor| wire(descriptor, &vault))
            .collect::<Result<Vec<_>>>()?;
        model::to_value(&AvatarProvidersResult { providers })
    });
    match listed {
        Outcome::Offload(offload) => Outcome::Offload(offload.concurrent()),
        other => other,
    }
}

/// A string field of the request, read without a typed parse: a parse error of the serializer
/// can quote the value it refused, and the key must not travel into a message.
fn text<'a>(params: &'a Value, field: &str, longest: usize) -> Result<Option<&'a str>> {
    match params.get(field) {
        None => Ok(None),
        Some(Value::String(text)) if !text.is_empty() && text.chars().count() <= longest => {
            Ok(Some(text))
        }
        Some(_) => Err(errors::invalid(format!(
            "`{field}` is a text of 1 to {longest} characters"
        ))),
    }
}

fn provider_and_endpoint(params: &Value) -> Result<(&str, Option<&str>)> {
    let id = text(params, "providerId", limits::AVATAR_CATALOGUE_ID_CHARS)?
        .ok_or_else(|| errors::invalid("An image provider is named by its `providerId`"))?;
    let endpoint = text(params, "endpoint", limits::AVATAR_IMAGE_ENDPOINT_CHARS)?;
    Ok((id, endpoint))
}

fn key_set(data: PathBuf, params: &Value) -> Result<Outcome> {
    let (id, endpoint) = provider_and_endpoint(params)?;
    let key = text(params, "key", limits::AVATAR_IMAGE_KEY_CHARS)?
        .map(Secret::new)
        .ok_or_else(|| errors::invalid("A key is given as `key`"))?;
    let (id, endpoint) = (id.to_owned(), endpoint.map(str::to_owned));
    Ok(reply("Storing the key took too long", move || {
        let descriptor = soyeht_image::find(&id).map_err(refused)?;
        if !descriptor.needs_key {
            return Err(errors::invalid("This provider does not use a key"));
        }
        let host = descriptor.key_host(endpoint.as_deref()).map_err(refused)?;
        // `keyHosts` lists it, and a reply that does not fit the contract is no reply: an address
        // longer than the list's item is no address a key is stored for.
        if host.chars().count() > limits::AVATAR_IMAGE_TEXT_CHARS {
            return Err(errors::invalid(
                "The address is too long to store a key for",
            ));
        }
        let vault = Vault::new(&data);
        vault
            .set(&id, &host, key.expose())
            .map_err(|error| refused_when(error, "The key could not be saved"))?;
        model::to_value(&AvatarProviderKeyResult {
            provider: wire(&descriptor, &vault)?,
        })
    }))
}

fn key_clear(data: PathBuf, params: &Value) -> Result<Outcome> {
    let (id, endpoint) = provider_and_endpoint(params)?;
    let (id, endpoint) = (id.to_owned(), endpoint.map(str::to_owned));
    Ok(reply("Forgetting the key took too long", move || {
        let descriptor = soyeht_image::find(&id).map_err(refused)?;
        let host = endpoint
            .as_deref()
            .map(soyeht_image::host_of)
            .transpose()
            .map_err(refused)?;
        let vault = Vault::new(&data);
        vault
            .clear(&id, host.as_deref())
            .map_err(|error| refused_when(error, "The key could not be removed"))?;
        model::to_value(&AvatarProviderKeyResult {
            provider: wire(&descriptor, &vault)?,
        })
    }))
}
