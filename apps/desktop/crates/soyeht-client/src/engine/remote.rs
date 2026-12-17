//! What the client does not ask of an engine that is not on this computer, and how it words what
//! such an engine refuses (contract 22, section 7).

use crate::pairing::Command as PairingCommand;
use crate::{Command, Error, avatar_settings};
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

/// Whether a remote engine's refusal of `command` for the role is the signed app's decision, said
/// in the client's words. Only the commands whose decision is the signed app's of that machine
/// count (contract 22, sections 3 and 7): trusting a folder (`project.trust.set`) and opening or
/// deciding a pairing or revoking a device (`device.pair.start`, `device.pair.decide`,
/// `device.revoke`). This client sends no `pane.experiment.*` request, the other decision of that
/// list. A role refusal of any other command (a task mode above its dispatcher's, a card moved by
/// an agent) is the engine's own and keeps its words.
pub(super) fn signed_app_only(command: &Command, error: &Error) -> bool {
    decided_by_the_signed_app(command)
        && matches!(error, Error::Remote(refusal) if refusal.data.kind == ErrorKind::ForbiddenRole)
}

fn decided_by_the_signed_app(command: &Command) -> bool {
    match command {
        Command::SetProjectTrust { .. } => true,
        // Reading the notice or the panes of a device is not a decision.
        Command::Pairing(pairing) => matches!(
            pairing,
            PairingCommand::Start { .. }
                | PairingCommand::ConfirmTailnet { .. }
                | PairingCommand::Decide { .. }
                | PairingCommand::Revoke { .. }
        ),
        _ => false,
    }
}

/// `command` as it is carried out on a remote engine. The avatar's small face is kept in this
/// computer's data folder under the avatar's id, and an id that comes from another machine must
/// not make files here: the avatar is made on that engine and no copy of its face is kept.
pub(super) fn without_local_face(command: Command) -> Command {
    match command {
        Command::Avatar(avatar_settings::Command::Create { name, picture, .. }) => {
            Command::Avatar(avatar_settings::Command::Create {
                name,
                picture,
                face: None,
            })
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_protocol::{ErrorData, RpcError, error_code};

    fn refused(kind: ErrorKind) -> Error {
        Error::Remote(RpcError {
            code: error_code(&kind),
            message: "no".into(),
            data: ErrorData {
                kind,
                detail: None,
                retry_after_sec: None,
            },
        })
    }

    #[test]
    fn only_the_decisions_of_the_signed_app_are_said_so_when_refused_for_the_role() {
        let device = || "d".to_owned();
        let decisions = [
            Command::SetProjectTrust {
                workspace_id: "w".to_owned(),
                trust: soyeht_protocol::ProjectTrustChoice::Trusted,
            },
            Command::Pairing(PairingCommand::Start { ticket: 1 }),
            Command::Pairing(PairingCommand::ConfirmTailnet {
                ticket: 1,
                pin: None,
            }),
            Command::Pairing(PairingCommand::Decide {
                request_id: "r".to_owned(),
                approve: true,
                code: None,
            }),
            Command::Pairing(PairingCommand::Revoke {
                device_id: device(),
                close_panes: false,
            }),
        ];
        let others = [
            Command::Pairing(PairingCommand::LoadNotice),
            Command::Pairing(PairingCommand::DismissNotice {
                through: "t".to_owned(),
            }),
            Command::Pairing(PairingCommand::LoadPanes {
                device_id: device(),
            }),
            Command::ClosePane {
                pane_id: "p".to_owned(),
            },
        ];
        let role = refused(ErrorKind::ForbiddenRole);
        for command in &decisions {
            assert!(signed_app_only(command, &role), "{command:?}");
            // Any other refusal is the engine's own.
            assert!(!signed_app_only(
                command,
                &refused(ErrorKind::InternalError)
            ));
        }
        for command in &others {
            assert!(!signed_app_only(command, &role), "{command:?}");
        }
    }

    #[test]
    fn an_avatar_made_on_a_remote_engine_keeps_no_face_in_this_computers_folder() {
        let create = |face| {
            Command::Avatar(avatar_settings::Command::Create {
                name: "Ana".to_owned(),
                picture: vec![1],
                face,
            })
        };
        assert_eq!(without_local_face(create(Some(vec![2]))), create(None));
        let close = Command::ClosePane {
            pane_id: "p".to_owned(),
        };
        assert_eq!(without_local_face(close.clone()), close);
    }
}
