//! The adapters: how one edit reaches a provider and how its picture comes back. Each speaks one
//! protocol (`Adapter`), and the catalogue entry names which. Nothing here knows a model; the
//! model name travels in the entry or in the person's choice.

mod comfy;
mod openai;

use crate::{
    catalogue::{Adapter, Choice},
    check::MAX_SIDE,
    decode::{DecodeError, decode_png},
    error::{Error, Result},
};
use soyeht_platform::secret::Secret;
use std::{
    io::Cursor,
    path::Path,
    time::{Duration, Instant},
};

/// How many times a 429 rate-limit answer is tried again after the first attempt.
const MAX_RATE_LIMIT_RETRIES: u32 = 2;
/// Longest wait honoured from a 429 answer.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);
/// Wait used when a 429 answer gives no delay of its own.
const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(1);

/// One edit: the picture, what to change, the size of the result and a seed for the providers
/// that take one.
pub struct Edit<'a> {
    pub source: &'a Path,
    pub prompt: &'a str,
    pub width: u32,
    pub height: u32,
    pub seed: Option<u64>,
}

/// Everything one adapter needs for one edit.
pub(crate) struct Job<'a> {
    pub choice: &'a Choice,
    pub key: Option<&'a Secret>,
    pub edit: &'a Edit<'a>,
    pub timeout: Duration,
}

/// Sleeps for a 429's `retry_after` (clamped) when it fits before `deadline`.
pub(super) fn sleep_retry_after(asked: Option<Duration>, deadline: Instant) -> Result<()> {
    let wait = asked.unwrap_or(DEFAULT_RETRY_AFTER).min(MAX_RETRY_AFTER);
    if deadline.saturating_duration_since(Instant::now()) <= wait {
        return Err(Error::RateLimited(asked));
    }
    std::thread::sleep(wait);
    Ok(())
}

/// Runs `step`, retrying 429 rate-limit answers up to `MAX_RATE_LIMIT_RETRIES` times before
/// `deadline`.
pub(super) fn retry_rate_limited<T>(
    deadline: Instant,
    mut step: impl FnMut(Duration) -> Result<T>,
) -> Result<T> {
    let mut retries = 0;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let asked = match step(left) {
            Err(Error::RateLimited(asked)) if retries < MAX_RATE_LIMIT_RETRIES => asked,
            other => return other,
        };
        sleep_retry_after(asked, deadline)?;
        retries += 1;
    }
}

/// Runs one edit and returns the PNG the provider made. `key` is the person's own key for this
/// address (`Vault::key_for`); it is sent only to a provider whose entry needs one, and only over
/// https or to this computer.
pub fn edit(
    choice: &Choice,
    key: Option<&Secret>,
    edit: &Edit<'_>,
    timeout: Duration,
) -> Result<Vec<u8>> {
    if edit.width == 0 || edit.height == 0 || edit.width > MAX_SIDE || edit.height > MAX_SIDE {
        return Err(Error::Picture("empty or larger than 2048 pixels on a side"));
    }
    let multiple = choice.descriptor.size_multiple.max(1);
    if !edit.width.is_multiple_of(multiple) || !edit.height.is_multiple_of(multiple) {
        return Err(Error::SourceSize {
            width: edit.width,
            height: edit.height,
            multiple,
        });
    }
    let key = match (choice.descriptor.needs_key, key) {
        (true, None) => return Err(Error::MissingKey),
        (true, Some(key)) => Some(key),
        (false, _) => None,
    };
    if key.is_some() && choice.endpoint.scheme() != "https" && !choice.is_loopback() {
        return Err(Error::InvalidEndpoint(
            "a key is sent only over https or to this computer",
        ));
    }
    let deadline = Instant::now() + timeout;
    let picture = match choice.descriptor.adapter {
        Adapter::OpenaiImages => retry_rate_limited(deadline, |timeout| {
            openai::edit(&Job {
                choice,
                key,
                edit,
                timeout,
            })
        })?,
        Adapter::Comfyui => comfy::edit(&Job {
            choice,
            key,
            edit,
            timeout,
        })?,
    };
    let decoded = decode_png(Cursor::new(&picture), MAX_SIDE).map_err(|error| match error {
        DecodeError::Unreadable => Error::BadResponse("the picture is damaged or not a PNG"),
        DecodeError::Size => {
            Error::BadResponse("the picture is empty or larger than 2048 pixels on a side")
        }
    })?;
    if (decoded.width, decoded.height) != (edit.width, edit.height) {
        return Err(Error::BadResponse(
            "the picture is not the size of the source",
        ));
    }
    Ok(picture)
}
