//! The providers as the voice loop's ports: a `SpeechRecognizing` that starts one recognizer for each
//! turn, and a `SpeechSynthesizing` that makes the audio of a sentence. Neither the local nor the
//! cloud recognizer gives partial text: each listens to the whole turn and answers once, when the
//! turn ends, as the Apple clients' cloud recognizer does.

use crate::cloud::{CloudRequests, CloudSpeechError, MAXIMUM_RECORDING_SECONDS, primary_language};
use soyeht_platform::log;
use soyeht_protocol::client_policy::{
    VOICE_BUFFERED_FINALIZE_MS_PER_AUDIO_SECOND, VOICE_CLOUD_DEADLINE_BASE_SECONDS,
    VOICE_FINALIZE_TIMEOUT_MS,
};
use soyeht_voice::{
    Authorization, CancelToken, RecognitionSink, SAMPLE_RATE, SpeechError, SpeechEvent,
    SpeechRecognizer, SpeechRecognizing, SpeechSession, SpeechSynthesizing, SynthesizedSpeech,
    System,
};
use soyeht_voice_models::{KOKORO_SAMPLE_RATE, Kokoro, SpeechModelError, Whisper};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What the person is told when the recognizer's thread panics.
const RECOGNIZER_PANICKED: &str = "The recognizer stopped unexpectedly.";
const TURN_DROPPED: &str = "The turn was dropped.";
const SENTENCE_DROPPED: &str = "The sentence is no longer wanted.";

/// An empty clip: nothing the voice can pronounce is passed over in silence, not a failure.
fn silence() -> SynthesizedSpeech {
    SynthesizedSpeech {
        samples: Vec::new(),
        sample_rate: KOKORO_SAMPLE_RATE,
        timings: Vec::new(),
    }
}

/// What turns the audio of one turn into words: a model on this device, or a provider.
pub(crate) trait Transcriber: Send + Sync {
    /// Whether this recognizer can be used now, with the reason when it cannot.
    fn readiness(&self) -> Authorization;
    /// The words of `audio` (mono, 16 kHz). `cancelled` says the answer is no longer wanted.
    fn transcribe(
        &self,
        audio: &[f32],
        session: &SpeechSession,
        cancelled: &Arc<AtomicBool>,
    ) -> Result<String, SpeechError>;
}

pub(crate) struct LocalTranscriber(pub(crate) Arc<Whisper>);

impl Transcriber for LocalTranscriber {
    fn readiness(&self) -> Authorization {
        Authorization::Authorized
    }

    fn transcribe(
        &self,
        audio: &[f32],
        session: &SpeechSession,
        cancelled: &Arc<AtomicBool>,
    ) -> Result<String, SpeechError> {
        let language = session.language.as_deref().and_then(primary_language);
        self.0
            .transcribe(audio, language.as_deref(), &|| {
                cancelled.load(Ordering::Relaxed)
            })
            .map_err(|error| {
                // A turn that was cancelled is not a failure.
                if error != SpeechModelError::Cancelled {
                    log::failure("voice.recognizer_failed", &error);
                }
                SpeechError(error.to_string())
            })
    }
}

pub(crate) struct CloudTranscriber(pub(crate) CloudRequests);

impl Transcriber for CloudTranscriber {
    fn readiness(&self) -> Authorization {
        match self.0.configuration.credential(self.0.vault.as_ref()) {
            Ok(_) => Authorization::Authorized,
            Err(error) => Authorization::Unavailable(error.to_string()),
        }
    }

    fn transcribe(
        &self,
        audio: &[f32],
        session: &SpeechSession,
        cancelled: &Arc<AtomicBool>,
    ) -> Result<String, SpeechError> {
        if cancelled.load(Ordering::Relaxed) {
            return Err(SpeechError(TURN_DROPPED.to_owned()));
        }
        let check = Arc::clone(cancelled);
        let result = soyeht_process::with_cancel(
            move || check.load(Ordering::Relaxed),
            || {
                self.0
                    .transcribe(audio, session.language.as_deref(), &session.vocabulary)
            },
        );
        if cancelled.load(Ordering::Relaxed) {
            return Err(SpeechError(TURN_DROPPED.to_owned()));
        }
        result.map_err(|error| {
            if error == CloudSpeechError::Cancelled {
                return SpeechError(TURN_DROPPED.to_owned());
            }
            log::failure("voice.recognizer_failed", &error);
            SpeechError(error.to_string())
        })
    }
}

/// The recognizers of a catalogue, as the loop starts them.
pub struct BufferedRecognizing {
    engine: Arc<dyn Transcriber>,
}

impl BufferedRecognizing {
    pub(crate) fn new(engine: Arc<dyn Transcriber>) -> Self {
        Self { engine }
    }
}

impl SpeechRecognizing for BufferedRecognizing {
    fn authorize(&mut self) -> Authorization {
        self.engine.readiness()
    }

    fn start(
        &mut self,
        session: &SpeechSession,
        events: RecognitionSink,
    ) -> Result<Box<dyn SpeechRecognizer>, SpeechError> {
        match self.engine.readiness() {
            Authorization::Authorized => Ok(Box::new(Turn {
                engine: self.engine.clone(),
                session: session.clone(),
                events,
                samples: Vec::new(),
                heard: 0,
                cancelled: Arc::new(AtomicBool::new(false)),
            })),
            Authorization::Denied(reason) | Authorization::Unavailable(reason) => {
                Err(SpeechError(reason))
            }
            Authorization::Fixable(help) => Err(SpeechError(help.text(System::current()))),
        }
    }
}

/// One turn: the audio so far, which is read when the turn ends.
struct Turn {
    engine: Arc<dyn Transcriber>,
    session: SpeechSession,
    events: RecognitionSink,
    samples: Vec<f32>,
    /// How many samples the turn held, which `finish` takes away.
    heard: usize,
    cancelled: Arc<AtomicBool>,
}

impl SpeechRecognizer for Turn {
    fn feed(&mut self, samples: &[f32]) {
        // A turn longer than the limit is cut: the audio past it is dropped.
        let limit = SAMPLE_RATE * MAXIMUM_RECORDING_SECONDS;
        let room = limit.saturating_sub(self.samples.len());
        self.samples
            .extend_from_slice(&samples[..samples.len().min(room)]);
        self.heard = self.samples.len();
    }

    /// The loop's own wait, and for each second of the turn `bufferedFinalizeMsPerAudioSecond`: the
    /// model reads the turn at its end, a provider takes its upload (the policy assumes an uplink
    /// of 64 KiB/s). At most the deadline of a request; a turn that outlasts it is lost, and the
    /// loop says so.
    fn final_wait_ms(&self) -> Option<i64> {
        let seconds = self.heard as f64 / SAMPLE_RATE as f64;
        let wait = VOICE_FINALIZE_TIMEOUT_MS as f64
            + VOICE_BUFFERED_FINALIZE_MS_PER_AUDIO_SECOND as f64 * seconds;
        let longest = VOICE_CLOUD_DEADLINE_BASE_SECONDS as f64 * 1_000.0;
        Some(wait.min(longest) as i64)
    }

    fn finish(&mut self) {
        if self.cancelled.load(Ordering::Relaxed) {
            return;
        }
        if self.samples.is_empty() {
            self.events.send(SpeechEvent::Final(String::new()));
            return;
        }
        let engine = self.engine.clone();
        let session = self.session.clone();
        let events = self.events.clone();
        let cancelled = self.cancelled.clone();
        let samples = std::mem::take(&mut self.samples);
        let spawned = std::thread::Builder::new()
            .name("soyeht-recognizer".to_owned())
            .spawn(move || {
                let wanted = || !cancelled.load(Ordering::Relaxed);
                // A panic in the model is a recognizer that failed, said as one: the turn would
                // otherwise wait for its words until its deadline, and then say another reason.
                let result = soyeht_platform::crash::caught(|| {
                    engine.transcribe(&samples, &session, &cancelled)
                })
                .unwrap_or_else(|panic| {
                    drop(panic);
                    log::event("voice.work_panicked", &[("work", "recognizer")]);
                    Err(SpeechError(RECOGNIZER_PANICKED.to_owned()))
                });
                if wanted() {
                    events.send(match result {
                        Ok(text) => SpeechEvent::Final(text),
                        Err(error) => SpeechEvent::Failed(error.0),
                    });
                }
            });
        if spawned.is_err() {
            self.events.send(SpeechEvent::Failed(
                "The recognizer could not start.".to_owned(),
            ));
        }
    }

    fn cancel(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.samples.clear();
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// Kokoro speaking one voice at one pace.
pub(crate) struct LocalVoice {
    pub(crate) kokoro: Arc<Kokoro>,
    pub(crate) voice: String,
    pub(crate) speed: f32,
}

impl SpeechSynthesizing for LocalVoice {
    fn synthesize(
        &self,
        sentence: &str,
        cancel: &CancelToken,
    ) -> Result<SynthesizedSpeech, SpeechError> {
        let samples = match self
            .kokoro
            .synthesize(sentence, &self.voice, self.speed, &|| cancel.is_cancelled())
        {
            Ok(samples) => samples,
            Err(SpeechModelError::NothingToSay) => return Ok(silence()),
            Err(error) => {
                if error != SpeechModelError::Cancelled {
                    log::failure("voice.synthesis_failed", &error);
                }
                return Err(SpeechError(error.to_string()));
            }
        };
        Ok(SynthesizedSpeech {
            samples,
            sample_rate: KOKORO_SAMPLE_RATE,
            // The model gives none: the mouth follows the loudness of what plays.
            timings: Vec::new(),
        })
    }
}

/// A cloud provider speaking one voice at one pace.
pub(crate) struct CloudVoice {
    pub(crate) requests: CloudRequests,
    pub(crate) voice: Option<String>,
    pub(crate) speed: f64,
}

impl CloudVoice {
    fn synthesize_until(
        &self,
        sentence: &str,
        cancelled: impl Fn() -> bool + 'static,
    ) -> Result<SynthesizedSpeech, SpeechError> {
        if cancelled() {
            return Err(SpeechError(SENTENCE_DROPPED.to_owned()));
        }
        let check = Rc::new(cancelled);
        let of_curl = Rc::clone(&check);
        let spoken = soyeht_process::with_cancel(
            move || of_curl(),
            || {
                self.requests
                    .speak(sentence, self.voice.as_deref(), self.speed)
            },
        );
        if check() {
            return Err(SpeechError(SENTENCE_DROPPED.to_owned()));
        }
        let spoken = match spoken {
            Ok(spoken) => spoken,
            Err(CloudSpeechError::Cancelled) => {
                return Err(SpeechError(SENTENCE_DROPPED.to_owned()));
            }
            Err(CloudSpeechError::EmptyText) => return Ok(silence()),
            // Of a row of dots a provider makes no sound; of words, that is a failure.
            Err(CloudSpeechError::NoAudio) if !sentence.contains(char::is_alphanumeric) => {
                return Ok(silence());
            }
            Err(error) => {
                log::failure("voice.synthesis_failed", &error);
                return Err(SpeechError(error.to_string()));
            }
        };
        Ok(SynthesizedSpeech {
            samples: spoken.samples,
            sample_rate: spoken.sample_rate,
            timings: Vec::new(),
        })
    }
}

impl SpeechSynthesizing for CloudVoice {
    fn synthesize(
        &self,
        sentence: &str,
        cancel: &CancelToken,
    ) -> Result<SynthesizedSpeech, SpeechError> {
        let check = cancel.clone();
        self.synthesize_until(sentence, move || check.is_cancelled())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    /// Says what it was scripted to say, and keeps what it was asked.
    struct Scripted {
        answer: Result<String, SpeechError>,
        ready: Authorization,
        heard: Mutex<Vec<(usize, Option<String>)>>,
    }

    impl Scripted {
        fn saying(answer: Result<&str, &str>) -> Arc<Self> {
            Arc::new(Self {
                answer: answer
                    .map(str::to_owned)
                    .map_err(|reason| SpeechError(reason.to_owned())),
                ready: Authorization::Authorized,
                heard: Mutex::new(Vec::new()),
            })
        }
    }

    impl Transcriber for Scripted {
        fn readiness(&self) -> Authorization {
            self.ready.clone()
        }

        fn transcribe(
            &self,
            audio: &[f32],
            session: &SpeechSession,
            _: &Arc<AtomicBool>,
        ) -> Result<String, SpeechError> {
            self.heard
                .lock()
                .unwrap()
                .push((audio.len(), session.language.clone()));
            self.answer.clone()
        }
    }

    fn turn(engine: Arc<Scripted>) -> (Box<dyn SpeechRecognizer>, Receiver<SpeechEvent>) {
        let (sender, receiver) = channel();
        let sink = RecognitionSink::new(move |event| drop(sender.send(event)));
        let session = SpeechSession {
            language: Some("pt-BR".to_owned()),
            vocabulary: Vec::new(),
        };
        let recognizer = BufferedRecognizing::new(engine)
            .start(&session, sink)
            .unwrap();
        (recognizer, receiver)
    }

    #[test]
    fn a_turn_is_read_once_when_it_ends_and_the_answer_is_final() {
        let engine = Scripted::saying(Ok("hello there"));
        let (mut recognizer, events) = turn(engine.clone());
        recognizer.feed(&[0.1; 1000]);
        recognizer.feed(&[0.1; 500]);
        assert!(
            events.try_recv().is_err(),
            "nothing is said while the person talks"
        );
        recognizer.finish();
        assert_eq!(
            events.recv_timeout(Duration::from_secs(5)),
            Ok(SpeechEvent::Final("hello there".to_owned()))
        );
        assert_eq!(
            *engine.heard.lock().unwrap(),
            [(1500, Some("pt-BR".to_owned()))]
        );
    }

    /// A recognizer whose model panics.
    struct Panicking;

    impl Transcriber for Panicking {
        fn readiness(&self) -> Authorization {
            Authorization::Authorized
        }

        fn transcribe(
            &self,
            _: &[f32],
            _: &SpeechSession,
            _: &Arc<AtomicBool>,
        ) -> Result<String, SpeechError> {
            panic!("a model panicked");
        }
    }

    #[test]
    fn a_model_that_panics_is_a_recognizer_that_failed_and_says_so() {
        let (sender, receiver) = channel();
        let sink = RecognitionSink::new(move |event| drop(sender.send(event)));
        let mut recognizer = BufferedRecognizing::new(Arc::new(Panicking))
            .start(&SpeechSession::default(), sink)
            .unwrap();
        recognizer.feed(&[0.1; 100]);
        recognizer.finish();
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(5)),
            Ok(SpeechEvent::Failed(RECOGNIZER_PANICKED.to_owned()))
        );
    }

    #[test]
    fn a_turn_with_no_audio_is_final_and_blank_and_asks_nobody() {
        let engine = Scripted::saying(Ok("never"));
        let (mut recognizer, events) = turn(engine.clone());
        recognizer.finish();
        assert_eq!(events.try_recv(), Ok(SpeechEvent::Final(String::new())));
        assert!(engine.heard.lock().unwrap().is_empty());
    }

    #[test]
    fn a_failure_is_the_event_and_a_turn_that_was_cancelled_says_nothing() {
        let (mut recognizer, events) = turn(Scripted::saying(Err(
            "The provider did not answer in time.",
        )));
        recognizer.feed(&[0.1; 10]);
        recognizer.finish();
        assert_eq!(
            events.recv_timeout(Duration::from_secs(5)),
            Ok(SpeechEvent::Failed(
                "The provider did not answer in time.".to_owned()
            ))
        );
        let engine = Scripted::saying(Ok("late"));
        let (mut recognizer, events) = turn(engine.clone());
        recognizer.feed(&[0.1; 10]);
        recognizer.cancel();
        recognizer.finish();
        assert!(events.recv_timeout(Duration::from_millis(300)).is_err());
        // The audio dropped by the cancel is not read.
        assert!(engine.heard.lock().unwrap().is_empty());
    }

    #[test]
    fn a_turn_is_cut_at_the_limit() {
        let engine = Scripted::saying(Ok("long"));
        let (mut recognizer, events) = turn(engine.clone());
        let limit = SAMPLE_RATE * MAXIMUM_RECORDING_SECONDS;
        recognizer.feed(&vec![0.0; limit - 5]);
        recognizer.feed(&[0.0; 100]);
        recognizer.feed(&[0.0; 100]);
        recognizer.finish();
        events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(engine.heard.lock().unwrap()[0].0, limit);
    }

    #[test]
    fn a_recognizer_that_cannot_be_used_says_why_and_starts_nothing() {
        let engine = Arc::new(Scripted {
            answer: Ok(String::new()),
            ready: Authorization::Unavailable("Add the provider's API key first.".to_owned()),
            heard: Mutex::new(Vec::new()),
        });
        let mut recognizing = BufferedRecognizing::new(engine);
        assert_eq!(
            recognizing.authorize(),
            Authorization::Unavailable("Add the provider's API key first.".to_owned())
        );
        let sink = RecognitionSink::new(|_| {});
        let refused = recognizing.start(&SpeechSession::default(), sink).err();
        assert_eq!(
            refused,
            Some(SpeechError("Add the provider's API key first.".to_owned()))
        );
    }

    #[test]
    fn a_longer_turn_is_given_a_longer_wait_for_its_words_up_to_a_ceiling() {
        let (mut recognizer, _events) = turn(Scripted::saying(Ok("x")));
        let wait = |recognizer: &dyn SpeechRecognizer| recognizer.final_wait_ms().unwrap();
        assert_eq!(wait(recognizer.as_ref()), 3_000);
        recognizer.feed(&[0.0; SAMPLE_RATE * 10]);
        assert_eq!(wait(recognizer.as_ref()), 3_000 + 10 * 500);
        recognizer.feed(&vec![0.0; SAMPLE_RATE * 400]);
        assert_eq!(wait(recognizer.as_ref()), 120_000);
    }

    fn cloud_requests(
        base_url: &str,
        transport: Arc<dyn crate::cloud::Transport>,
    ) -> CloudRequests {
        let configuration: crate::cloud::CloudSpeechConfiguration =
            serde_json::from_value(serde_json::json!({
                "id": "cloud.example",
                "name": "Example",
                "baseURL": base_url,
                "requiresKey": false,
                "transcriptionModel": "listen-1",
                "speechModel": "speak-1",
                "voices": ["river"],
            }))
            .unwrap();
        CloudRequests {
            configuration,
            vault: Arc::new(crate::vault::memory::MemoryKeyVault::default()),
            transport,
        }
    }

    /// Accepts one connection, signals `connected`, and holds the socket open until `release` fires.
    fn stalling_server() -> (
        String,
        Receiver<()>,
        std::sync::mpsc::Sender<()>,
        std::thread::JoinHandle<()>,
    ) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://127.0.0.1:{}/v1",
            listener.local_addr().unwrap().port()
        );
        let (seen_tx, seen_rx) = channel();
        let (release_tx, release_rx) = channel();
        let handle = std::thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            seen_tx.send(()).unwrap();
            // ignored: the server exits once released or timed out.
            let _ = release_rx.recv_timeout(Duration::from_secs(30));
        });
        (url, seen_rx, release_tx, handle)
    }

    /// What `run` answers when it is cancelled while the server at the address it is given holds
    /// its request.
    fn answer_when_cancelled<T: Send + 'static>(
        run: impl FnOnce(&str, Arc<AtomicBool>) -> T + Send + 'static,
    ) -> T {
        let (url, connected, release, server) = stalling_server();
        let cancelled = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&cancelled);
        let (done_tx, done_rx) = channel();
        let worker = std::thread::spawn(move || done_tx.send(run(&url, seen)).unwrap());
        connected.recv_timeout(Duration::from_secs(10)).unwrap();
        cancelled.store(true, Ordering::Relaxed);
        let answer = done_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        // ignored: the server thread may have already exited.
        let _ = release.send(());
        worker.join().unwrap();
        server.join().unwrap();
        answer
    }

    #[test]
    fn cancelling_a_cloud_voice_or_recognizer_mid_request_stops_curl_promptly() {
        let folder =
            std::env::temp_dir().join(format!("soyeht-voice-cancel-test-{}", std::process::id()));
        let transport = Arc::new(crate::cloud::CurlTransport::new(folder.clone()));
        let curl = transport.clone();
        let spoken = answer_when_cancelled(move |url, cancelled| {
            let voice = CloudVoice {
                requests: cloud_requests(url, curl),
                voice: None,
                speed: 1.0,
            };
            voice.synthesize_until("Hello there.", move || cancelled.load(Ordering::Relaxed))
        });
        assert_eq!(spoken.err(), Some(SpeechError(SENTENCE_DROPPED.to_owned())));
        let heard = answer_when_cancelled(move |url, cancelled| {
            CloudTranscriber(cloud_requests(url, transport)).transcribe(
                &[0.1; 160],
                &SpeechSession::default(),
                &cancelled,
            )
        });
        assert_eq!(heard, Err(SpeechError(TURN_DROPPED.to_owned())));
        drop(std::fs::remove_dir_all(folder));
    }

    #[test]
    fn a_cloud_voice_with_nothing_to_pronounce_is_silent_and_words_without_sound_are_a_failure() {
        let transport = Arc::new(crate::cloud::fake::Fake::answering(
            200,
            &crate::wav::encode(&[], 24_000),
        ));
        let voice = CloudVoice {
            requests: cloud_requests("http://localhost:8880/v1", transport.clone()),
            voice: None,
            speed: 1.0,
        };
        let blank = voice.synthesize("  \n ", &CancelToken::default()).unwrap();
        assert!(blank.samples.is_empty() && blank.timings.is_empty());
        assert_eq!(blank.sample_rate, KOKORO_SAMPLE_RATE);
        assert!(transport.seen.lock().unwrap().is_empty());

        let dots = voice.synthesize("...", &CancelToken::default()).unwrap();
        assert!(dots.samples.is_empty());
        let words = voice.synthesize("Hello.", &CancelToken::default());
        assert_eq!(
            words.err(),
            Some(SpeechError(CloudSpeechError::NoAudio.to_string()))
        );
        assert_eq!(transport.seen.lock().unwrap().len(), 2);
    }
}
