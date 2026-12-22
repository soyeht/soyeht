//! What a terminal is given of the person's login session, on top of what every child inherits
//! (`process::inherited`): the session's bus, its screen, its key agent (ADR 0210).
//!
//! The names are a fixed list, one per system, for the same reason the inherited ones are: the
//! supervisor's own environment, and a service manager's, hold things that are not a pane's.
//! Only a terminal gets them. An agent adapter and a language server do not.
//!
//! Where a value comes from is the system's part. A Linux supervisor is a unit that starts with the
//! user manager, before there is a screen, so its own environment is old or empty and the manager
//! is asked. A Mac's launchd gives its agents the session's values when it starts them.

use crate::wire::{ProcessKind, Request};
use std::{collections::BTreeMap, ffi::OsString};

#[cfg_attr(target_os = "linux", path = "session/linux.rs")]
#[cfg_attr(not(target_os = "linux"), path = "session/other.rs")]
mod system;

use system::Manager;

/// What the user's service manager says of the session, by name; empty where none is asked, or
/// where it does not answer.
type Answer = BTreeMap<String, OsString>;

/// The names that belong to the login session, with or without a screen.
#[cfg(not(any(target_os = "macos", windows)))]
const LOGIN: &[&str] = &[
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
    "SSH_AUTH_SOCK",
    "XDG_DATA_DIRS",
    "XDG_CONFIG_DIRS",
];
#[cfg(target_os = "macos")]
const LOGIN: &[&str] = &["SSH_AUTH_SOCK"];
#[cfg(windows)]
const LOGIN: &[&str] = &[];

/// The names that say which screen is there.
#[cfg(not(any(target_os = "macos", windows)))]
const SCREENS: &[&str] = &["WAYLAND_DISPLAY", "DISPLAY"];
#[cfg(any(target_os = "macos", windows))]
const SCREENS: &[&str] = &[];

/// The names that describe the graphical session of that screen.
#[cfg(not(any(target_os = "macos", windows)))]
const DESKTOP: &[&str] = &[
    "XAUTHORITY",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_DESKTOP",
    "DESKTOP_SESSION",
    "XDG_MENU_PREFIX",
    "KDE_FULL_SESSION",
    "KDE_SESSION_VERSION",
    "GTK_IM_MODULE",
    "QT_IM_MODULE",
    "XMODIFIERS",
];
#[cfg(any(target_os = "macos", windows))]
const DESKTOP: &[&str] = &[];

/// The session's variables for the terminals of one engine connection.
#[derive(Default)]
pub(crate) struct Session {
    manager: Manager,
    variables: Vec<(&'static str, OsString)>,
}

impl Session {
    /// Reads the session again when `request` starts a terminal. It can wait for the user's
    /// service manager, so the caller holds no lock.
    pub(crate) fn before(&mut self, request: &Request) {
        if matches!(request, Request::Spawn(config) if config.kind == ProcessKind::Pty) {
            self.variables = choose(self.manager.answer(), |name| std::env::var_os(name));
        }
    }

    pub(crate) fn variables(&self) -> impl Iterator<Item = (&'static str, &OsString)> {
        self.variables.iter().map(|(name, value)| (*name, value))
    }
}

/// The listed variables that are set, each with the manager's value, else the supervisor's `own`.
///
/// The names of the screen come from one place only: once the manager names a screen, a value the
/// supervisor started with may be of a session that ended, and half of each is no session at all.
fn choose(
    manager: &Answer,
    own: impl Fn(&str) -> Option<OsString>,
) -> Vec<(&'static str, OsString)> {
    let set = |value: &OsString| !value.is_empty();
    let said = |name: &str| manager.get(name).cloned().filter(set);
    let screen_is_the_managers = SCREENS.iter().any(|name| said(name).is_some());
    let login = LOGIN.iter().map(|name| (name, true));
    let screen = SCREENS.iter().chain(DESKTOP);
    login
        .chain(screen.map(|name| (name, !screen_is_the_managers)))
        .filter_map(|(name, or_own)| {
            let own = || or_own.then(|| own(name).filter(set)).flatten();
            Some((*name, said(name).or_else(own)?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(pairs: &[(&str, &str)]) -> Answer {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), OsString::from(value)))
            .collect()
    }

    /// What a terminal is given when the manager says `manager` and the supervisor has `own`.
    fn given(manager: &[(&str, &str)], own: &[(&str, &str)]) -> Answer {
        let own = answer(own);
        choose(&answer(manager), |name| own.get(name).cloned())
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect()
    }

    #[test]
    fn the_lists_hold_what_this_system_needs_and_nothing_else() {
        let names: Vec<&str> = [LOGIN, SCREENS, DESKTOP].concat();
        let expected: &[&str] = if cfg!(target_os = "macos") {
            &["SSH_AUTH_SOCK"]
        } else if cfg!(windows) {
            &[]
        } else {
            &[
                "XDG_RUNTIME_DIR",
                "DBUS_SESSION_BUS_ADDRESS",
                "SSH_AUTH_SOCK",
                "XDG_DATA_DIRS",
                "XDG_CONFIG_DIRS",
                "WAYLAND_DISPLAY",
                "DISPLAY",
                "XAUTHORITY",
                "XDG_SESSION_TYPE",
                "XDG_CURRENT_DESKTOP",
                "XDG_SESSION_DESKTOP",
                "DESKTOP_SESSION",
                "XDG_MENU_PREFIX",
                "KDE_FULL_SESSION",
                "KDE_SESSION_VERSION",
                "GTK_IM_MODULE",
                "QT_IM_MODULE",
                "XMODIFIERS",
            ]
        };
        assert_eq!(names, expected);
    }

    #[test]
    fn a_variable_outside_the_lists_is_never_given_whoever_has_it() {
        let outside = [
            ("SOYEHT_PANE_BINDING", "another pane's"),
            ("SOYEHT_PROFILE", "prod"),
            ("API_TOKEN", "secret"),
            ("LD_PRELOAD", "/x.so"),
            ("NOTIFY_SOCKET", "/run/x"),
            ("CREDENTIALS_DIRECTORY", "/run/c"),
            ("INVOCATION_ID", "1"),
        ];
        assert!(given(&outside, &outside).is_empty());
    }

    #[test]
    fn the_supervisors_own_value_is_given_where_no_manager_answers() {
        let own = [("SSH_AUTH_SOCK", "/own/agent")];
        let expected = if cfg!(windows) { &[][..] } else { &own[..] };
        assert_eq!(given(&[], &own), answer(expected));
        assert!(given(&[], &[("SSH_AUTH_SOCK", "")]).is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_managers_value_is_newer_than_the_one_the_supervisor_started_with() {
        assert_eq!(
            given(
                &[("SSH_AUTH_SOCK", "/new/agent")],
                &[
                    ("SSH_AUTH_SOCK", "/old/agent"),
                    ("XDG_RUNTIME_DIR", "/run/user/1000")
                ],
            ),
            answer(&[
                ("SSH_AUTH_SOCK", "/new/agent"),
                ("XDG_RUNTIME_DIR", "/run/user/1000")
            ])
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_screen_is_taken_whole_from_one_place() {
        let old = [
            ("WAYLAND_DISPLAY", "wayland-0"),
            ("XDG_SESSION_TYPE", "wayland"),
        ];
        // An X session began after the supervisor started in a Wayland one.
        let new = [("DISPLAY", ":1"), ("XAUTHORITY", "/run/user/1000/xauth")];
        assert_eq!(given(&new, &old), answer(&new));
        // A window manager that tells the user manager nothing: the window's own values stand.
        assert_eq!(given(&[("XDG_SESSION_TYPE", "")], &old), answer(&old));
    }
}
