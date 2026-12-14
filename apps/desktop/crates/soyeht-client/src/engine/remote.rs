//! What the client does not ask of an engine that is not on this computer, and how it words what
//! such an engine refuses (contract 22, section 7).

use crate::{
    Command, Error,
    event::{Event, PackageOutcome, PackageReport},
};
use soyeht_protocol::{ErrorKind, client_policy};

/// The words for a command this client does not send to a remote engine in this version, or none
/// when it may. A web pane is drawn by the app on the engine's machine (contract 11): this window
/// shows a remote machine's panes, and asks it for none of them.
pub(super) fn not_offered(command: &Command) -> Option<&'static str> {
    match command {
        Command::OpenWeb { .. } | Command::NavigateWeb { .. } | Command::ReportWebPage { .. } => {
            Some(client_policy::MACHINE_NO_WEB_PANE)
        }
        _ => None,
    }
}

/// Whether `command` is about the packages of avatars, which this window keeps for the engine of
/// this computer only: they live in one folder of the profile, named by avatar, and a remote
/// engine's list of avatars would otherwise prune the ones of this computer's own.
pub(super) fn is_avatar_package(command: &Command) -> bool {
    matches!(
        command,
        Command::FetchAvatarPackage(_)
            | Command::KeepAvatarPackages(_)
            | Command::ForgetAvatarPackage(_)
    )
}

/// What a remote engine's package command is answered with here: a fetch that did not bring the
/// package, and no change to the packages of this computer.
pub(super) fn package_refused(command: &Command) -> Option<Event> {
    match command {
        Command::FetchAvatarPackage(avatar) => Some(Event::AvatarPackage(PackageReport {
            avatar_id: avatar.avatar_id.clone(),
            outcome: PackageOutcome::Failed,
        })),
        _ => None,
    }
}

/// Whether a remote engine refused for its role what only the signed app of its own machine may do
/// (trusting a folder, pairing, revoking): the words say where to do it.
pub(super) fn signed_app_only(error: &Error) -> bool {
    matches!(error, Error::Remote(refusal) if refusal.data.kind == ErrorKind::ForbiddenRole)
}
