//! The avatar package commands of an engine handle (contract 19, section 8). The packages are kept
//! in one folder, named by avatar, and pruned by the list of the engine that asks: with more than
//! one engine on that folder, each one's list would remove the others' packages. So one handle
//! keeps it, and every other refuses (contract 22, section 7).

use super::Shared;
use crate::{
    Command, Error, Event,
    avatar_package::{Kept, Packages},
    event::{PackageOutcome, PackageReport},
    rpc::Rpc,
    session::EventSink,
};
use soyeht_protocol::client_policy;
use std::{path::PathBuf, sync::Arc, time::Duration};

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
/// still there to be told; none for any other command. A fetch may wait for the download of
/// another package, so none of these runs on the thread that carries the person's typing: each has
/// one of its own.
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
            let (id, events) = (id.clone(), events.clone());
            on_package_thread(root, move |packages| {
                packages.forget(&id);
                report(&events, id, PackageOutcome::Forgotten);
            });
        }
        _ => {}
    }
    Some(true)
}

/// The packages of `root`, or of the profile when there is none.
fn packages_at(root: Option<PathBuf>) -> crate::Result<Packages> {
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

/// Brings the package of `avatar` here on a thread of its own and says what became of it. The
/// threads take turns (`avatar_package`), so one package is read at a time. A failure that may pass
/// (the disk) is tried again after a wait that doubles, a few times.
fn fetch_package(
    rpc: Option<Arc<Rpc>>,
    root: Option<PathBuf>,
    avatar: &soyeht_protocol::Avatar,
    events: &EventSink,
) {
    let (avatar, events) = (avatar.clone(), events.clone());
    std::thread::spawn(move || {
        let outcome = match rpc {
            Some(rpc) => fetch_with_retries(&rpc, &root, &avatar),
            None => PackageOutcome::Failed,
        };
        report(&events, avatar.avatar_id, outcome);
    });
}

fn report(events: &EventSink, avatar_id: String, outcome: PackageOutcome) {
    // The window quit while the package came or went: nobody is told.
    if events
        .send_blocking(Event::AvatarPackage(PackageReport { avatar_id, outcome }))
        .is_err()
    {
        soyeht_platform::log::event("desktop.avatar_package_unreported", &[]);
    }
}

fn fetch_with_retries(
    rpc: &Rpc,
    root: &Option<PathBuf>,
    avatar: &soyeht_protocol::Avatar,
) -> PackageOutcome {
    let mut wait = Duration::from_millis(client_policy::PACKAGE_FETCH_RETRY_BASE_MS);
    for attempt in 1..=client_policy::PACKAGE_FETCH_ATTEMPTS {
        let fetched = packages_at(root.clone()).and_then(|packages| packages.fetch(avatar, rpc));
        let error = match fetched {
            Ok(Kept::Newly) => return PackageOutcome::Kept,
            Ok(Kept::Already) => return PackageOutcome::Unchanged,
            Err(error) => error,
        };
        soyeht_platform::log::failure("desktop.avatar_package_not_fetched", &error);
        // A request that timed out closed the connection, so another try has none to use.
        let may_pass = matches!(error, Error::Io(_));
        if !may_pass || attempt == client_policy::PACKAGE_FETCH_ATTEMPTS {
            break;
        }
        std::thread::sleep(wait);
        wait *= 2;
    }
    PackageOutcome::Failed
}
