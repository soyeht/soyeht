//! The front end of the voice models against `contracts/vectors/voice-front-end.json`, which the
//! Apple clients pass too: frames and their loudness, the loudness detector, the last eight
//! seconds, the end-of-turn model's padding, the fall back from a model that cannot answer, what
//! counts as a probability, and the envelope of a sentence being played.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{Obj, parse, read_groups};
use serde_json::Value;
use soyeht_voice::{
    EnergyVoiceActivity, FRAME_SAMPLES, FrontEnd, ModelError, VoiceActivity, checked_probability,
    pad_turn_window, speech_level,
};

const VECTORS: &str = include_str!("../../../../../contracts/vectors/voice-front-end.json");

/// The samples a case names: the segments, expanded the way every client expands them.
fn samples(segments: &[Value], path: &str) -> Vec<f32> {
    let mut out = Vec::new();
    for (index, value) in segments.iter().enumerate() {
        let mut segment = Obj::new(value, format!("{path}[{index}]"));
        let count = usize::try_from(segment.integer("count")).unwrap();
        let keys: Vec<&str> = ["constant", "alternating", "sine", "ramp"]
            .into_iter()
            .filter(|key| segment.has(key))
            .collect();
        assert_eq!(keys.len(), 1, "{path}[{index}] names one kind of segment");
        match keys[0] {
            "constant" => {
                let value = segment.number("constant") as f32;
                out.extend(std::iter::repeat_n(value, count));
            }
            "alternating" => {
                let value = segment.number("alternating") as f32;
                out.extend((0..count).map(|i| if i % 2 == 0 { value } else { -value }));
            }
            "sine" => {
                let mut sine = segment.object("sine");
                let (amplitude, step) =
                    (sine.number("amplitude") as f32, sine.number("step") as f32);
                sine.done();
                out.extend((0..count).map(|i| amplitude * (i as f32 * step).sin()));
            }
            _ => {
                let mut ramp = segment.object("ramp");
                let (start, step) = (ramp.number("start") as f32, ramp.number("step") as f32);
                ramp.done();
                out.extend((0..count).map(|i| start + i as f32 * step));
            }
        }
        segment.done();
    }
    out
}

fn near(got: f64, want: f64, tolerance: f64, what: &str) {
    assert!(
        (got - want).abs() <= tolerance,
        "{what}: {got} is not {want}"
    );
}

/// A detector that answers from a script: a number, or a failure.
struct Scripted {
    answers: Vec<Option<f64>>,
    next: usize,
}

impl VoiceActivity for Scripted {
    fn probability(&mut self, _frame: &[f32]) -> Result<f64, ModelError> {
        let answer = self.answers.get(self.next).copied().flatten();
        self.next += 1;
        answer.ok_or_else(|| ModelError::Prediction("scripted".to_owned()))
    }

    fn reset(&mut self) {}
}

fn silent() -> Box<dyn VoiceActivity> {
    Box::new(Scripted {
        answers: vec![Some(0.0); 4_000],
        next: 0,
    })
}

struct Vectors<'a> {
    tolerance: f64,
    frames: Vec<(String, &'a Value)>,
    energy: Vec<(String, &'a Value)>,
    window: Vec<(String, &'a Value)>,
    padded: Vec<(String, &'a Value)>,
    fallback: Vec<(String, &'a Value)>,
    probabilities: Vec<(String, &'a Value)>,
    envelope: Vec<(String, &'a Value)>,
}

fn read(file: &Value) -> Vectors<'_> {
    read_groups(file, "voice-front-end", |groups| Vectors {
        tolerance: groups.number("tolerance"),
        frames: groups.group("frames"),
        energy: groups.group("energy"),
        window: groups.group("window"),
        padded: groups.group("paddedTurn"),
        fallback: groups.group("fallback"),
        probabilities: groups.group("probabilities"),
        envelope: groups.group("envelope"),
    })
}

/// `Some(number)`, or `None` for the JSON null.
fn optional(value: &Value) -> Option<f64> {
    value.as_f64()
}

#[test]
fn frames_have_the_end_time_of_their_audio_and_the_loudness_of_their_samples() {
    let file = parse(VECTORS);
    let vectors = read(&file);
    for (path, case) in &vectors.frames {
        let mut case = Obj::new(case, path.clone());
        let name = case.string("name");
        let audio = samples(case.array("segments"), path);
        let chunks: Vec<usize> = case
            .array("chunks")
            .iter()
            .map(|value| usize::try_from(value.as_u64().unwrap()).unwrap())
            .collect();
        let expect = case.array("expect");
        let mut front_end = FrontEnd::new(silent());
        let mut frames = Vec::new();
        let (mut offset, mut turn) = (0, 0);
        while offset < audio.len() {
            let end = (offset + chunks[turn % chunks.len()]).min(audio.len());
            frames.extend(front_end.process(&audio[offset..end]).frames);
            (offset, turn) = (end, turn + 1);
        }
        assert_eq!(frames.len(), expect.len(), "{name}");
        for (frame, want) in frames.iter().zip(expect) {
            let mut want = Obj::new(want, format!("{path}.expect"));
            assert_eq!(frame.at, want.integer("at"), "{name}");
            near(
                f64::from(frame.level),
                want.number("level"),
                vectors.tolerance,
                name,
            );
            want.done();
        }
        case.done();
    }
}

#[test]
fn the_loudness_detector_follows_the_rules_of_the_contract() {
    let file = parse(VECTORS);
    let vectors = read(&file);
    for (path, case) in &vectors.energy {
        let mut case = Obj::new(case, path.clone());
        let name = case.string("name");
        let audio = samples(case.array("segments"), path);
        let expect = case.array("expect");
        let mut detector = EnergyVoiceActivity::default();
        let got: Vec<f64> = audio
            .as_chunks::<FRAME_SAMPLES>()
            .0
            .iter()
            .map(|frame| detector.probability(frame).unwrap())
            .collect();
        assert_eq!(got.len(), expect.len(), "{name}");
        for (got, want) in got.iter().zip(expect) {
            near(*got, want.as_f64().unwrap(), vectors.tolerance, name);
        }
        case.done();
    }
}

#[test]
fn the_window_holds_the_last_eight_seconds_of_whole_frames_oldest_first() {
    let file = parse(VECTORS);
    let vectors = read(&file);
    for (path, case) in &vectors.window {
        let mut case = Obj::new(case, path.clone());
        let name = case.string("name");
        let audio = samples(case.array("segments"), path);
        let mut want = case.object("expect");
        let mut front_end = FrontEnd::new(silent());
        front_end.process(&audio);
        let window = front_end.window();
        assert_eq!(window.len() as i64, want.integer("length"), "{name}");
        assert_eq!(
            window.first().map(|v| f64::from(*v)),
            optional(want.get("first")),
            "{name}"
        );
        assert_eq!(
            window.last().map(|v| f64::from(*v)),
            optional(want.get("last")),
            "{name}"
        );
        // Oldest first: the samples of a ramp rise.
        assert!(window.windows(2).all(|pair| pair[0] < pair[1]), "{name}");
        want.done();
        case.done();
    }
}

#[test]
fn the_end_of_turn_model_reads_eight_seconds_with_zeros_in_front() {
    let file = parse(VECTORS);
    let vectors = read(&file);
    for (path, case) in &vectors.padded {
        let mut case = Obj::new(case, path.clone());
        let name = case.string("name");
        let count = usize::try_from(case.integer("count")).unwrap();
        let audio: Vec<f32> = (1..=count).map(|i| i as f32).collect();
        let mut want = case.object("expect");
        let padded = pad_turn_window(&audio);
        assert_eq!(padded.len() as i64, want.integer("length"), "{name}");
        let zeros = padded.iter().take_while(|value| **value == 0.0).count();
        assert_eq!(zeros as i64, want.integer("zeros"), "{name}");
        let tail = &padded[zeros..];
        assert_eq!(
            tail.first().map(|v| f64::from(*v)),
            optional(want.get("first")),
            "{name}"
        );
        assert_eq!(
            tail.last().map(|v| f64::from(*v)),
            optional(want.get("last")),
            "{name}"
        );
        want.done();
        case.done();
    }
}

#[test]
fn a_model_that_cannot_answer_is_replaced_by_loudness_until_the_next_stream() {
    let file = parse(VECTORS);
    let vectors = read(&file);
    for (path, case) in &vectors.fallback {
        let mut case = Obj::new(case, path.clone());
        let name = case.string("name");
        let answers: Vec<Option<f64>> = case
            .array("model")
            .iter()
            .map(|value| value.as_f64())
            .collect();
        let mut front_end = FrontEnd::new(Box::new(Scripted { answers, next: 0 }));
        for (index, stream) in case.array("streams").iter().enumerate() {
            let mut stream = Obj::new(stream, format!("{path}.streams[{index}]"));
            front_end.reset();
            let audio = samples(stream.array("segments"), path);
            let expect = stream.array("expect");
            let failure_at = stream.get("failureAt").as_u64();
            // One frame at a time, to see which one the model failed on.
            let (mut frames, mut failed_at) = (Vec::new(), None);
            for frame in audio.as_chunks::<FRAME_SAMPLES>().0 {
                let processed = front_end.process(frame);
                if processed.failure.is_some() {
                    assert!(failed_at.is_none(), "{name}: the failure is reported once");
                    failed_at = Some(frames.len() as u64);
                }
                frames.extend(processed.frames);
            }
            assert_eq!(frames.len(), expect.len(), "{name}");
            for (frame, want) in frames.iter().zip(expect) {
                near(
                    frame.probability,
                    want.as_f64().unwrap(),
                    vectors.tolerance,
                    name,
                );
            }
            assert_eq!(failed_at, failure_at, "{name}");
            stream.done();
        }
        case.done();
    }
}

#[test]
fn only_a_number_from_0_to_1_is_a_probability() {
    let file = parse(VECTORS);
    let vectors = read(&file);
    for (path, case) in &vectors.probabilities {
        let mut case = Obj::new(case, path.clone());
        let name = case.string("name");
        let value = match case.get("value") {
            Value::String(text) if text == "nan" => f64::NAN,
            Value::String(text) if text == "inf" => f64::INFINITY,
            number => number.as_f64().unwrap(),
        };
        assert_eq!(
            checked_probability(value).is_ok(),
            case.boolean("valid"),
            "{name}"
        );
        case.done();
    }
}

#[test]
fn the_envelope_is_the_loudness_of_32_ms_of_the_audio_at_a_position() {
    let file = parse(VECTORS);
    let vectors = read(&file);
    for (path, case) in &vectors.envelope {
        let mut case = Obj::new(case, path.clone());
        let name = case.string("name");
        let audio = samples(case.array("segments"), path);
        let rate = u32::try_from(case.integer("sampleRate")).unwrap();
        let level = f64::from(speech_level(&audio, rate, case.number("position")));
        near(level, case.number("level"), vectors.tolerance, name);
        case.done();
    }
}

#[test]
fn a_position_that_is_not_a_number_has_no_envelope() {
    assert_eq!(speech_level(&[0.5; 3_200], 16_000, f64::NAN), 0.0);
    assert_eq!(speech_level(&[0.5; 3_200], 16_000, f64::INFINITY), 0.0);
}
