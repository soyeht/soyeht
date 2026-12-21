//! The avatar package commands of an engine handle (contract 19, section 8). The packages are kept
//! in one folder, named by avatar, and pruned by the list of the engine that asks: with more than
//! one engine on that folder, each one's list would remove the others' packages. So one handle
//! keeps it, and every other refuses (contract 22, section 7).

use super::{Shared, fetch_package};
use crate::{Command, Error, Event, avatar_package::Packages, session::EventSink};
use std::path::PathBuf;

/// The folder of avatar packages an engine handle keeps and prunes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PackageFolder {
    /// The profile's: this engine is the only one of the client, or the local one of a set.
    #[default]
    Profile,
    /// A folder the client chose instead of the profile's. Only tests choose one today; the
    /// Android core will need it, since the profile's data directory is a desktop's and an
    /// Android app has none.
    At(PathBuf),
    /// Another engine of the client keeps the folder: this handle keeps and prunes nothing.
    Elsewhere,
}

/// Answers a package command of a handle that keeps no folder: a fetch as one that did not bring
/// the package, the others as not carried out. False when the application is gone.
fn refuse(command: &Command, events: &EventSink) -> bool {
    let error = Error::NotOffered("avatar packages are kept for this computer only");
    let answer = command
        .failure(&error)
        .unwrap_or(Event::AvatarPackagesKeptElsewhere);
    events.send_blocking(answer).is_ok()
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
    let root = match &shared.packages {
        PackageFolder::Profile => None,
        PackageFolder::At(root) => Some(root.clone()),
        PackageFolder::Elsewhere => return Some(refuse(command, events)),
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
