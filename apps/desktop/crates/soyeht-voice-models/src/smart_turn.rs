//! Smart Turn on the ONNX Runtime: from the last eight seconds of the person's turn, the probability
//! that they have finished, read from the sound of it (pace and fall in pitch) in 23 languages. The
//! audio is padded to eight seconds as the model's own code pads it (zeros in front, the newest
//! audio last), turned into Whisper's log-mel features, and read by the model.

use crate::mel::{FRAMES, LogMel, MELS, TURN};
use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use soyeht_onnx_runtime::ort;
use soyeht_protocol::client_policy::VOICE_END_OF_TURN_THRESHOLD;
use soyeht_voice::{EndOfTurn, ModelError, checked_probability, pad_turn_window};
use std::path::Path;
use std::sync::Mutex;

/// The turn is complete above this probability: the `threshold` of the model's own code.
const THRESHOLD: f64 = VOICE_END_OF_TURN_THRESHOLD;

/// What the model computes for the features of one turn.
pub(crate) trait TurnGraph: Send {
    /// The probability that the turn is complete, for `features` (80 rows of 800).
    fn run(&mut self, features: &[f32]) -> Result<f32, ModelError>;
}

pub struct SmartTurnEndOfTurn {
    graph: Mutex<Box<dyn TurnGraph>>,
    mel: LogMel,
}

impl SmartTurnEndOfTurn {
    /// Loads the model file at `model` into `environment`.
    pub fn load(environment: &Environment, model: &Path) -> Result<Self, ModelError> {
        let session = crate::runtime::session(environment, model).map_err(|_| {
            ModelError::Prediction("the Smart Turn model could not be loaded".to_owned())
        })?;
        Ok(Self::with_graph(Box::new(OrtTurn { session })))
    }

    pub(crate) fn with_graph(graph: Box<dyn TurnGraph>) -> Self {
        Self {
            graph: Mutex::new(graph),
            mel: LogMel::new(),
        }
    }

    /// The probability that the turn in `audio` is complete.
    pub(crate) fn probability(&self, audio: &[f32]) -> Result<f64, ModelError> {
        let features = self.mel.features(&pad_turn_window(audio), TURN);
        let mut graph = self.graph.lock().unwrap_or_else(|held| held.into_inner());
        checked_probability(f64::from(graph.run(&features)?))
    }
}

impl EndOfTurn for SmartTurnEndOfTurn {
    /// A model that fails to answer is an error: the loop then ends the turn at the pause.
    fn is_complete(&self, audio: &[f32]) -> Result<bool, ModelError> {
        Ok(self.probability(audio)? > THRESHOLD)
    }
}

struct OrtTurn {
    session: Session,
}

impl TurnGraph for OrtTurn {
    fn run(&mut self, features: &[f32]) -> Result<f32, ModelError> {
        let failed = |reason: &str| ModelError::Prediction(reason.to_owned());
        let input = Tensor::from_array(([1_usize, MELS, FRAMES], features.to_vec()))
            .map_err(|_| failed("the features could not be given to the model"))?;
        let outputs = self
            .session
            .run(ort::inputs!["input_features" => input])
            .map_err(|_| failed("the model did not run"))?;
        let (_, logits) = outputs
            .get("logits")
            .ok_or_else(|| failed("the model returned no probability"))?
            .try_extract_tensor::<f32>()
            .map_err(|_| failed("the model returned no probability"))?;
        logits
            .first()
            .copied()
            .ok_or_else(|| failed("the model returned no probability"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Answer(Result<f32, ModelError>, std::sync::Arc<Mutex<Vec<usize>>>);

    impl TurnGraph for Answer {
        fn run(&mut self, features: &[f32]) -> Result<f32, ModelError> {
            self.1.lock().unwrap().push(features.len());
            self.0.clone()
        }
    }

    fn turn(
        answer: Result<f32, ModelError>,
    ) -> (SmartTurnEndOfTurn, std::sync::Arc<Mutex<Vec<usize>>>) {
        let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
        (
            SmartTurnEndOfTurn::with_graph(Box::new(Answer(answer, seen.clone()))),
            seen,
        )
    }

    #[test]
    fn a_turn_is_complete_above_one_half_and_not_at_it() {
        for (answer, complete) in [(0.9, true), (0.5001, true), (0.5, false), (0.1, false)] {
            let (model, seen) = turn(Ok(answer));
            assert_eq!(model.is_complete(&[0.1; 1_000]), Ok(complete), "{answer}");
            // Whatever the length of the turn, the model is given 80 rows of 800.
            assert_eq!(*seen.lock().unwrap(), [MELS * FRAMES]);
        }
    }

    #[test]
    fn a_model_that_fails_or_answers_with_no_probability_is_an_error_not_a_finished_turn() {
        let (model, _) = turn(Err(ModelError::Prediction("scripted".to_owned())));
        assert!(model.is_complete(&[0.0; 10]).is_err());
        let (model, _) = turn(Ok(f32::NAN));
        assert!(model.is_complete(&[0.0; 10]).is_err());
        let (model, _) = turn(Ok(1.2));
        assert!(model.is_complete(&[0.0; 10]).is_err());
    }
}
