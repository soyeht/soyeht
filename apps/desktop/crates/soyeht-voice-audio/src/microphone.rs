//! The microphone: the default input device of the system, as 16 kHz mono samples.

use crate::capture::Capture;
use crate::device::{ends_stream, open_error, open_stream};
use crate::line::OpenStream;
use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use soyeht_voice::{AudioError, Cutoff, MicSink, Microphone};

/// How the microphone asks for a stream that delivers to a sink, unless it is cut first.
type OpenInput = Box<dyn Fn(MicSink, Cutoff) -> Result<OpenStream, AudioError> + Send>;

/// The default microphone. Its stream lives on the audio line until `stop`, or until its sink is
/// cut, which a Stop does from its own thread.
pub struct CpalMicrophone {
    running: Option<OpenStream>,
    open: OpenInput,
}

impl Default for CpalMicrophone {
    fn default() -> Self {
        Self::on(Box::new(|sink, cutoff| {
            open_stream(
                AudioError::NoInput,
                move || !cutoff.is_cut(),
                move || build_input(sink),
            )
        }))
    }
}

impl CpalMicrophone {
    pub(crate) fn on(open: OpenInput) -> Self {
        Self {
            running: None,
            open,
        }
    }
}

impl Microphone for CpalMicrophone {
    fn start(&mut self, sink: MicSink) -> Result<(), AudioError> {
        self.stop();
        let cutoff = sink.cutoff().clone();
        // A start the system holds as it plays may already record: what it hears goes nowhere.
        let stream = (self.open)(sink, cutoff.clone()).inspect_err(|_| cutoff.cut())?;
        cutoff.on_cut(stream.closer());
        self.running = Some(stream);
        Ok(())
    }

    fn stop(&mut self) {
        self.running = None;
    }
}

fn build_input(sink: MicSink) -> Result<cpal::Stream, AudioError> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or(AudioError::NoInput)?;
    let config = device
        .default_input_config()
        .map_err(|error| open_error(&error, AudioError::NoInput))?;
    let format = config.sample_format();
    let config = config.config();
    match format {
        SampleFormat::F32 => build::<f32>(&device, config, sink),
        SampleFormat::I16 => build::<i16>(&device, config, sink),
        SampleFormat::I32 => build::<i32>(&device, config, sink),
        SampleFormat::U16 => build::<u16>(&device, config, sink),
        SampleFormat::F64 => build::<f64>(&device, config, sink),
        _ => Err(AudioError::Open),
    }
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    sink: MicSink,
) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample + Sample + Copy,
    f32: FromSample<T>,
{
    let mut capture = Capture::new(config.channels, config.sample_rate);
    let failed = sink.clone();
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                let samples = capture.push(data);
                if !samples.is_empty() {
                    sink.samples(samples);
                }
            },
            move |error| {
                if ends_stream(&error) {
                    failed.failed(AudioError::Stream);
                }
            },
            None,
        )
        .map_err(|error| open_error(&error, AudioError::NoInput))
}
