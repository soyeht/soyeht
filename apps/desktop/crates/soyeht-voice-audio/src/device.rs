//! What the two streams share: the thread that owns one, and what the system's errors mean.

use cpal::ErrorKind;
use soyeht_voice::AudioError;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

/// What WASAPI says, in the message of a failure to start a stream, when Windows keeps the microphone
/// from the app (Settings > Privacy & security > Microphone): `E_ACCESSDENIED` as the number of the
/// "(os error ...)" that ends the message. cpal gives that failure the kind `BackendError`, as it does
/// any other, so the number is what tells it from a device that would not open.
const WINDOWS_ACCESS_DENIED: &str = "os error -2147024891)";

/// Whether the system refused the app the device, as opposed to the device being unable to open.
fn access_denied(error: &cpal::Error) -> bool {
    error.kind() == ErrorKind::PermissionDenied
        || error
            .message()
            .is_some_and(|message| message.contains(WINDOWS_ACCESS_DENIED))
}

/// What a failure to open a device means to the person.
pub(crate) fn open_error(error: &cpal::Error, missing: AudioError) -> AudioError {
    match error.kind() {
        ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable => missing,
        // Only the microphone is a privacy setting of the system; a loudspeaker that is refused is a
        // device that would not open.
        _ if access_denied(error) && missing == AudioError::NoInput => AudioError::Denied,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn backend(message: &'static str) -> cpal::Error {
        cpal::Error::with_message(ErrorKind::BackendError, message)
    }

    #[test]
    fn windows_keeping_the_microphone_from_the_app_is_a_denial_whatever_kind_cpal_gives_it() {
        // The message a Windows 11 machine gave with "Let desktop apps access your microphone" off.
        let refused =
            backend("Failed to initialize audio client: Access is denied. (os error -2147024891)");
        assert_eq!(
            open_error(&refused, AudioError::NoInput),
            AudioError::Denied
        );
        let refused = cpal::Error::new(ErrorKind::PermissionDenied);
        assert_eq!(
            open_error(&refused, AudioError::NoInput),
            AudioError::Denied
        );
    }

    #[test]
    fn only_the_microphone_is_a_privacy_setting_and_a_device_that_will_not_open_is_not_a_denial() {
        let refused =
            backend("Failed to initialize audio client: Access is denied. (os error -2147024891)");
        assert_eq!(open_error(&refused, AudioError::NoOutput), AudioError::Open);
        let other = backend(
            "Failed to initialize audio client: The parameter is incorrect. (os error -2147024809)",
        );
        assert_eq!(open_error(&other, AudioError::NoInput), AudioError::Open);
        let gone = cpal::Error::new(ErrorKind::DeviceNotAvailable);
        assert_eq!(open_error(&gone, AudioError::NoInput), AudioError::NoInput);
        assert_eq!(
            open_error(&gone, AudioError::NoOutput),
            AudioError::NoOutput
        );
    }
}
