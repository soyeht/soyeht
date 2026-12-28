//! The loudspeaker: the default output device of the system, playing one sentence at a time.

use crate::device::{ends_output_stream, open_error, open_stream, with_sample_format};
use crate::line::OpenStream;
use crate::playback::Player;
use crate::resample::Resampler;
use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{FromSample, SizedSample};
use soyeht_voice::{AudioError, PlaybackDone, Speaker, SynthesizedSpeech};
use std::sync::Arc;

/// How the loudspeaker asks for a stream that plays what a player holds.
type OpenOutput = Box<dyn Fn(Arc<Player>) -> Result<OpenStream, AudioError> + Send>;

/// The default loudspeaker. The device opens at the first sentence and stays open until `stop`,
/// so the sentences of a reply follow one another with no gap of the device's own.
pub struct CpalSpeaker {
    /// The player of the open stream. Each stream has its own: what one still calls while it
    /// closes says nothing of the next.
    player: Arc<Player>,
    running: Option<OpenStream>,
    open: OpenOutput,
}

impl Default for CpalSpeaker {
    fn default() -> Self {
        Self::on(Box::new(|player| {
            open_stream(AudioError::NoOutput, || true, move || build_output(player))
        }))
    }
}

impl CpalSpeaker {
    pub(crate) fn on(open: OpenOutput) -> Self {
        Self {
            player: Arc::default(),
            running: None,
            open,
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
            self.running = None;
        }
        if self.running.is_none() {
            let player = Arc::<Player>::default();
            self.running = Some((self.open)(Arc::clone(&player))?);
            self.player = player;
        }
        let mut resampler = Resampler::new(speech.sample_rate, self.player.rate());
        let mut samples = resampler.process(&speech.samples);
        samples.extend(resampler.finish());
        self.player.load(samples, done);
        // The stream may have ended between the check above and the load, with its error already
        // handled: the sentence would be in a stream that is gone and never said. It is failed, as if
        // the error had come after it, and the next sentence opens a new stream.
        if self.player.take_failed() {
            self.running = None;
            self.player.fail(AudioError::Stream);
        }
        Ok(())
    }

    fn stop(&mut self) {
        self.player.clear();
        self.running = None;
    }

    fn position(&self) -> f64 {
        self.player.position()
    }
}

fn build_output(player: Arc<Player>) -> Result<cpal::Stream, AudioError> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or(AudioError::NoOutput)?;
    let config = device
        .default_output_config()
        .map_err(|error| open_error(&error, AudioError::NoOutput))?;
    let format = config.sample_format();
    let config = config.config();
    player.set_rate(config.sample_rate);
    with_sample_format!(format, build, &device, config, player)
}

/// Writes mono `samples` to the first two channels and silence to the rest so surround devices do
/// not send voice to the subwoofer or rear speakers.
fn write_frames<T>(data: &mut [T], channels: usize, samples: &[f32])
where
    T: SizedSample + FromSample<f32>,
{
    let spoken = channels.min(2);
    let silence = T::from_sample(0.0_f32);
    for (frame, sample) in data.chunks_exact_mut(channels).zip(samples) {
        let value = T::from_sample(*sample);
        frame[..spoken].fill(value);
        frame[spoken..].fill(silence);
    }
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
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                mono.resize(data.len() / channels, 0.0);
                player.fill(&mut mono);
                write_frames(data, channels, &mono);
            },
            move |error| {
                if ends_output_stream(&error) {
                    failing.fail(AudioError::Stream);
                }
            },
            None,
        )
        .map_err(|error| open_error(&error, AudioError::NoOutput))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::testing::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;

    /// A speaker over a test's line, whose first open is held when `held` is there, with the
    /// players its streams were given. The first stream reports a failure as it closes, and it
    /// closes no sooner than the next one is asked for.
    fn speaker(held: Option<Held>) -> (CpalSpeaker, Clock, Arc<Mutex<Vec<Arc<Player>>>>) {
        let (line, clock) = line();
        let players = Arc::new(Mutex::new(Vec::<Arc<Player>>::new()));
        let (seen, held) = (Arc::clone(&players), Mutex::new(held));
        let (next_is_asked, closes) = hold();
        let closes = Mutex::new(Some(closes));
        let speaker = CpalSpeaker::on(Box::new(move |player| {
            let first = seen.lock().unwrap().first().cloned();
            seen.lock().unwrap().push(Arc::clone(&player));
            let held = held.lock().unwrap().take();
            let closes = closes.lock().unwrap().take();
            if first.is_some() {
                next_is_asked.release();
            }
            line.open(
                AudioError::NoOutput,
                || true,
                move || {
                    if let Some(held) = held {
                        held.wait();
                    }
                    player.set_rate(8);
                    let stream = FakeStream::new("speaker", &Calls::default());
                    Ok(match closes {
                        None => stream,
                        Some(closes) => stream.on_close(move || {
                            closes.wait();
                            player.fail(AudioError::Stream);
                        }),
                    })
                },
                |_| Ok(()),
            )
        }));
        (speaker, clock, players)
    }

    fn sentence() -> Arc<SynthesizedSpeech> {
        Arc::new(SynthesizedSpeech {
            samples: vec![0.5; 4],
            sample_rate: 8,
            timings: Vec::new(),
        })
    }

    fn done() -> (PlaybackDone, Arc<AtomicBool>) {
        let said = Arc::new(AtomicBool::new(false));
        let inner = said.clone();
        (
            PlaybackDone::new(move |_| inner.store(true, Ordering::Relaxed)),
            said,
        )
    }

    fn heard(player: &Player) -> [f32; 4] {
        let mut out = [9.0; 4];
        player.fill(&mut out);
        out
    }

    #[test]
    fn a_held_loudspeaker_is_no_loudspeaker_and_the_sentence_is_never_said_late() {
        let (system, held) = hold();
        let (mut speaker, clock, players) = speaker(Some(held));
        let (finished, said) = done();
        let (answer, answered) = mpsc::channel();
        std::thread::spawn(move || {
            let played = speaker.play(sentence(), finished);
            drop(answer.send((speaker, played)));
        });
        system.entered();
        clock.next().expire();
        let (speaker, played) = answered.recv_timeout(patience()).expect("an answer");
        assert_eq!(played, Err(AudioError::NoOutput));
        system.release();
        let late = Arc::clone(&players.lock().unwrap()[0]);
        eventually(|| late.rate() == 8);
        assert_eq!(heard(&late), [0.0; 4]);
        assert!(!said.load(Ordering::Relaxed));
        assert!(speaker.running.is_none());
    }

    #[test]
    fn a_stream_that_fails_while_it_closes_says_nothing_of_the_next_sentence() {
        let (mut speaker, _clock, players) = speaker(None);
        speaker.play(sentence(), done().0).unwrap();
        speaker.stop();
        let (finished, said) = done();
        speaker.play(sentence(), finished).unwrap();
        let next = Arc::clone(&players.lock().unwrap()[1]);
        assert!(!said.load(Ordering::Relaxed), "the sentence was failed");
        // The resampler's filter leaves the values a little off.
        assert!(
            heard(&next)
                .iter()
                .all(|sample| (sample - 0.5).abs() < 0.01)
        );
    }

    #[test]
    fn surround_output_writes_speech_to_the_front_pair_and_silence_to_the_rest() {
        let mut surround = [9.0_f32; 12];
        write_frames(&mut surround, 6, &[0.5, -0.25]);
        assert_eq!(
            surround,
            [
                0.5, 0.5, 0.0, 0.0, 0.0, 0.0, -0.25, -0.25, 0.0, 0.0, 0.0, 0.0
            ]
        );
        let mut stereo = [9.0_f32; 4];
        write_frames(&mut stereo, 2, &[0.5, -0.25]);
        assert_eq!(stereo, [0.5, 0.5, -0.25, -0.25]);
    }
}
