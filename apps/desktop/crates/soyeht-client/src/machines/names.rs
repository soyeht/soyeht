//! Text a remote engine sends that the window shows or puts in a command (contract 22, section
//! 6): the machine's name and user are scrubbed before they are drawn, and the user is checked
//! against the target's grammar before it goes into a command the person runs as an administrator.

use super::Target;
use soyeht_protocol::client_policy as policy;

/// `text` without control characters and without the characters that hide or reorder text: an
/// engine is another machine's program, and its names are shown, never trusted.
pub fn scrub(text: &str) -> String {
    text.chars()
        .filter(|letter| !letter.is_control() && !hides_text(*letter))
        .collect()
}

/// The zero width, direction and invisible formatting characters.
fn hides_text(letter: char) -> bool {
    matches!(
        letter,
        '\u{00ad}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
    )
}

/// The command an administrator runs once on the machine so that the engine's account lingers
/// (`machineLingerCommand` and `machineLingerCommandFor`). It names the account of the engine only
/// when `user` is one of the target's grammar, checked here on the text received: the person pastes
/// the command into a shell that runs it as root.
pub fn linger_command(user: Option<&str>) -> String {
    match user.filter(|user| Target::is_user(user)) {
        Some(user) => format!("{} {user}", policy::MACHINE_LINGER_COMMAND_FOR),
        None => policy::MACHINE_LINGER_COMMAND.to_owned(),
    }
}

/// Whether `address` names the machine it is read on: `localhost`, a loopback or the unspecified
/// address. In a remote terminal or a remote agent's reply it points at that machine, so the client
/// does not open it on its own computer (contract 22, section 7).
pub fn is_local_address(address: &str) -> bool {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match host.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "localhost"
        || host.ends_with(".localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::cases;

    #[test]
    fn the_command_for_each_kind_of_user_is_the_vector() {
        for case in cases("ssh-route", "lingerCommands") {
            let user = case["user"].as_str();
            assert_eq!(linger_command(user), case["command"], "{user:?}");
        }
    }

    #[test]
    fn an_address_of_the_machine_itself_is_told_apart_from_one_that_is_not() {
        for local in [
            "http://localhost:3000/a",
            "https://LOCALHOST./",
            "http://127.0.0.1:8080",
            "http://127.1.2.3/",
            "http://[::1]:80/x",
            "http://0.0.0.0:5173",
            "http://app.localhost/",
            "http://user:pw@localhost/",
            "localhost:3000",
        ] {
            assert!(is_local_address(local), "{local}");
        }
        for other in [
            "https://example.com/localhost",
            "http://10.0.0.5:3000",
            "http://localhost.example.com/",
            "https://[2001:db8::1]/",
            "http://example.com?next=http://localhost",
        ] {
            assert!(!is_local_address(other), "{other}");
        }
    }

    #[test]
    fn a_name_loses_what_would_hide_or_reorder_text() {
        assert_eq!(scrub("gpu\u{202e}-box\u{200b}\n\t1"), "gpu-box1");
        assert_eq!(scrub("a\u{7}b"), "ab");
        assert_eq!(scrub("m\u{e1}quina"), "m\u{e1}quina");
    }
}
