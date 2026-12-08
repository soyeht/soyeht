//! The queue of sentences of the loop's core: what is spoken, in what order, when the person is not
//! talking, and what was heard of it when they talk over it.

use super::*;

impl LoopCore {
    /// Speaks what waits when the person is not talking, and ends the reply when it is all said.
    pub(super) fn pump(&mut self) {
        if !matches!(self.speaking, Speaking::Idle) || self.machine.phase() == VoiceTurnPhase::Off {
            return;
        }
        let current = self.machine.phase();
        if !self.sentences.is_empty() || self.held.is_some() {
            if MAY_PLAY.contains(&current) {
                self.advance();
            }
        } else if !self.awaiting_reply
            && !self.replies.has_pending()
            && REPLY_OVER_IN.contains(&current)
        {
            self.played.clear();
            self.send(VoiceTurnInput::ReplyFinished);
        }
    }

    /// Takes the next sentence of the queue, the voice already working on the one after it.
    pub(super) fn advance(&mut self) {
        let Some((sentence, source)) = self.take() else {
            self.speaking = Speaking::Idle;
            self.pump();
            return;
        };
        if self.prefetched.is_none()
            && let Some(next) = self.sentences.front().cloned()
        {
            let job = self.start_job(&next);
            self.prefetched = Some((next, job));
        }
        match source {
            Taken::Ready(speech) => self.speech_ready(sentence, Ok(speech)),
            Taken::Job(job) => {
                self.speaking = Speaking::Making { sentence, job };
                self.job_done(job);
            }
        }
    }

    /// The next sentence to speak with its audio on the way: the one that was held, the one whose
    /// voice is already working, or the first that waits.
    fn take(&mut self) -> Option<(String, Taken)> {
        if let Some((sentence, speech)) = self.held.take() {
            return Some((sentence, Taken::Ready(speech)));
        }
        if !self.sentences.is_empty()
            && let Some((sentence, job)) = self.prefetched.take()
        {
            self.sentences.pop_front();
            return Some((sentence, Taken::Job(job)));
        }
        let first = self.sentences.pop_front()?;
        let job = self.start_job(&first);
        Some((first, Taken::Job(job)))
    }

    pub(super) fn start_job(&mut self, sentence: &str) -> u64 {
        self.job_count += 1;
        let job = self.job_count;
        let cancel = CancelToken::default();
        self.jobs.insert(
            job,
            Job {
                cancel: cancel.clone(),
                result: None,
            },
        );
        let (voice, mailbox, sentence) = (
            self.synthesizer.clone(),
            self.mailbox.clone(),
            sentence.to_owned(),
        );
        let failed = mailbox.clone();
        let started = self.spawner.spawn(Box::new(move || {
            let result = guarded("synthesis", || voice.synthesize(&sentence, &cancel))
                .unwrap_or_else(|| Err(SpeechError("The voice stopped unexpectedly.".to_owned())))
                .map(Arc::new);
            mailbox.post(Event::Synthesized { job, result });
        }));
        if !started {
            let reason = SpeechError("The voice could not start.".to_owned());
            failed.post(Event::Synthesized {
                job,
                result: Err(reason),
            });
        }
        job
    }

    pub(super) fn synthesized(
        &mut self,
        job: u64,
        result: Result<Arc<SynthesizedSpeech>, SpeechError>,
    ) {
        // A job that was cut off is gone, and so is its answer.
        let Some(entry) = self.jobs.get_mut(&job) else {
            return;
        };
        entry.result = Some(result);
        self.job_done(job);
    }

    /// The loop is waiting for `job` and it has an answer: go on with the sentence.
    pub(super) fn job_done(&mut self, job: u64) {
        let Speaking::Making { job: waiting, .. } = &self.speaking else {
            return;
        };
        if *waiting != job {
            return;
        }
        let Some(result) = self
            .jobs
            .get_mut(&job)
            .and_then(|entry| entry.result.take())
        else {
            return;
        };
        self.jobs.remove(&job);
        if let Speaking::Making { sentence, .. } =
            std::mem::replace(&mut self.speaking, Speaking::Idle)
        {
            self.speech_ready(sentence, result);
        }
    }

    pub(super) fn speech_ready(
        &mut self,
        sentence: String,
        result: Result<Arc<SynthesizedSpeech>, SpeechError>,
    ) {
        let speech = match result {
            Ok(speech) => speech,
            Err(error) => {
                self.publish(|status| status.failure = Some(error.0));
                self.advance();
                return;
            }
        };
        // The avatar does not talk over the person: a sentence is held while they talk, and is
        // spoken when the machine says the floor is free.
        if !MAY_PLAY.contains(&self.machine.phase()) {
            self.held = Some((sentence, speech));
            self.speaking = Speaking::Idle;
            self.pump();
            return;
        }
        self.play(sentence, speech);
    }

    pub(super) fn play(&mut self, sentence: String, speech: Arc<SynthesizedSpeech>) {
        self.speaking = Speaking::Playing {
            sentence: sentence.clone(),
            speech: speech.clone(),
        };
        self.publish(|status| {
            status.current_sentence = Some(sentence.clone());
            status.current_speech = Some(speech.clone());
            status.playback_position = 0.0;
        });
        self.send(VoiceTurnInput::SentenceStarted { text: &sentence });
        // A phase that took the floor in between has already cut the speaking.
        if !matches!(self.speaking, Speaking::Playing { .. }) {
            return;
        }
        let epoch = self.speech_epoch;
        let mailbox = self.mailbox.clone();
        let done = PlaybackDone::new(move |result| {
            mailbox.post(Event::PlaybackEnded { epoch, result });
        });
        if let Err(error) = self.speaker.play(speech, done) {
            self.clear_current();
            self.speaking = Speaking::Idle;
            self.publish(|status| status.failure = Some(error.to_string()));
            // A loudspeaker that could not play is closed, so that the next sentence opens it again.
            self.speaker.stop();
            self.advance();
        }
    }

    pub(super) fn playback_ended(&mut self, epoch: u64, result: Result<(), AudioError>) {
        if epoch != self.speech_epoch {
            return;
        }
        let Speaking::Playing { sentence, .. } =
            std::mem::replace(&mut self.speaking, Speaking::Idle)
        else {
            return;
        };
        self.clear_current();
        match result {
            Ok(()) => self.played.push(sentence),
            Err(error) => {
                self.publish(|status| status.failure = Some(error.to_string()));
                self.speaker.stop();
            }
        }
        self.advance();
    }

    pub(super) fn clear_current(&self) {
        self.publish(|status| {
            status.output_level = 0.0;
            status.current_sentence = None;
            status.current_speech = None;
            status.playback_position = 0.0;
        });
    }

    pub(super) fn update_output(&self) {
        let Speaking::Playing { speech, .. } = &self.speaking else {
            return;
        };
        let position = self.speaker.position();
        let level = speech_level(&speech.samples, speech.sample_rate, position);
        self.publish(|status| {
            status.output_level = level;
            status.playback_position = position;
        });
    }

    pub(super) fn stop_playback(&mut self) {
        self.heard_on_interruption = Some(self.heard_now());
        self.cut_speaking();
        self.speaker.stop();
    }

    pub(super) fn cancel_reply(&mut self) {
        self.cut_speaking();
        self.replies.cancel();
        self.sentences.clear();
        self.held = None;
        self.played.clear();
        self.awaiting_reply = false;
        (self.hooks.on_cancel_reply)();
    }

    pub(super) fn cut_speaking(&mut self) {
        self.speech_epoch += 1;
        self.speaking = Speaking::Idle;
        self.prefetched = None;
        for job in self.jobs.values() {
            job.cancel.cancel();
        }
        self.jobs.clear();
        self.clear_current();
    }

    /// What has been heard of the reply: the sentences played, and the part of the one playing that
    /// its position in the audio covers.
    pub(super) fn heard_now(&self) -> String {
        let position = self.speaker.position();
        let (current, seconds, timings) = match &self.speaking {
            Speaking::Playing { sentence, speech } => (
                Some(sentence.as_str()),
                speech.seconds(),
                Some(speech.timings.as_slice()),
            ),
            _ => (None, 0.0, None),
        };
        let fraction = if seconds > 0.0 {
            position / seconds
        } else {
            0.0
        };
        heard_text(&self.played, current, fraction, timings, position)
    }
}

enum Taken {
    Ready(Arc<SynthesizedSpeech>),
    Job(u64),
}
