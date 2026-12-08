//! The voice loop as the avatar pane's voice session (contract 20, section 7): the adapter between
//! `VoiceSession`, which the window's conversation calls from its drawing, and `VoiceLoop`, which runs
//! on a thread of its own. Every call returns at once; what the loop does behind it (a permission, a
//! device, the models) comes back as the phase, the failure, and the outputs of `poll`.

use super::{VoiceHooks, VoiceLoop, VoiceLoopOptions, VoicePorts};
use crate::conversation::{LoopOutput, StageVoice, VoiceSession, Wake};
use crate::machine::VoiceTurnPhase;
use std::sync::{Arc, Mutex, PoisonError};

/// What the loop said that the conversation has not taken yet.
type Outputs = Arc<Mutex<Vec<LoopOutput>>>;

/// A voice session that runs the loop of the app.
pub struct LoopSession {
    voice_loop: VoiceLoop,
    outputs: Outputs,
}

impl LoopSession {
    /// Starts the loop's thread, which builds its ports with `ports` (the models and the devices open
    /// there, not on the caller's thread). `wake` is called, from the loop's thread, whenever the
    /// window has something to see: a turn, a cancel, a change of what the stage reads.
    pub fn spawn(
        ports: impl FnOnce() -> Result<VoicePorts, String> + Send + 'static,
        options: VoiceLoopOptions,
        wake: &Wake,
    ) -> std::io::Result<Self> {
        let outputs = Outputs::default();
        let (turns, cancels, changes) = (outputs.clone(), outputs.clone(), Arc::clone(wake));
        let (turn_wake, cancel_wake) = (Arc::clone(wake), Arc::clone(wake));
        let voice_loop = VoiceLoop::spawn(
            ports,
            options,
            VoiceHooks {
                on_turn: Box::new(move |turn| {
                    turns
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(LoopOutput::Turn {
                            text: turn.text,
                            heard: turn.heard_of_interrupted_reply,
                        });
                    turn_wake();
                }),
                on_cancel_reply: Box::new(move || {
                    cancels
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(LoopOutput::CancelReply);
                    cancel_wake();
                }),
                on_change: Box::new(move || changes()),
            },
        )?;
        Ok(Self {
            voice_loop,
            outputs,
        })
    }
}

impl VoiceSession for LoopSession {
    fn listen(&mut self) -> Result<(), String> {
        self.voice_loop.start();
        Ok(())
    }

    fn speak_only(&mut self) -> Result<(), String> {
        self.voice_loop.start_speaking();
        Ok(())
    }

    fn stop(&mut self) {
        self.voice_loop.stop();
    }

    fn reply_updated(&mut self, markdown: &str, is_final: bool, id: &str) {
        self.voice_loop.reply_updated(markdown, is_final, id);
    }

    fn reply_ended(&mut self) {
        self.voice_loop.reply_ended();
    }

    fn interrupt(&mut self) {
        self.voice_loop.interrupt();
    }

    fn phase(&self) -> VoiceTurnPhase {
        self.voice_loop.status().phase
    }

    fn failure(&self) -> Option<String> {
        self.voice_loop.status().failure
    }

    fn heard(&self) -> Option<StageVoice> {
        let status = self.voice_loop.status();
        status.current_sentence.map(|_| StageVoice {
            position: status.playback_position,
            level: status.output_level,
        })
    }

    fn poll(&mut self) -> Vec<LoopOutput> {
        std::mem::take(&mut *self.outputs.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// A session that could not even start its thread: it says why at the first `listen`, so the
/// conversation shows it and ends the voice.
pub struct RefusedSession(pub String);

impl VoiceSession for RefusedSession {
    fn listen(&mut self) -> Result<(), String> {
        Err(self.0.clone())
    }

    fn speak_only(&mut self) -> Result<(), String> {
        Err(self.0.clone())
    }

    fn stop(&mut self) {}

    fn reply_updated(&mut self, _markdown: &str, _is_final: bool, _id: &str) {}

    fn reply_ended(&mut self) {}

    fn interrupt(&mut self) {}

    fn phase(&self) -> VoiceTurnPhase {
        VoiceTurnPhase::Off
    }

    fn failure(&self) -> Option<String> {
        Some(self.0.clone())
    }

    fn heard(&self) -> Option<StageVoice> {
        None
    }

    fn poll(&mut self) -> Vec<LoopOutput> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::front_end::{FRAME_SAMPLES, SilenceEndOfTurn};
    use crate::voice_loop::fakes::{
        FakeMic, FakeRecognizing, FakeSpeaker, FakeVoice, MicState, Recognizers, ScriptedActivity,
        SpeakerState,
    };
    use crate::voice_loop::{Authorization, SpeechEvent};
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
    use std::time::Duration;

    fn eventually(condition: impl Fn() -> bool) {
        for _ in 0..2_000 {
            if condition() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(condition());
    }

    struct Fakes {
        mic: Arc<Mutex<MicState>>,
        speaker: Arc<Mutex<SpeakerState>>,
        recognizers: Arc<Mutex<Recognizers>>,
        level: Arc<AtomicU32>,
        wakes: Arc<AtomicUsize>,
    }

    fn session() -> (LoopSession, Fakes) {
        let fakes = Fakes {
            mic: Arc::default(),
            speaker: Arc::default(),
            recognizers: Arc::default(),
            level: Arc::new(AtomicU32::new(0)),
            wakes: Arc::default(),
        };
        let (mic, speaker) = (fakes.mic.clone(), fakes.speaker.clone());
        let (recognizers, level) = (fakes.recognizers.clone(), fakes.level.clone());
        let counted = fakes.wakes.clone();
        let wake: Wake = Arc::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        });
        let session = LoopSession::spawn(
            move || {
                Ok(VoicePorts {
                    microphone: Box::new(FakeMic(mic)),
                    speaker: Box::new(FakeSpeaker(speaker)),
                    recognizing: Box::new(FakeRecognizing(recognizers)),
                    synthesizer: Arc::new(FakeVoice::default()),
                    activity: Box::new(ScriptedActivity(level)),
                    end_of_turn: Arc::new(SilenceEndOfTurn),
                })
            },
            VoiceLoopOptions::half_duplex(),
            &wake,
        )
        .unwrap();
        (session, fakes)
    }

    #[test]
    fn a_spoken_turn_comes_out_of_poll_and_the_window_is_woken_for_it() {
        let (mut session, fakes) = session();
        session.listen().unwrap();
        eventually(|| fakes.mic.lock().unwrap().sink.is_some());
        let sink = fakes.mic.lock().unwrap().sink.clone().unwrap();
        fakes.level.store(900, Ordering::Relaxed);
        sink.samples(vec![0.0; 4 * FRAME_SAMPLES]);
        eventually(|| !fakes.recognizers.lock().unwrap().made.is_empty());
        let events = fakes.recognizers.lock().unwrap().made[0].1.clone();
        events.send(SpeechEvent::Partial("hello".to_owned()));
        fakes.level.store(100, Ordering::Relaxed);
        sink.samples(vec![0.0; 12 * FRAME_SAMPLES]);
        events.send(SpeechEvent::Final("hello".to_owned()));
        let mut out = Vec::new();
        for _ in 0..2_000 {
            out.extend(session.poll());
            if !out.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            out,
            [LoopOutput::Turn {
                text: "hello".to_owned(),
                heard: None
            }]
        );
        assert!(fakes.wakes.load(Ordering::Relaxed) > 0);
        assert_ne!(session.phase(), VoiceTurnPhase::Off);
        assert!(session.poll().is_empty());
    }

    #[test]
    fn a_reply_is_spoken_and_the_stage_hears_where_it_is() {
        let (mut session, fakes) = session();
        session.speak_only().unwrap();
        eventually(|| session.phase() == VoiceTurnPhase::Waiting);
        session.reply_updated("Good morning, how are you?", true, "m1");
        eventually(|| !fakes.speaker.lock().unwrap().played.is_empty());
        fakes.speaker.lock().unwrap().position = 0.25;
        eventually(|| session.heard().is_some_and(|voice| voice.position == 0.25));
        // The microphone was never opened for a session that only speaks.
        assert_eq!(fakes.mic.lock().unwrap().started, 0);
        session.stop();
        eventually(|| session.phase() == VoiceTurnPhase::Off);
        assert!(session.heard().is_none());
    }

    #[test]
    fn a_refusal_of_the_recognizer_is_the_failure_with_the_phase_off() {
        let (mut session, fakes) = session();
        fakes.recognizers.lock().unwrap().refuse =
            Some(Authorization::Denied("No microphone for you.".to_owned()));
        session.listen().unwrap();
        eventually(|| session.failure().is_some());
        assert_eq!(session.failure().as_deref(), Some("No microphone for you."));
        assert_eq!(session.phase(), VoiceTurnPhase::Off);
    }

    #[test]
    fn a_session_that_could_not_start_says_why_at_the_first_listen() {
        let mut refused = RefusedSession("The voice thread did not start.".to_owned());
        assert_eq!(
            refused.listen(),
            Err("The voice thread did not start.".to_owned())
        );
        assert_eq!(refused.phase(), VoiceTurnPhase::Off);
    }
}
