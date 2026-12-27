//! One request of an adapter, sent by the runner's `curl` (`soyeht_process::curl`), and what its
//! answer means: a success, or the error that status or failure stands for.

use crate::error::{Error, Result};
use serde_json::Value;
use soyeht_platform::secret::Secret;
use soyeht_process::curl::{self, Invalid, Request, SendError};
use std::time::Duration;

/// The most an answer may hold: an image as base64 inside a JSON document.
const MAX_RESPONSE_BYTES: usize = 48 * 1024 * 1024;
/// Longest text of the service's own error message that is kept.
const REASON_CHARS: usize = 200;
/// `curl` exit codes for timeout, cut transfer, non-HTTP reply, and oversized answer.
const CURL_UNSUPPORTED_OR_HTTP09: i32 = 1;
const CURL_WEIRD_SERVER_REPLY: i32 = 8;
const CURL_PARTIAL_FILE: i32 = 18;
const CURL_TIMED_OUT: i32 = 28;
const CURL_GOT_NOTHING: i32 = 52;
const CURL_RECV_ERROR: i32 = 56;
const CURL_FILESIZE_EXCEEDED: i32 = 63;

pub(crate) fn invalid(_: Invalid) -> Error {
    Error::InvalidRequest("a value curl cannot be given")
}

/// A new request to `url`.
pub(crate) fn request(url: &str, https_only: bool) -> Result<Request> {
    let request = Request::new(url).map_err(invalid)?;
    Ok(if https_only {
        request.https_only()
    } else {
        request
    })
}

/// Sends `request` and returns the body of a success. `key` is the key the request carries, so
/// that the service's own words never repeat it.
pub(crate) fn send(request: Request, key: Option<&Secret>, timeout: Duration) -> Result<Vec<u8>> {
    send_limited(request, key, timeout, MAX_RESPONSE_BYTES)
}

fn send_limited(
    request: Request,
    key: Option<&Secret>,
    timeout: Duration,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let response = request
        .send(&curl::system_program(), timeout, max_bytes)
        .map_err(|error| match error {
            SendError::Exit(Some(CURL_TIMED_OUT)) => Error::TimedOut,
            SendError::Exit(Some(CURL_PARTIAL_FILE | CURL_GOT_NOTHING | CURL_RECV_ERROR)) => {
                Error::BadResponse("the answer was cut off")
            }
            SendError::Exit(Some(CURL_FILESIZE_EXCEEDED))
            | SendError::Run(soyeht_process::Error::OutputTooLarge { .. }) => {
                Error::BadResponse("the answer was too large")
            }
            SendError::Exit(Some(CURL_UNSUPPORTED_OR_HTTP09 | CURL_WEIRD_SERVER_REPLY))
            | SendError::Malformed => Error::BadResponse("not an HTTP answer"),
            SendError::Run(error) if error.timed_out() => Error::TimedOut,
            SendError::Run(_) | SendError::Exit(_) => Error::Unreachable,
        })?;
    match response.status {
        200..=299 => Ok(response.body),
        401 | 403 => Err(Error::Unauthorized),
        429 => Err(Error::RateLimited(retry_after(&response.body))),
        status => Err(Error::Provider {
            status,
            reason: reason(&response.body, key),
        }),
    }
}

/// [`send`], and the body read as JSON.
pub(crate) fn send_json(
    request: Request,
    key: Option<&Secret>,
    timeout: Duration,
) -> Result<Value> {
    serde_json::from_slice(&send(request, key, timeout)?)
        .map_err(|_| Error::BadResponse("not JSON"))
}

/// How long the service asks to wait, when the JSON of a 429 says it (in seconds).
fn retry_after(body: &[u8]) -> Option<Duration> {
    // ignored: an answer that is not JSON names no time.
    let value: Value = serde_json::from_slice(body).ok()?;
    let seconds = value
        .get("retry_after")
        .or_else(|| value.pointer("/error/retry_after"))
        .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.ceil() as u64)))?;
    Some(Duration::from_secs(seconds))
}

/// The service's own short explanation, from `{"error":{"message":"..."}}` or `{"error":"..."}`,
/// with anything unprintable dropped and the key, if the service repeated it, taken out.
fn reason(body: &[u8], key: Option<&Secret>) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let error = value.get("error")?;
    let mut text = error.get("message").unwrap_or(error).as_str()?.to_owned();
    if let Some(key) = key.map(Secret::expose).filter(|key| !key.is_empty()) {
        text = text.replace(key, "[key]");
    }
    let text: String = text
        .chars()
        .filter(|character| !character.is_control())
        .take(REASON_CHARS)
        .collect();
    Some(text).filter(|text| !text.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_reason_is_short_printable_and_never_holds_the_key() {
        let long = "x".repeat(500);
        let body = format!(r#"{{"error":{{"message":"a\u0007{long}"}}}}"#);
        assert_eq!(
            reason(body.as_bytes(), None).unwrap().chars().count(),
            REASON_CHARS
        );
        assert_eq!(
            reason(br#"{"error":"plain"}"#, None).as_deref(),
            Some("plain")
        );
        assert_eq!(reason(b"not json", None), None);
        let key = Secret::new("sk-abc123");
        let echoed = br#"{"error":{"message":"Incorrect key sk-abc123 provided"}}"#;
        assert_eq!(
            reason(echoed, Some(&key)).as_deref(),
            Some("Incorrect key [key] provided")
        );
    }

    fn raw_server(reply: &'static [u8]) -> String {
        use std::io::{Read, Write};
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
        let listener = soyeht_platform::net::listen(addr).unwrap();
        let bound = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                // ignored: tests only drain the request before writing the raw reply
                let _ = stream.read(&mut buf);
                // ignored: peer may close early
                let _ = stream.write_all(reply);
            }
        });
        format!("http://{bound}")
    }

    #[test]
    fn image_oversized_cut_and_non_http_answers_are_bad_responses_not_unreachable() {
        let timeout = Duration::from_secs(10);
        let big = raw_server(
            b"HTTP/1.1 200 OK\r\nContent-Length: 200\r\nConnection: close\r\n\r\n\
            aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\
            aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\
            aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        );
        let req = request(&big, false).unwrap();
        let err = send_limited(req, None, timeout, 64).unwrap_err();
        assert!(
            matches!(err, Error::BadResponse(msg) if msg.contains("large")),
            "{err}"
        );
        let cut =
            raw_server(b"HTTP/1.1 200 OK\r\nContent-Length: 500\r\nConnection: close\r\n\r\nhi");
        let req = request(&cut, false).unwrap();
        let err = send_limited(req, None, timeout, 1000).unwrap_err();
        assert!(
            matches!(err, Error::BadResponse(msg) if msg.contains("cut")),
            "{err}"
        );
        let raw = raw_server(b"not http at all\r\n\r\n");
        let req = request(&raw, false).unwrap();
        let err = send_limited(req, None, timeout, 1000).unwrap_err();
        assert!(matches!(err, Error::BadResponse(_)), "{err}");
    }
}
