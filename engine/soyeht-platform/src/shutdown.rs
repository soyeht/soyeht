//! When the person or the system asks the process to stop, or, on macOS and Linux, the program's
//! own file is gone (`crate::program`).

use crate::{log, program};
use std::{future::Future, io};

pub use crate::program::Stop;

/// Resolves when a stop is requested: interrupt or terminate on Unix; interrupt, break, console
/// close or system shutdown on Windows; and, on macOS and Linux, when the file the process runs
/// from is gone (an app moved to the Trash, a package removed). Create it before the work it interrupts starts, so a
/// request that arrives in between is not missed. Call it inside a tokio runtime.
pub fn requested() -> io::Result<impl Future<Output = Stop>> {
    stop_or(program_gone(program::on_gone))
}

/// Runs `action`, on a thread of its own, when the person or the system asks the process to stop
/// ([`requested`] without the watch of the program's file), for a program with no runtime of its
/// own. The request is listened for once this returns, and no longer ends the process by itself.
///
/// # Errors
/// The signals could not be listened for.
pub fn on_asked(action: impl FnOnce() + Send + 'static) -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()?;
    let asked = {
        let _entered = runtime.enter();
        stop_or(std::future::pending())?
    };
    std::thread::Builder::new()
        .name("stop-request".to_owned())
        .spawn(move || {
            runtime.block_on(asked);
            action();
        })
        .map(drop)
}

/// [`requested`] with the "program is gone" future given, so a test can drive it.
#[cfg(unix)]
fn stop_or(gone: impl Future<Output = ()>) -> io::Result<impl Future<Output = Stop>> {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => Stop::Asked,
            _ = terminate.recv() => Stop::Asked,
            () = gone => Stop::ProgramGone,
        }
    })
}

/// See the Unix flavour.
#[cfg(windows)]
fn stop_or(gone: impl Future<Output = ()>) -> io::Result<impl Future<Output = Stop>> {
    use tokio::signal::windows::{ctrl_break, ctrl_close, ctrl_shutdown};
    let (mut close, mut shutdown, mut interrupt) = (ctrl_close()?, ctrl_shutdown()?, ctrl_break()?);
    Ok(async move {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => Stop::Asked,
            () = gone => Stop::ProgramGone,
            _ = close.recv() => Stop::Asked,
            _ = shutdown.recv() => Stop::Asked,
            _ = interrupt.recv() => Stop::Asked,
        }
    })
}

/// Resolves when `start`'s watch says the program's file is gone. A watch that cannot start, or
/// that ends without saying so, never resolves: a lost watch must not stop the program. The
/// failure is logged by its kind.
fn program_gone(
    start: impl FnOnce(Box<dyn FnOnce() + Send>) -> io::Result<()>,
) -> impl Future<Output = ()> {
    let (gone, resolved) = tokio::sync::oneshot::channel();
    let started = start(Box::new(move || {
        log::event("program.gone", &[]);
        // A receiver that is gone means the stop is already under way.
        gone.send(()).unwrap_or(());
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
        let folder =
            std::env::temp_dir().join(format!("next-shutdown-{label}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("soyeht-engine");
        std::fs::write(&file, b"program").unwrap();
        file
    }

    #[tokio::test]
    async fn a_stop_is_requested_when_the_watched_file_is_deleted_and_not_before() {
        let file = watched_file("requested");
        let watched = file.clone();
        let gone = program_gone(move |action| {
            program::watch(watched, Duration::from_millis(20), 3, action)
        });
        let mut stop = Box::pin(stop_or(gone).unwrap());
        assert!(
            tokio::time::timeout(Duration::from_millis(300), &mut stop)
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
    async fn a_watch_that_cannot_start_stops_nothing() {
        let gone = program_gone(|_| Err(io::Error::from(io::ErrorKind::PermissionDenied)));
        let stop = stop_or(gone).unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(200), stop)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_watch_that_does_nothing_stops_nothing() {
        // What `program::on_gone` does on Windows: it returns Ok and drops the action.
        let gone = program_gone(|action| {
            drop(action);
            Ok(())
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(200), gone)
                .await
                .is_err()
        );
    }
}
