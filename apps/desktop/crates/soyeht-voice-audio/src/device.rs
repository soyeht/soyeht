//! What the two streams share: the thread that owns one, and what the system's errors mean.

use cpal::ErrorKind;
use soyeht_voice::AudioError;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

/// What a failure to open a device means to the person.
pub(crate) fn open_error(error: &cpal::Error, missing: AudioError) -> AudioError {
    match error.kind() {
        ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable => missing,
        ErrorKind::PermissionDenied => AudioError::Denied,
        _ => AudioError::Open,
    }
}

/// Whether a failure that a running stream reports ends it. A change of route, an overrun and a
/// refused real-time priority leave the stream running.
pub(crate) fn ends_stream(error: &cpal::Error) -> bool {
    !matches!(
        error.kind(),
        ErrorKind::DeviceChanged
            | ErrorKind::Xrun
            | ErrorKind::RealtimeDenied
            | ErrorKind::DeviceBusy
    )
}

/// A cpal stream, alive on a thread of its own until it is told to stop or dropped.
pub(crate) struct StreamThread {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl StreamThread {
    /// Runs `open` on a new thread and waits for it to say whether the stream is running. The
    /// stream it returns lives on that thread until `stop`.
    pub(crate) fn start<S, R>(
        name: &str,
        open: impl FnOnce() -> Result<(S, R), AudioError> + Send + 'static,
    ) -> Result<(Self, R), AudioError>
    where
        R: Send + 'static,
    {
        let (stop, stopped) = mpsc::channel::<()>();
        let (ready, opened) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || match open() {
                Ok((stream, report)) => {
                    drop(ready.send(Ok(report)));
                    // Until `stop`, or until the owner is dropped.
                    while stopped.recv().is_ok() {}
                    drop(stream);
                }
                Err(error) => drop(ready.send(Err(error))),
            })
            .map_err(|_| AudioError::Open)?;
        let mut owner = Self {
            stop: Some(stop),
            thread: Some(thread),
        };
        // A thread that ended before it answered is a stream that did not open.
        let report = opened
            .recv()
            .map_err(|_| AudioError::Open)
            .and_then(|report| report);
        match report {
            Ok(report) => Ok((owner, report)),
            Err(error) => {
                owner.stop();
                Err(error)
            }
        }
    }

    pub(crate) fn stop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            // A stream thread that panicked has nothing more to close.
            drop(thread.join());
        }
    }
}

impl Drop for StreamThread {
    fn drop(&mut self) {
        self.stop();
    }
}
