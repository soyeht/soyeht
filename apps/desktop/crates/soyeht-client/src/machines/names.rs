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
    fn a_name_loses_what_would_hide_or_reorder_text() {
        assert_eq!(scrub("gpu\u{202e}-box\u{200b}\n\t1"), "gpu-box1");
        assert_eq!(scrub("a\u{7}b"), "ab");
        assert_eq!(scrub("m\u{e1}quina"), "m\u{e1}quina");
    }
}
