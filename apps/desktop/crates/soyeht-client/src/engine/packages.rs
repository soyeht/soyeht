//! The avatar package commands of an engine handle (contract 19, section 8). The packages are kept
//! in one folder, named by avatar, and pruned by the list of the engine that asks: with more than
//! one engine on that folder, each one's list would remove the others' packages. So one handle
//! keeps it, and every other refuses (contract 22, section 7).

use super::{Shared, fetch_package};
use crate::{Command, Error, avatar_package::Packages, session::EventSink};
use std::path::PathBuf;

/// The folder of avatar packages an engine handle keeps and prunes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PackageFolder {
    /// The profile's: this engine is the only one of the client, or the local one of a set.
    #[default]
    Profile,
    /// A folder the client chose instead of the profile's.
    At(PathBuf),
    /// Another engine of the client keeps the folder: this handle keeps and prunes nothing.
    Elsewhere,
}

/// Why `folder` takes no package command, when it takes none.
fn refusal(folder: &PackageFolder) -> Option<Error> {
    (*folder == PackageFolder::Elsewhere).then_some(Error::NotOffered(
        "avatar packages are kept for this computer only",
    ))
}

/// Carries out `command` when it is about avatar packages, and says whether the application is
/// still there to be told; none for any other command. The packages take turns on a lock that a
/// fetch holds for the whole download, so none of their commands runs on the thread that carries
/// the person's typing: each has one of its own.
pub(super) fn run(shared: &Shared, command: &Command, events: &EventSink) -> Option<bool> {
    let is_package = matches!(
        command,
        Command::FetchAvatarPackage(_)
            | Command::KeepAvatarPackages(_)
            | Command::ForgetAvatarPackage(_)
    );
    if !is_package {
        return None;
    }
    if let Some(error) = refusal(&shared.packages) {
        // A fetch is answered as one that did not bring the package.
        let told = command
            .failure(&error)
            .is_none_or(|event| events.send_blocking(event).is_ok());
        return Some(told);
    }
    let root = match &shared.packages {
        PackageFolder::At(root) => Some(root.clone()),
        PackageFolder::Profile | PackageFolder::Elsewhere => None,
    };
    match command {
        Command::FetchAvatarPackage(avatar) => fetch_package(shared.rpc(), root, avatar, events),
        Command::KeepAvatarPackages(ids) => {
            let ids: std::collections::HashSet<String> = ids.iter().cloned().collect();
            on_package_thread(root, move |packages| packages.prune(&ids));
        }
        Command::ForgetAvatarPackage(id) => {
            let id = id.clone();
            on_package_thread(root, move |packages| packages.forget(&id));
        }
        _ => {}
    }
    Some(true)
}

/// The packages of `root`, or of the profile when there is none.
pub(super) fn packages_at(root: Option<PathBuf>) -> crate::Result<Packages> {
    root.map(|root| Ok(Packages::new(root)))
        .unwrap_or_else(Packages::of_profile)
}

/// Runs a change of the kept packages on a thread of its own.
fn on_package_thread(root: Option<PathBuf>, change: impl FnOnce(&Packages) + Send + 'static) {
    std::thread::spawn(move || match packages_at(root) {
        Ok(packages) => change(&packages),
        Err(error) => {
            soyeht_platform::log::failure("desktop.avatar_packages_unreachable", &error);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_that_keeps_no_folder_refuses_in_the_words_of_what_is_not_offered() {
        let refused = refusal(&PackageFolder::Elsewhere);
        assert!(matches!(refused, Some(Error::NotOffered(_))), "{refused:?}");
        for kept in [PackageFolder::Profile, PackageFolder::At("x".into())] {
            assert!(refusal(&kept).is_none(), "{kept:?}");
        }
    }
}
