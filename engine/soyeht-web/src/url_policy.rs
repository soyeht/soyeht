use url::{Host, Url};

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedUrl {
    value: String,
    host: String,
}

impl NormalizedUrl {
    pub fn parse(input: &str) -> Result<Self> {
        let input = input.trim();
        if input.is_empty() {
            return Err(Error::EmptyUrl);
        }
        if input.chars().any(char::is_control) || input.chars().any(char::is_whitespace) {
            return Err(Error::InvalidUrl);
        }
        let parsed = if has_scheme_separator(input) || has_non_port_scheme(input) {
            Url::parse(input).map_err(|_| Error::InvalidUrl)?
        } else {
            parse_bare(input)?
        };
        from_url(parsed)
    }

    pub fn as_str(&self) -> &str {
        &self.value
    }

    pub fn host(&self) -> &str {
        &self.host
    }
}

fn is_valid_scheme(prefix: &str) -> bool {
    let mut chars = prefix.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && chars.all(|value| value.is_ascii_alphanumeric() || matches!(value, '+' | '-' | '.'))
}

/// A `://` further on belongs to the path or the query of an address with no scheme.
fn has_scheme_separator(input: &str) -> bool {
    input
        .split_once("://")
        .is_some_and(|(prefix, _)| is_valid_scheme(prefix))
}

fn has_non_port_scheme(input: &str) -> bool {
    let Some((prefix, suffix)) = input.split_once(':') else {
        return false;
    };
    let port = suffix.split(['/', '?', '#']).next().unwrap_or_default();
    let has_port = !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
    is_valid_scheme(prefix) && !has_port
}

fn parse_bare(input: &str) -> Result<Url> {
    let http = match Url::parse(&format!("http://{input}")) {
        Ok(value) => value,
        // ignored: not a bare host: try the input as a full URL.
        Err(_) => return Url::parse(input).map_err(|_| Error::InvalidUrl),
    };
    let https = Url::parse(&format!("https://{input}")).map_err(|_| Error::InvalidUrl)?;
    let has_port = http.port().is_some() || https.port().is_some();
    Ok(if has_port && is_loopback(http.host()) {
        http
    } else {
        https
    })
}

fn from_url(url: Url) -> Result<NormalizedUrl> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::UnsupportedScheme);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::InvalidUrl);
    }
    let host = url.host_str().ok_or(Error::MissingHost)?.to_owned();
    Ok(NormalizedUrl {
        value: url.into(),
        host,
    })
}

fn is_loopback(host: Option<Host<&str>>) -> bool {
    match host {
        Some(Host::Domain(value)) => value.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(value)) => value.is_loopback(),
        Some(Host::Ipv6(value)) => value.is_loopback(),
        None => false,
    }
}
