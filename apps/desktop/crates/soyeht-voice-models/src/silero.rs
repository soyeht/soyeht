//! Silero VAD on the ONNX Runtime: the speech probability of every frame of the policy's 32 ms at 16 kHz,
//! in the model's own way (the project's `OnnxWrapper`): each frame is read with the last 64 samples
//! of the frame before it in front, and the model's recurrent state of 2 x 128 carries from frame to
//! frame. One instance serves one stream.

use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use soyeht_voice::{FRAME_SAMPLES, ModelError, SAMPLE_RATE, VoiceActivity, checked_probability};
use std::path::Path;

/// The samples the model reads before each frame, taken from the end of the frame before.
const CONTEXT: usize = 64;
/// The model's state: two layers of 128.
const STATE: usize = 2 * 128;

/// What the model computes for one input, which the real model and the tests' stand-ins answer.
pub(crate) trait SileroGraph: Send {
    /// The probability and the next state for `input` (context and frame) and `state`.
    fn run(&mut self, input: &[f32], state: &[f32]) -> Result<(f32, Vec<f32>), ModelError>;
}

pub struct SileroVoiceActivity {
    graph: Box<dyn SileroGraph>,
    context: [f32; CONTEXT],
    state: Vec<f32>,
}

impl SileroVoiceActivity {
    /// Loads the model file at `model` into `environment`.
    pub fn load(environment: &Environment, model: &Path) -> Result<Self, ModelError> {
        let session = crate::runtime::session(environment, model).map_err(|_| {
            ModelError::Prediction("the Silero model could not be loaded".to_owned())
        })?;
        Ok(Self::with_graph(Box::new(OrtSilero { session })))
    }

    pub(crate) fn with_graph(graph: Box<dyn SileroGraph>) -> Self {
        Self {
            graph,
            context: [0.0; CONTEXT],
            state: vec![0.0; STATE],
        }
    }
}

impl VoiceActivity for SileroVoiceActivity {
    /// A frame of another size is an error, not a silence.
    fn probability(&mut self, frame: &[f32]) -> Result<f64, ModelError> {
        if frame.len() != FRAME_SAMPLES {
            return Err(ModelError::FrameSize {
                expected: FRAME_SAMPLES,
                got: frame.len(),
            });
        }
        let mut input = Vec::with_capacity(CONTEXT + FRAME_SAMPLES);
        input.extend_from_slice(&self.context);
        input.extend_from_slice(frame);
        let (probability, state) = self.graph.run(&input, &self.state)?;
        if state.len() != STATE {
            return Err(ModelError::Prediction(
                "the model returned a state of another size".to_owned(),
            ));
        }
        let probability = checked_probability(f64::from(probability))?;
        // The state and the context move on only for an answer that was taken.
        self.state = state;
        self.context
            .copy_from_slice(&frame[FRAME_SAMPLES - CONTEXT..]);
        Ok(probability)
    }

    fn reset(&mut self) {
        self.context = [0.0; CONTEXT];
        self.state = vec![0.0; STATE];
    }
}

struct OrtSilero {
    session: Session,
}

impl SileroGraph for OrtSilero {
    fn run(&mut self, input: &[f32], state: &[f32]) -> Result<(f32, Vec<f32>), ModelError> {
        let failed = |reason: &str| ModelError::Prediction(reason.to_owned());
        let audio = Tensor::from_array(([1_usize, input.len()], input.to_vec()))
            .map_err(|_| failed("the audio could not be given to the model"))?;
        let state = Tensor::from_array(([2_usize, 1, 128], state.to_vec()))
            .map_err(|_| failed("the state could not be given to the model"))?;
        let rate = Tensor::from_array(((), vec![SAMPLE_RATE as i64]))
            .map_err(|_| failed("the rate could not be given to the model"))?;
        let outputs = self
            .session
            .run(ort::inputs!["input" => audio, "state" => state, "sr" => rate])
            .map_err(|_| failed("the model did not run"))?;
        let (_, probability) = outputs["output"]
            .try_extract_tensor::<f32>()
            .map_err(|_| failed("the model returned no probability"))?;
        let (_, next) = outputs["stateN"]
            .try_extract_tensor::<f32>()
            .map_err(|_| failed("the model returned no state"))?;
        let probability = *probability
            .first()
            .ok_or_else(|| failed("the model returned no probability"))?;
        Ok((probability, next.to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model that records what it was given and answers a script.
    struct Recording {
        inputs: Vec<Vec<f32>>,
        states: Vec<Vec<f32>>,
        answers: Vec<Result<f32, ModelError>>,
    }

    impl SileroGraph for Recording {
        fn run(&mut self, input: &[f32], state: &[f32]) -> Result<(f32, Vec<f32>), ModelError> {
            self.inputs.push(input.to_vec());
            self.states.push(state.to_vec());
            let step = self.inputs.len() as f32;
            let answer = self.answers.remove(0)?;
            Ok((answer, vec![step; STATE]))
        }
    }

    /// The same, seen from outside the box the detector owns.
    struct Shared(std::sync::Arc<std::sync::Mutex<Recording>>);

    impl SileroGraph for Shared {
        fn run(&mut self, input: &[f32], state: &[f32]) -> Result<(f32, Vec<f32>), ModelError> {
            self.0.lock().unwrap().run(input, state)
        }
    }

    fn detector(
        answers: Vec<Result<f32, ModelError>>,
    ) -> (
        SileroVoiceActivity,
        std::sync::Arc<std::sync::Mutex<Recording>>,
    ) {
        let recording = std::sync::Arc::new(std::sync::Mutex::new(Recording {
            inputs: Vec::new(),
            states: Vec::new(),
            answers,
        }));
        (
            SileroVoiceActivity::with_graph(Box::new(Shared(recording.clone()))),
            recording,
        )
    }

    fn frame(value: f32) -> Vec<f32> {
        (0..FRAME_SAMPLES)
            .map(|index| value + index as f32)
            .collect()
    }

    #[test]
    fn each_frame_is_read_with_the_end_of_the_one_before_and_the_state_that_it_left() {
        let (mut detector, recording) = detector(vec![Ok(0.25), Ok(0.5), Ok(0.75)]);
        for value in [1000.0, 2000.0, 3000.0] {
            detector.probability(&frame(value)).unwrap();
        }
        let recording = recording.lock().unwrap();
        assert!(
            recording
                .inputs
                .iter()
                .all(|input| input.len() == CONTEXT + FRAME_SAMPLES)
        );
        // The first frame has no context; the second has the last 64 samples of the first.
        assert!(
            recording.inputs[0][..CONTEXT]
                .iter()
                .all(|sample| *sample == 0.0)
        );
        assert_eq!(
            recording.inputs[1][..CONTEXT],
            frame(1000.0)[FRAME_SAMPLES - CONTEXT..]
        );
        assert_eq!(recording.inputs[2][CONTEXT..], frame(3000.0));
        // The state of a call is the state the model returned for the call before.
        assert!(recording.states[0].iter().all(|value| *value == 0.0));
        assert!(recording.states[1].iter().all(|value| *value == 1.0));
        assert!(recording.states[2].iter().all(|value| *value == 2.0));
    }

    #[test]
    fn a_new_stream_starts_clean() {
        let (mut detector, recording) = detector(vec![Ok(0.1), Ok(0.2)]);
        detector.probability(&frame(1.0)).unwrap();
        detector.reset();
        detector.probability(&frame(2.0)).unwrap();
        let recording = recording.lock().unwrap();
        assert!(
            recording.inputs[1][..CONTEXT]
                .iter()
                .all(|sample| *sample == 0.0)
        );
        assert!(recording.states[1].iter().all(|value| *value == 0.0));
    }

    #[test]
    fn a_frame_of_another_size_is_an_error_and_the_model_is_not_asked() {
        let (mut detector, recording) = detector(vec![]);
        assert_eq!(
            detector.probability(&[0.0; 100]),
            Err(ModelError::FrameSize {
                expected: FRAME_SAMPLES,
                got: 100
            })
        );
        assert!(recording.lock().unwrap().inputs.is_empty());
    }

    #[test]
    fn an_answer_that_is_not_a_probability_is_an_error_and_moves_nothing_on() {
        let (mut detector, recording) = detector(vec![Ok(1.5), Ok(f32::NAN), Ok(0.5)]);
        assert!(detector.probability(&frame(1.0)).is_err());
        assert!(detector.probability(&frame(2.0)).is_err());
        assert_eq!(detector.probability(&frame(3.0)).unwrap(), 0.5);
        // The two bad answers left neither a state nor a context behind.
        let recording = recording.lock().unwrap();
        assert!(recording.states[2].iter().all(|value| *value == 0.0));
        assert!(
            recording.inputs[2][..CONTEXT]
                .iter()
                .all(|sample| *sample == 0.0)
        );
    }

    #[test]
    fn a_model_that_fails_is_an_error_not_a_silence() {
        let (mut detector, _) = detector(vec![Err(ModelError::Prediction("scripted".to_owned()))]);
        assert!(detector.probability(&frame(1.0)).is_err());
    }
}
