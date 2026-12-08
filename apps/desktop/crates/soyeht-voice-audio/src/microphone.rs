//! The microphone: the default input device of the system, as 16 kHz mono samples.

use crate::capture::Capture;
use crate::device::{StreamThread, ends_stream, open_error};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use soyeht_voice::{AudioError, MicSink, Microphone};

/// The default microphone. Its stream lives on a thread of its own until `stop`.
#[derive(Default)]
pub struct CpalMicrophone {
    running: Option<StreamThread>,
}

impl Microphone for CpalMicrophone {
    fn start(&mut self, sink: MicSink) -> Result<(), AudioError> {
        self.stop();
        let (thread, ()) = StreamThread::start("soyeht-voice-microphone", move || {
            open(sink).map(|stream| (stream, ()))
        })?;
        self.running = Some(thread);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(mut thread) = self.running.take() {
            thread.stop();
        }
    }
}

fn open(sink: MicSink) -> Result<cpal::Stream, AudioError> {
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
    let stream = device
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
        .map_err(|error| open_error(&error, AudioError::NoInput))?;
    stream
        .play()
        .map_err(|error| open_error(&error, AudioError::NoInput))?;
    Ok(stream)
}
