//! The microphone's samples as the voice models read them (contract 20, section 5): mono floats
//! at 16 kHz cut into frames of 32 ms, one voice-activity verdict for each, the last eight seconds
//! kept for the end-of-turn model, and the two floors the catalogue falls back to when a model
//! cannot answer (loudness; the pause alone). The rules are vectors in
//! `contracts/vectors/voice-front-end.json`, which the Apple clients pass too.

use soyeht_protocol::client_policy::{
    VOICE_ENERGY_MARGIN_DB, VOICE_ENERGY_RISE_DB, VOICE_ENERGY_SILENCE_DB, VOICE_ENERGY_SPAN_DB,
    VOICE_FRAME_MS, VOICE_LEVEL_WINDOW_MS, VOICE_SAMPLE_RATE, VOICE_TURN_WINDOW_SECONDS,
};
use std::fmt;

/// Samples per second of the audio the models read.
pub const SAMPLE_RATE: usize = VOICE_SAMPLE_RATE as usize;
/// The samples of one voice-activity frame: the size of the models' own window.
pub const FRAME_SAMPLES: usize = SAMPLE_RATE * VOICE_FRAME_MS as usize / 1_000;
/// The audio the end-of-turn model reads: the last 8 seconds of the turn.
pub const TURN_WINDOW_SAMPLES: usize = VOICE_TURN_WINDOW_SECONDS as usize * SAMPLE_RATE;

/// A voice model that could not answer: not a silence, a failure the loop reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelError {
    /// The model reads frames of `expected` samples and was given `got`.
    FrameSize { expected: usize, got: usize },
    /// The model failed, or answered with something that is not a probability.
    Prediction(String),
}

impl fmt::Display for ModelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FrameSize { expected, got } => write!(
                formatter,
                "The voice model reads frames of {expected} samples and was given {got}."
            ),
            Self::Prediction(reason) => write!(formatter, "The voice model failed: {reason}"),
        }
    }
}

impl std::error::Error for ModelError {}

/// `value` when it is a probability. A NaN or a number outside 0 to 1 is a model that went wrong,
/// which is not a silence nor a finished turn.
pub fn checked_probability(value: f64) -> Result<f64, ModelError> {
    if (0.0..=1.0).contains(&value) {
        Ok(value)
    } else {
        Err(ModelError::Prediction(
            "the model answered with a number that is not a probability".to_owned(),
        ))
    }
}

/// A voice-activity model: how likely one frame of audio is speech. It keeps state from frame to
/// frame, so one instance serves one stream.
pub trait VoiceActivity: Send {
    /// The probability, 0 to 1, that `frame` (`FRAME_SAMPLES` samples) holds speech. A model that
    /// cannot answer returns an error: that is not a silence.
    fn probability(&mut self, frame: &[f32]) -> Result<f64, ModelError>;
    /// Forgets the stream so far.
    fn reset(&mut self);
}

/// An end-of-turn model: whether the person has finished what they were saying, read from the
/// sound of the end of it rather than from a silence alone.
pub trait EndOfTurn: Send + Sync {
    /// `audio` is the last `TURN_WINDOW_SAMPLES` samples or fewer of the turn, at 16 kHz. A model
    /// that cannot answer returns an error, and the loop ends the turn at the pause.
    fn is_complete(&self, audio: &[f32]) -> Result<bool, ModelError>;
}

/// The end of turn with no model: a pause long enough is the end.
pub struct SilenceEndOfTurn;

impl EndOfTurn for SilenceEndOfTurn {
    fn is_complete(&self, _audio: &[f32]) -> Result<bool, ModelError> {
        Ok(true)
    }
}

/// What the end-of-turn model reads: the last eight seconds of the turn, the newest audio last,
/// with zeros in front when the turn is shorter.
pub fn pad_turn_window(audio: &[f32]) -> Vec<f32> {
    let tail = &audio[audio.len().saturating_sub(TURN_WINDOW_SAMPLES)..];
    let mut padded = vec![0.0; TURN_WINDOW_SAMPLES - tail.len()];
    padded.extend_from_slice(tail);
    padded
}

/// The root-mean-square of `samples`, 0 to 1 for samples in -1 to 1.
pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum = samples
        .iter()
        .fold(0.0_f32, |sum, sample| sum + sample * sample);
    (sum / samples.len() as f32).sqrt()
}

/// How loud speech is at a moment, for what draws or drives the avatar's mouth: the loudness of
/// the 32 ms of `samples` that start `position` seconds in, 0 outside the audio.
pub fn speech_level(samples: &[f32], sample_rate: u32, position: f64) -> f32 {
    if sample_rate == 0 || !position.is_finite() || position < 0.0 {
        return 0.0;
    }
    let rate = f64::from(sample_rate);
    let start = (position * rate) as usize;
    let window = ((VOICE_LEVEL_WINDOW_MS as f64 / 1_000.0 * rate) as usize).max(1);
    let end = samples.len().min(start.saturating_add(window));
    samples.get(start..end).map_or(0.0, rms)
}

/// Voice activity from loudness alone: a frame is speech when it is clearly louder than the
/// quietest the room has been lately. It is the floor of the catalogue: it needs no model, and it
/// takes any loud noise for speech, which the recognizer then answers with no words.
#[derive(Default)]
pub struct EnergyVoiceActivity {
    floor_db: Option<f64>,
}

impl EnergyVoiceActivity {
    fn decibels(frame: &[f32]) -> f64 {
        20.0 * f64::from(rms(frame)).max(1e-6).log10()
    }

    fn read(&mut self, frame: &[f32]) -> f64 {
        let level = Self::decibels(frame);
        let floor = level.min(self.floor_db.unwrap_or(level) + VOICE_ENERGY_RISE_DB);
        self.floor_db = Some(floor);
        if level <= VOICE_ENERGY_SILENCE_DB {
            return 0.0;
        }
        ((level - floor - VOICE_ENERGY_MARGIN_DB) / VOICE_ENERGY_SPAN_DB).clamp(0.0, 1.0)
    }
}

impl VoiceActivity for EnergyVoiceActivity {
    fn probability(&mut self, frame: &[f32]) -> Result<f64, ModelError> {
        Ok(self.read(frame))
    }

    fn reset(&mut self) {
        self.floor_db = None;
    }
}

/// One frame of the microphone with the model's verdict on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// The time the frame's audio ended, in milliseconds on the microphone's clock.
    pub at: i64,
    pub probability: f64,
    /// The loudness of the frame, 0 to 1.
    pub level: f32,
    /// The microphone's samples up to the end of this frame, counted from the start of the stream.
    pub end: usize,
}

/// What a run of samples completed.
#[derive(Debug, Default)]
pub struct Processed {
    pub frames: Vec<Frame>,
    /// Set once, when the model failed and the loudness detector took over for the rest of the
    /// stream.
    pub failure: Option<ModelError>,
}

/// The microphone's samples cut into frames and read by the voice-activity model, with the last
/// eight seconds of audio in a ring (the end-of-turn model reads them, and a recognizer that starts
/// late is given the audio from before it started).
pub struct FrontEnd {
    /// The model the loop was given, and the detector in use: after a failure of the model the
    /// loudness detector reads the rest of the stream, and the next stream starts with the model.
    primary: Box<dyn VoiceActivity>,
    fallback: EnergyVoiceActivity,
    fell_back: bool,
    pending: Vec<f32>,
    ring: Vec<f32>,
    written: usize,
}

impl FrontEnd {
    pub fn new(detector: Box<dyn VoiceActivity>) -> Self {
        Self {
            primary: detector,
            fallback: EnergyVoiceActivity::default(),
            fell_back: false,
            pending: Vec::new(),
            ring: vec![0.0; TURN_WINDOW_SAMPLES],
            written: 0,
        }
    }

    /// Starts a stream: the model is trusted again and forgets the last stream, and the clock is
    /// back at 0.
    pub fn reset(&mut self) {
        self.primary.reset();
        self.fallback.reset();
        self.fell_back = false;
        self.pending.clear();
        self.written = 0;
    }

    /// The frames that `samples` completes, with the model's verdict on each.
    pub fn process(&mut self, samples: &[f32]) -> Processed {
        let mut result = Processed::default();
        self.pending.extend_from_slice(samples);
        let mut offset = 0;
        while self.pending.len() - offset >= FRAME_SAMPLES {
            let frame: Vec<f32> = self.pending[offset..offset + FRAME_SAMPLES].to_vec();
            offset += FRAME_SAMPLES;
            for sample in &frame {
                let slot = self.written % TURN_WINDOW_SAMPLES;
                self.ring[slot] = *sample;
                self.written += 1;
            }
            let probability = self.read(&frame, &mut result.failure);
            result.frames.push(Frame {
                at: (self.written * 1_000 / SAMPLE_RATE) as i64,
                probability,
                level: rms(&frame),
                end: self.written,
            });
        }
        self.pending.drain(..offset);
        result
    }

    fn read(&mut self, frame: &[f32], failure: &mut Option<ModelError>) -> f64 {
        if self.fell_back {
            return self.fallback.read(frame);
        }
        match self.primary.probability(frame) {
            Ok(probability) => probability,
            Err(error) => {
                self.fell_back = true;
                *failure = Some(error);
                self.fallback.read(frame)
            }
        }
    }

    /// The last eight seconds of the turn, oldest first.
    pub fn window(&self) -> Vec<f32> {
        self.between(
            self.written.saturating_sub(TURN_WINDOW_SAMPLES),
            self.written,
        )
    }

    /// The samples of the stream from `from` up to `to`, as far as the ring still holds them.
    pub fn between(&self, from: usize, to: usize) -> Vec<f32> {
        let start = from.max(self.written.saturating_sub(TURN_WINDOW_SAMPLES));
        (start..to.min(self.written))
            .map(|index| self.ring[index % TURN_WINDOW_SAMPLES])
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_is_what_the_policy_says() {
        assert_eq!(FRAME_SAMPLES * 1_000 / SAMPLE_RATE, 32);
        assert_eq!(TURN_WINDOW_SAMPLES, 128_000);
    }

    #[test]
    fn a_silent_room_is_not_speech_and_no_model_means_the_pause_decides() {
        let mut energy = EnergyVoiceActivity::default();
        assert_eq!(energy.read(&[0.0; FRAME_SAMPLES]), 0.0);
        assert_eq!(SilenceEndOfTurn.is_complete(&[]), Ok(true));
    }
}
