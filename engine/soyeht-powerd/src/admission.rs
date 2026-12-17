//! Who may talk to the helper (ADR 0193, "Who may ask").
//!
//! Two checks, both of the connected peer and neither of anything it says: its user is the
//! console user, and, once the helper itself is signed, its code is the engine's. A peer that
//! fails either gets no answer.

/// Whether the peer user is the console user: the person sitting at the computer. Root is never
/// the console user here, and nobody at the console admits nobody.
pub fn is_console_user(peer_uid: u32, console_uid: Option<u32>) -> bool {
    peer_uid != 0 && console_uid == Some(peer_uid)
}

/// The code requirement the engine's program must meet: its signing identifier and the team that
/// signed the helper (the helper and the engine ship in one app, signed by one team). `None`
/// when either is not the plain text such a requirement is made of, so no text a program
/// controls ever becomes a requirement.
pub fn engine_requirement(identifier: &str, team: &str) -> Option<String> {
    let plain = |text: &str, extra: &[char]| {
        !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
    };
    (plain(identifier, &['.', '-']) && team.len() == 10 && plain(team, &[])).then(|| {
        format!(
            "anchor apple generic and identifier \"{identifier}\" \
             and certificate leaf[subject.OU] = \"{team}\""
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_console_user_is_admitted() {
        assert!(is_console_user(501, Some(501)));
        assert!(!is_console_user(502, Some(501)));
        assert!(!is_console_user(501, None));
    }

    #[test]
    fn root_is_never_admitted_even_at_the_login_window() {
        assert!(!is_console_user(0, Some(0)));
        assert!(!is_console_user(0, Some(501)));
    }

    #[test]
    fn the_requirement_names_the_engine_and_the_team() {
        assert_eq!(
            engine_requirement("example.next.engine", "ABCDE12345").as_deref(),
            Some(
                "anchor apple generic and identifier \"example.next.engine\" \
                 and certificate leaf[subject.OU] = \"ABCDE12345\""
            )
        );
    }

    #[test]
    fn a_requirement_is_never_made_from_text_that_is_not_plain() {
        assert_eq!(engine_requirement("a\" or true or \"", "ABCDE12345"), None);
        assert_eq!(
            engine_requirement("example.next.engine", "ABCDE\"2345"),
            None
        );
        assert_eq!(engine_requirement("example.next.engine", "SHORT"), None);
        assert_eq!(engine_requirement("", "ABCDE12345"), None);
    }
}
