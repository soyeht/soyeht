//! When the person or the system asks the engine to stop, or, on macOS and Linux, its own file is
//! gone or replaced (`crate::program`). Used by the engine only: the supervisor keeps running its
//! old program when its file is replaced (ADR 0122, ADR 0130).

use crate::{log, program};
use std::{future::Future, io};

pub use crate::program::Stop;

/// Resolves when a stop is requested: interrupt or terminate on Unix; interrupt, break, console
/// close or system shutdown on Windows; and, on macOS and Linux, when the file the process runs
/// from is gone (an app moved to the Trash, a package removed) or replaced by another file (an
/// update in place). Create it before the work it interrupts starts, so a request that arrives in
/// between is not missed. Call it inside a tokio runtime.
pub fn requested() -> io::Result<impl Future<Output = Stop>> {
    stop_or(
        watch_program(program::on_gone, "program.gone"),
        watch_program(program::on_replaced, "program.replaced"),
    )
}

/// [`requested`] with the file-watch futures given, so a test can drive them.
#[cfg(unix)]
fn stop_or(
    gone: impl Future<Output = ()>,
    replaced: impl Future<Output = ()>,
) -> io::Result<impl Future<Output = Stop>> {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => Stop::Asked,
            _ = terminate.recv() => Stop::Asked,
            () = gone => Stop::ProgramGone,
            () = replaced => Stop::ProgramReplaced,
        }
    })
}

/// See the Unix flavour.
#[cfg(windows)]
fn stop_or(
    gone: impl Future<Output = ()>,
    replaced: impl Future<Output = ()>,
) -> io::Result<impl Future<Output = Stop>> {
    use tokio::signal::windows::{ctrl_break, ctrl_close, ctrl_shutdown};
    let (mut close, mut shutdown, mut interrupt) = (ctrl_close()?, ctrl_shutdown()?, ctrl_break()?);
    Ok(async move {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => Stop::Asked,
            () = gone => Stop::ProgramGone,
            () = replaced => Stop::ProgramReplaced,
            _ = close.recv() => Stop::Asked,
            _ = shutdown.recv() => Stop::Asked,
            _ = interrupt.recv() => Stop::Asked,
        }
    })
}

/// Resolves when `start`'s watch fires, logging `event`. A watch that cannot start, or that ends
/// without saying so, never resolves: a lost watch must not stop the program. The failure is
/// logged by its kind.
fn watch_program(
    start: impl FnOnce(Box<dyn FnOnce() + Send>) -> io::Result<()>,
    event: &'static str,
) -> impl Future<Output = ()> {
    let (fired, resolved) = tokio::sync::oneshot::channel();
    let started = start(Box::new(move || {
        log::event(event, &[]);
        // A receiver that is gone means the stop is already under way.
        fired.send(()).unwrap_or(());
    }));
    if let Err(error) = started {
        log::failure("program.watch_failed", &error);
    }
    async move {
        if resolved.await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::Duration;

    fn watched_file(label: &str) -> std::path::PathBuf {
        let folder = crate::testing::scratch_dir(label);
        let file = folder.join("soyeht-engine");
        std::fs::write(&file, b"program").unwrap();
        file
    }

    fn both_watches(file: &std::path::Path, poll: Duration) -> impl Future<Output = Stop> {
        let (gone_path, replaced_path) = (file.to_path_buf(), file.to_path_buf());
        let gone = watch_program(
            move |action| program::watch(gone_path, poll, 3, action),
            "program.gone",
        );
        let replaced = watch_program(
            move |action| program::watch_replaced(replaced_path, poll, 3, action),
            "program.replaced",
        );
        stop_or(gone, replaced).unwrap()
    }

    #[tokio::test]
    async fn a_stop_is_requested_when_the_watched_file_is_deleted_and_not_before() {
        let file = watched_file("shutdown-gone");
        let mut stop = Box::pin(both_watches(&file, Duration::from_millis(20)));
        assert!(
            tokio::time::timeout(Duration::from_millis(200), &mut stop)
                .await
                .is_err(),
            "a file that is there ends nothing"
        );
        std::fs::remove_file(&file).unwrap();
        let why = tokio::time::timeout(Duration::from_secs(10), stop)
            .await
            .unwrap();
        assert_eq!(why, Stop::ProgramGone);
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn the_two_watches_together_report_replaced_for_rename_and_for_missing_then_other() {
        let poll = Duration::from_millis(40);
        for with_gap in [false, true] {
            let file = watched_file(if with_gap {
                "shutdown-gap"
            } else {
                "shutdown-swap"
            });
            let stop = both_watches(&file, poll);
            if with_gap {
                std::fs::remove_file(&file).unwrap();
                tokio::time::sleep(poll).await;
                std::fs::write(&file, b"upgraded").unwrap();
            } else {
                let staged = file.with_extension("new");
                std::fs::write(&staged, b"upgraded").unwrap();
                std::fs::rename(&staged, &file).unwrap();
            }
            let why = tokio::time::timeout(Duration::from_secs(10), stop)
                .await
                .unwrap();
            assert_eq!(why, Stop::ProgramReplaced);
            std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
        }
    }

    #[tokio::test]
    async fn a_watch_that_cannot_start_stops_nothing() {
        let fail = || {
            watch_program(
                |_| Err(io::Error::from(io::ErrorKind::PermissionDenied)),
                "program.gone",
            )
        };
        let stop = stop_or(fail(), fail()).unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(200), stop)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_watch_that_does_nothing_stops_nothing() {
        // What `program::on_gone` and `on_replaced` do on Windows: return Ok and drop the action.
        let noop = watch_program(
            |action| {
                drop(action);
                Ok(())
            },
            "program.replaced",
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(200), noop)
                .await
                .is_err()
        );
    }
}
