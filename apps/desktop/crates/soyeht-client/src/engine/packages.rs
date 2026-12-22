//! The threads that work on the avatar packages this computer keeps, apart from the worker that
//! carries the person's typing.

use crate::{
    Error,
    avatar_package::{Kept, Packages},
    event::{Event, PackageOutcome, PackageReport},
    rpc::Rpc,
    session::EventSink,
};
use soyeht_protocol::client_policy;
use std::{sync::Arc, time::Duration};

/// Runs a change of the kept packages on a thread of its own.
pub(super) fn on_package_thread(
    root: Option<std::path::PathBuf>,
    change: impl FnOnce(&Packages) + Send + 'static,
) {
    std::thread::spawn(move || {
        match root
            .map(|root| Ok(Packages::new(root)))
            .unwrap_or_else(Packages::of_profile)
        {
            Ok(packages) => change(&packages),
            Err(error) => {
                soyeht_platform::log::failure("desktop.avatar_packages_unreachable", &error);
            }
        }
    });
}

/// Brings the package of `avatar` here on a thread of its own and says what became of it. The
/// threads take turns (`avatar_package`), so one package is read at a time. A failure that may pass
/// (the disk) is tried again after a wait that doubles, a few times.
pub(super) fn fetch_package(
    rpc: Option<Arc<Rpc>>,
    avatar: &soyeht_protocol::Avatar,
    events: &EventSink,
) {
    let (avatar, events) = (avatar.clone(), events.clone());
    std::thread::spawn(move || {
        let outcome = match rpc {
            Some(rpc) => fetch_with_retries(&rpc, &avatar),
            None => PackageOutcome::Failed,
        };
        // The window quit while the package came: nobody is told.
        if events
            .send_blocking(Event::AvatarPackage(PackageReport {
                avatar_id: avatar.avatar_id,
                outcome,
            }))
            .is_err()
        {
            soyeht_platform::log::event("desktop.avatar_package_unreported", &[]);
        }
    });
}

fn fetch_with_retries(rpc: &Rpc, avatar: &soyeht_protocol::Avatar) -> PackageOutcome {
    let mut wait = Duration::from_millis(client_policy::PACKAGE_FETCH_RETRY_BASE_MS);
    for attempt in 1..=client_policy::PACKAGE_FETCH_ATTEMPTS {
        let fetched = Packages::of_profile().and_then(|packages| packages.fetch(avatar, rpc));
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
