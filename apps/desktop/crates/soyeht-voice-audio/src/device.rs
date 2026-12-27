//! What the two streams share: how one is opened, and what the system's errors mean.

use crate::line::{self, OpenStream};
use cpal::ErrorKind;
use cpal::traits::StreamTrait;
use soyeht_voice::AudioError;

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

/// Whether a failure that a running output stream reports ends it. A route change ends the output
/// stream so the next sentence opens a fresh one on the new default device.
pub(crate) fn ends_output_stream(error: &cpal::Error) -> bool {
    ends_stream(error) || error.kind() == ErrorKind::DeviceChanged
}

/// A stream is opened on one thread and closed on another (`line`). cpal's stream is another type
/// on every system: this fails the build for any on which it cannot move between threads.
const _: () = {
    const fn moves<T: Send>() {}
    moves::<cpal::Stream>();
};

/// Dispatches a cpal stream builder across every sample format cpal exposes, returning
/// `AudioError::Open` only for formats cpal may add later.
macro_rules! with_sample_format {
    ($format:expr, $build:ident, $($arg:expr),+ $(,)?) => {
        match $format {
            cpal::SampleFormat::I8 => $build::<i8>($($arg),+),
            cpal::SampleFormat::I16 => $build::<i16>($($arg),+),
            cpal::SampleFormat::I24 => $build::<cpal::I24>($($arg),+),
            cpal::SampleFormat::I32 => $build::<i32>($($arg),+),
            cpal::SampleFormat::I64 => $build::<i64>($($arg),+),
            cpal::SampleFormat::U8 => $build::<u8>($($arg),+),
            cpal::SampleFormat::U16 => $build::<u16>($($arg),+),
            cpal::SampleFormat::U24 => $build::<cpal::U24>($($arg),+),
            cpal::SampleFormat::U32 => $build::<u32>($($arg),+),
            cpal::SampleFormat::U64 => $build::<u64>($($arg),+),
            cpal::SampleFormat::F32 => $build::<f32>($($arg),+),
            cpal::SampleFormat::F64 => $build::<f64>($($arg),+),
            _ => Err(soyeht_voice::AudioError::Open),
        }
    };
}
pub(crate) use with_sample_format;

/// Opens the stream that `make` builds on the audio line and starts it there, while it is still
/// `wanted`. `missing` is the device's absence: what a failure means for it, and what the caller
/// is told when the system does not answer.
pub(crate) fn open_stream(
    missing: AudioError,
    wanted: impl Fn() -> bool + Send + 'static,
    make: impl FnOnce() -> Result<cpal::Stream, AudioError> + Send + 'static,
) -> Result<OpenStream, AudioError> {
    line::system().open(missing, wanted, make, move |stream| {
        stream.play().map_err(|error| open_error(&error, missing))
    })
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

    #[test]
    fn a_route_change_ends_an_output_stream_so_the_next_sentence_reopens_on_the_new_device() {
        let changed = cpal::Error::new(ErrorKind::DeviceChanged);
        assert!(!ends_stream(&changed));
        assert!(ends_output_stream(&changed));
        assert!(!ends_output_stream(&cpal::Error::new(ErrorKind::Xrun)));
    }
}
