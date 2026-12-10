//! The loudspeaker: the default output device of the system, playing one sentence at a time.

use crate::device::{StreamThread, ends_stream, open_error};
use crate::playback::Player;
use crate::resample::Resampler;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use soyeht_voice::{AudioError, PlaybackDone, Speaker, SynthesizedSpeech};
use std::sync::Arc;

/// The default loudspeaker. The device opens at the first sentence and stays open until `stop`,
/// so the sentences of a reply follow one another with no gap of the device's own.
#[derive(Default)]
pub struct CpalSpeaker {
    player: Arc<Player>,
    running: Option<StreamThread>,
    rate: u32,
}

impl CpalSpeaker {
    fn close(&mut self) {
        if let Some(mut thread) = self.running.take() {
            thread.stop();
        }
    }
}

impl Speaker for CpalSpeaker {
    fn play(
        &mut self,
        speech: Arc<SynthesizedSpeech>,
        done: PlaybackDone,
    ) -> Result<(), AudioError> {
        // A stream that ended (the default device changed, the device went away) is closed and a
        // new one is opened on the device that is the default now.
        if self.player.take_failed() {
            self.close();
        }
        if self.running.is_none() {
            let player = self.player.clone();
            let (thread, rate) = StreamThread::start("soyeht-voice-speaker", move || open(player))?;
            self.running = Some(thread);
            self.rate = rate;
        }
        let mut resampler = Resampler::new(speech.sample_rate, self.rate);
        let mut samples = resampler.process(&speech.samples);
        samples.extend(resampler.finish());
        self.player.load(samples, done);
        // The stream may have ended between the check above and the load, with its error already
        // handled: the sentence would be in a stream that is gone and never said. It is failed, as if
        // the error had come after it, and the next sentence opens a new stream.
        if self.player.take_failed() {
            self.close();
            self.player.fail(AudioError::Stream);
        }
        Ok(())
    }

    fn stop(&mut self) {
        self.player.clear();
        self.close();
    }

    fn position(&self) -> f64 {
        self.player.position()
    }
}

fn open(player: Arc<Player>) -> Result<(cpal::Stream, u32), AudioError> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or(AudioError::NoOutput)?;
    let config = device
        .default_output_config()
        .map_err(|error| open_error(&error, AudioError::NoOutput))?;
    let format = config.sample_format();
    let config = config.config();
    let rate = config.sample_rate;
    player.set_rate(rate);
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, config, player),
        SampleFormat::I16 => build::<i16>(&device, config, player),
        SampleFormat::I32 => build::<i32>(&device, config, player),
        SampleFormat::U16 => build::<u16>(&device, config, player),
        SampleFormat::F64 => build::<f64>(&device, config, player),
        _ => Err(AudioError::Open),
    }?;
    Ok((stream, rate))
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    player: Arc<Player>,
) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels.max(1));
    let failing = player.clone();
    let mut mono: Vec<f32> = Vec::new();
    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                mono.resize(data.len() / channels, 0.0);
                player.fill(&mut mono);
                for (frame, sample) in data.chunks_exact_mut(channels).zip(&mono) {
                    frame.fill(T::from_sample(*sample));
                }
            },
            move |error| {
                if ends_stream(&error) {
                    failing.fail(AudioError::Stream);
                }
            },
            None,
        )
        .map_err(|error| open_error(&error, AudioError::NoOutput))?;
    stream
        .play()
        .map_err(|error| open_error(&error, AudioError::NoOutput))?;
    Ok(stream)
}
