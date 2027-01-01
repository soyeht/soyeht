//! The "Test voice" button of the avatar screen: speaks one sample line with the chosen voice, so the
//! person hears it before saving (the Mac's `AvatarVoiceTest`). It plays on the loudspeaker alone,
//! never opens the microphone, and leaves nothing running when it ends: the voice is made and the
//! sentence spoken on a thread of its own, so the window never waits for the model or the device.

use crate::{
    avatar_settings_ui as ui_state, voice_models::VoiceModels, voice_session::NORMAL_PACE,
    workbench::Workbench,
};
use gpui::{AppContext, Context};
use soyeht_client::avatar_settings::{VOICE_TEST_NOT_READY, VoiceTest};
use soyeht_voice::{CancelToken, PlaybackDone, Speaker, SpeechSynthesizing};
use soyeht_voice_audio::CpalSpeaker;
use std::sync::{Arc, mpsc};
use std::time::Duration;

/// How often a sentence being heard looks for the person's "Stop".
const LOOK_FOR_STOP: Duration = Duration::from_millis(50);

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) enum TestState {
    #[default]
    Idle,
    Speaking,
    Failed(String),
}

/// The test of the open screen: where it stands, and the flag that stops the sentence in flight.
#[derive(Default)]
pub(crate) struct VoiceTestRun {
    pub(crate) state: TestState,
    stop: Option<Arc<CancelToken>>,
}

impl VoiceTestRun {
    fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.cancel();
        }
    }
}

/// A screen that closes while the sentence is spoken cuts it short.
impl Drop for VoiceTestRun {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The button: starts the sample, or stops it while it speaks.
pub(crate) fn toggle(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    if let Some(ui) = wb.avatar_ui.as_mut()
        && ui.voice_test.stop.is_some()
    {
        ui.voice_test.stop();
        ui.voice_test.state = TestState::Idle;
        cx.notify();
        return;
    }
    // The name may have been typed since the screen was last drawn.
    ui_state::sync_fields(wb, cx);
    let choices = ui_state::choices(wb);
    let request = wb
        .state
        .avatar_settings()
        .map(|sheet| sheet.voice_test(&wb.state.avatar_facts(&choices)));
    let (request, models) = match (request, wb.voice_models.clone()) {
        (Some(Ok(request)), Some(models)) => (request, models),
        (Some(Err(refusal)), _) => return refuse(wb, refusal, cx),
        _ => return refuse(wb, VOICE_TEST_NOT_READY, cx),
    };
    let stop = Arc::new(CancelToken::default());
    if let Some(ui) = wb.avatar_ui.as_mut() {
        ui.voice_test.state = TestState::Speaking;
        ui.voice_test.stop = Some(Arc::clone(&stop));
    }
    let flag = Arc::clone(&stop);
    let spoken = cx.background_spawn(async move { speak(&models, &request, &flag) });
    cx.spawn(async move |this, cx| {
        let result = spoken.await;
        // Once the window is gone there is nobody to tell.
        this.update(cx, |this, cx| finished(this, &stop, result, cx))
    })
    .detach();
    cx.notify();
}

fn refuse(wb: &mut Workbench, reason: &str, cx: &mut Context<Workbench>) {
    if let Some(ui) = wb.avatar_ui.as_mut() {
        ui.voice_test.state = TestState::Failed(reason.to_owned());
    }
    cx.notify();
}

/// The sentence ended, was stopped or failed. A test that was stopped, or the screen of another
/// opening, is not the one that ended.
fn finished(
    wb: &mut Workbench,
    stop: &Arc<CancelToken>,
    result: Result<(), String>,
    cx: &mut Context<Workbench>,
) {
    if let Some(ui) = wb.avatar_ui.as_mut()
        && ui
            .voice_test
            .stop
            .as_ref()
            .is_some_and(|mine| Arc::ptr_eq(mine, stop))
    {
        ui.voice_test.stop = None;
        ui.voice_test.state = result.map_or_else(TestState::Failed, |()| TestState::Idle);
    }
    cx.notify();
}

/// Makes the voice and says the line on this device's loudspeaker. It may take as long as the model
/// needs, and runs on a thread that is not the window's.
fn speak(models: &VoiceModels, request: &VoiceTest, stop: &CancelToken) -> Result<(), String> {
    let synthesizer = models
        .catalogue()
        .synthesizing(
            &request.provider,
            request.voice.as_deref(),
            request.language.as_deref(),
            NORMAL_PACE,
        )
        .map_err(|error| error.to_string())?;
    say(
        synthesizer.as_ref(),
        &mut CpalSpeaker::default(),
        &request.line,
        stop,
    )
}

/// Synthesizes `line` and plays it until its end, or until `stop` says so: a sentence that was cut
/// short is not a failure.
fn say(
    synthesizer: &dyn SpeechSynthesizing,
    speaker: &mut dyn Speaker,
    line: &str,
    stop: &CancelToken,
) -> Result<(), String> {
    let speech = match synthesizer.synthesize(line, stop) {
        Ok(speech) => speech,
        // ignored: the person stopped it, and that is no failure.
        Err(_) if stop.is_cancelled() => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    if stop.is_cancelled() {
        return Ok(());
    }
    let (done, heard) = mpsc::channel();
    let played = speaker.play(
        Arc::new(speech),
        PlaybackDone::new(move |result| {
            // The receiver is gone only when this function returned first, and then nobody waits.
            if done.send(result).is_err() {
                soyeht_platform::log::event("voice.test_done_unheard", &[]);
            }
        }),
    );
    let outcome = match played {
        Err(error) => Err(error.to_string()),
        Ok(()) => loop {
            match heard.recv_timeout(LOOK_FOR_STOP) {
                Ok(result) => break result.map_err(|error| error.to_string()),
                Err(mpsc::RecvTimeoutError::Timeout) if !stop.is_cancelled() => {}
                // Stopped, or the speaker dropped the sentence: it was cut short.
                Err(mpsc::RecvTimeoutError::Timeout | mpsc::RecvTimeoutError::Disconnected) => {
                    break Ok(());
                }
            }
        },
    };
    speaker.stop();
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_voice::{AudioError, SpeechError, SynthesizedSpeech};
    use std::sync::Mutex;

    struct Voice(Result<(), &'static str>, Mutex<Vec<String>>);

    impl SpeechSynthesizing for Voice {
        fn synthesize(
            &self,
            sentence: &str,
            _: &CancelToken,
        ) -> Result<SynthesizedSpeech, SpeechError> {
            self.1.lock().unwrap().push(sentence.to_owned());
            self.0.map_err(|reason| SpeechError(reason.to_owned()))?;
            Ok(SynthesizedSpeech {
                samples: vec![0.0; 8],
                sample_rate: 8,
                timings: Vec::new(),
            })
        }
    }

    /// A loudspeaker that ends the sentence at once, fails, or never ends it.
    struct Loudspeaker {
        ends: Option<Result<(), AudioError>>,
        stopped: bool,
        held: Option<PlaybackDone>,
    }

    impl Speaker for Loudspeaker {
        fn play(
            &mut self,
            _: Arc<SynthesizedSpeech>,
            done: PlaybackDone,
        ) -> Result<(), AudioError> {
            match self.ends.take() {
                Some(result) => done.finish(result),
                None => self.held = Some(done),
            }
            Ok(())
        }

        fn stop(&mut self) {
            self.stopped = true;
        }

        fn position(&self) -> f64 {
            0.0
        }
    }

    fn loudspeaker(ends: Option<Result<(), AudioError>>) -> Loudspeaker {
        Loudspeaker {
            ends,
            stopped: false,
            held: None,
        }
    }

    #[test]
    fn the_line_is_heard_to_its_end_and_the_loudspeaker_is_closed() {
        let voice = Voice(Ok(()), Mutex::default());
        let mut speaker = loudspeaker(Some(Ok(())));
        let result = say(&voice, &mut speaker, "Hello.", &CancelToken::default());
        assert_eq!(result, Ok(()));
        assert_eq!(voice.1.lock().unwrap().as_slice(), ["Hello."]);
        assert!(speaker.stopped);
    }

    #[test]
    fn a_voice_that_fails_and_a_loudspeaker_that_fails_say_why() {
        let voice = Voice(Err("The voice is not installed."), Mutex::default());
        let mut unused = loudspeaker(None);
        let refused = say(&voice, &mut unused, "Hi.", &CancelToken::default());
        assert_eq!(refused, Err("The voice is not installed.".to_owned()));
        let voice = Voice(Ok(()), Mutex::default());
        let mut mute = loudspeaker(Some(Err(AudioError::NoOutput)));
        let result = say(&voice, &mut mute, "Hi.", &CancelToken::default());
        assert_eq!(result, Err("There is no loudspeaker.".to_owned()));
        assert!(mute.stopped);
    }

    #[test]
    fn a_sentence_that_is_stopped_ends_without_a_failure_and_closes_the_loudspeaker() {
        let voice = Voice(Ok(()), Mutex::default());
        let mut speaker = loudspeaker(None);
        let stop = CancelToken::default();
        let flag = stop.clone();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            flag.cancel();
        });
        assert_eq!(say(&voice, &mut speaker, "Hi.", &stop), Ok(()));
        stopper.join().unwrap();
        assert!(speaker.stopped);
        // Stopped before the voice finished: nothing is played at all.
        let mut untouched = loudspeaker(None);
        let early_stop = CancelToken::default();
        early_stop.cancel();
        let early = say(&voice, &mut untouched, "Hi.", &early_stop);
        assert_eq!(early, Ok(()));
        assert!(untouched.held.is_none());
    }

    #[test]
    fn stopping_or_closing_cancels_synthesis_in_flight() {
        struct WaitingVoice(mpsc::Sender<()>);
        impl SpeechSynthesizing for WaitingVoice {
            fn synthesize(
                &self,
                _: &str,
                cancel: &CancelToken,
            ) -> Result<SynthesizedSpeech, SpeechError> {
                self.0.send(()).unwrap();
                for _ in 0..3_000 {
                    if cancel.is_cancelled() {
                        return Err(SpeechError("cancelled".to_owned()));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(SpeechError("not cancelled".to_owned()))
            }
        }
        for close in [false, true] {
            let (started_tx, started_rx) = mpsc::channel();
            let stop = Arc::new(CancelToken::default());
            let mut run = VoiceTestRun {
                state: TestState::Speaking,
                stop: Some(Arc::clone(&stop)),
            };
            let worker = std::thread::spawn(move || {
                let mut speaker = loudspeaker(None);
                let result = say(&WaitingVoice(started_tx), &mut speaker, "Hi.", &stop);
                (result, speaker.held.is_none())
            });
            started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
            if close {
                drop(run);
            } else {
                run.stop();
            }
            assert_eq!(worker.join().unwrap(), (Ok(()), true));
        }
    }
}
