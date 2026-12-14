//! The target of the `ssh` route: the text a person types to add a machine, and the arguments
//! the client gives the system's `ssh` for it (contract 22, sections 4.2 and 4.3). The cases are
//! `contracts/vectors/ssh-route.json`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use soyeht_protocol::client_policy::{
    REMOTE_BRIDGE_COMMAND, REMOTE_SSH_ALIVE_MISSES, REMOTE_SSH_ALIVE_SECONDS,
    REMOTE_SSH_CONNECT_SECONDS,
};
use std::net::Ipv6Addr;

const USER_MAX: usize = 64;
const HOST_MAX: usize = 253;

/// A checked target: `[user@]host[:port]`. Nothing that is not in the grammar is ever held, so
/// nothing in it can be read by `ssh` as an option or by a shell as anything at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    user: Option<String>,
    /// The host as `ssh` takes it: an IPv6 address has no brackets.
    host: String,
    port: Option<u16>,
}

impl Target {
    /// The target `text` names, or none when it is not in the grammar (section 4.2).
    pub fn parse(text: &str) -> Option<Self> {
        // ASCII and printable only: a blank, a control character, a character that hides text and
        // a letter that only looks like an ASCII one are all outside it.
        if !text.bytes().all(|byte| byte.is_ascii_graphic()) {
            return None;
        }
        let (user, rest) = match text.split_once('@') {
            Some((user, rest)) => (Some(user), rest),
            None => (None, text),
        };
        if user.is_some_and(|user| !is_user(user)) {
            return None;
        }
        let (host, port) = split_host(rest)?;
        Some(Self {
            user: user.map(str::to_owned),
            host,
            port,
        })
    }

    /// What follows the program, in the order of section 4.3.
    pub fn arguments(&self) -> Vec<String> {
        let mut arguments: Vec<String> =
            OPTIONS.iter().map(|option| (*option).to_owned()).collect();
        arguments.extend(
            [
                "-o",
                &format!("ConnectTimeout={REMOTE_SSH_CONNECT_SECONDS}"),
                "-o",
                &format!("ServerAliveInterval={REMOTE_SSH_ALIVE_SECONDS}"),
                "-o",
                &format!("ServerAliveCountMax={REMOTE_SSH_ALIVE_MISSES}"),
            ]
            .map(str::to_owned),
        );
        if let Some(port) = self.port {
            arguments.extend(["-p".to_owned(), port.to_string()]);
        }
        arguments.extend([
            "--".to_owned(),
            self.destination(),
            REMOTE_BRIDGE_COMMAND.to_owned(),
        ]);
        arguments
    }

    /// The command the person runs once in a terminal (section 4.5). The port is an option
    /// there too: `ssh ana@gpu-box:2222` would name a host that does not exist.
    pub fn command(&self) -> String {
        let port = self
            .port
            .map(|port| format!(" -p {port}"))
            .unwrap_or_default();
        format!("ssh{port} {}", self.destination())
    }

    /// Whether `user` is a user of the target's grammar: what may be put in a command the person
    /// runs as an administrator.
    pub fn is_user(user: &str) -> bool {
        is_user(user)
    }

    /// The text the person typed, as the saved machine keeps it: `[user@]host[:port]`.
    pub fn text(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let port = self.port.map(|port| format!(":{port}")).unwrap_or_default();
        match &self.user {
            Some(user) => format!("{user}@{host}{port}"),
            None => format!("{host}{port}"),
        }
    }

    fn destination(&self) -> String {
        match &self.user {
            Some(user) => format!("{user}@{}", self.host),
            None => self.host.clone(),
        }
    }
}

impl Serialize for Target {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text())
    }
}

/// A target read from a file is checked as one typed is.
impl<'de> Deserialize<'de> for Target {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom("not a target"))
    }
}

/// The options that never change with the target: what keeps a configuration of the person's
/// from changing what runs or what the stream carries (section 4.3).
const OPTIONS: &[&str] = &[
    "-T",
    "-e",
    "none",
    "-o",
    "IgnoreUnknown=SessionType,StdinNull,ForkAfterAuthentication",
    "-o",
    "BatchMode=yes",
    "-o",
    "RemoteCommand=none",
    "-o",
    "SessionType=default",
    "-o",
    "StdinNull=no",
    "-o",
    "ForkAfterAuthentication=no",
    "-o",
    "ControlPath=none",
    "-o",
    "ClearAllForwardings=yes",
    "-o",
    "ForwardAgent=no",
    "-o",
    "ForwardX11=no",
    "-o",
    "PermitLocalCommand=no",
    "-o",
    "LogLevel=ERROR",
];

fn is_user(user: &str) -> bool {
    (1..=USER_MAX).contains(&user.len()) && !user.starts_with('-') && user.bytes().all(is_name_byte)
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
}

/// The host and the port of `rest`: a name, or an IPv6 address in brackets.
fn split_host(rest: &str) -> Option<(String, Option<u16>)> {
    if let Some(bracketed) = rest.strip_prefix('[') {
        let (address, after) = bracketed.split_once(']')?;
        if !is_ipv6(address) {
            return None;
        }
        let port = match after {
            "" => None,
            _ => Some(parse_port(after.strip_prefix(':')?)?),
        };
        return Some((address.to_owned(), port));
    }
    let (host, port) = match rest.split_once(':') {
        Some((host, port)) => (host, Some(parse_port(port)?)),
        None => (rest, None),
    };
    let first = host.bytes().next()?;
    let name =
        first.is_ascii_alphanumeric() && host.len() <= HOST_MAX && host.bytes().all(is_name_byte);
    name.then(|| (host.to_owned(), port))
}

/// An IPv6 address with an optional zone (`fe80::1%en0`).
fn is_ipv6(text: &str) -> bool {
    let (address, zone) = match text.split_once('%') {
        Some((address, zone)) => (address, Some(zone)),
        None => (text, None),
    };
    address.parse::<Ipv6Addr>().is_ok()
        && zone.is_none_or(|zone| !zone.is_empty() && zone.bytes().all(is_name_byte))
}

/// Digits only, from 1 to 65535: a sign or a digit that is not ASCII is not a port.
fn parse_port(text: &str) -> Option<u16> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|port| *port != 0)
}
