//! Text a remote engine sends that the window shows or puts in a command (contract 22, section
//! 6): the machine's name and user are scrubbed before they are drawn, by the rule of
//! `soyeht_protocol::text`, which the command line applies too, and the user is checked against
//! the target's grammar before it goes into a command the person runs as an administrator.

use super::Target;
use soyeht_protocol::client_policy as policy;

pub use soyeht_protocol::text::scrub;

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
}
