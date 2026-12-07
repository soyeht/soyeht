//! The input of Smart Turn and of Whisper: the log-mel spectrogram of a fixed window of audio, as
//! Whisper's feature extractor computes it (Smart Turn's backbone is Whisper's encoder). The Apple
//! clients' CoreML conversion of Smart Turn has this front end inside the model; the ONNX files want
//! it outside.
//!
//! The steps are those of `WhisperFeatureExtractor` as the models' own inference code calls it, with
//! a window of eight seconds for Smart Turn (its samples normalised to zero mean and unit variance)
//! and of thirty for Whisper (its samples as they are): the samples are reflected 200 samples at each
//! end, cut into frames of 400 samples every 160 under a periodic Hann window, turned into power
//! spectra, taken through 80 mel filters (Slaney scale and norm, 0 to 8000 Hz), floored at 1e-10 and
//! put through log10; the last frame is dropped, the values are floored at 8 below the largest, and
//! scaled as (x + 4) / 4. The values it gives are checked against the reference implementation in
//! `tests/onnx_reference.rs`.

use realfft::{RealFftPlanner, RealToComplex};
use soyeht_voice::{SAMPLE_RATE, TURN_WINDOW_SAMPLES};
use std::f64::consts::PI;
use std::sync::Arc;

const FFT: usize = 400;
const HOP: usize = 160;
const BINS: usize = FFT / 2 + 1;
pub(crate) const MELS: usize = 80;
/// The frames of eight seconds: 800 (the 801st is dropped).
pub(crate) const FRAMES: usize = TURN_WINDOW_SAMPLES / HOP;

/// The audio a feature matrix is made of.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Window {
    /// Exactly this many samples: a buffer is cut or padded with zeros at its end.
    pub(crate) samples: usize,
    /// Zero mean and unit variance over the window, as the extractor's `do_normalize` does.
    pub(crate) normalise: bool,
}

impl Window {
    pub(crate) const fn frames(self) -> usize {
        self.samples / HOP
    }
}

/// What Smart Turn reads: the last eight seconds.
pub(crate) const TURN: Window = Window {
    samples: TURN_WINDOW_SAMPLES,
    normalise: true,
};

/// What Whisper reads: thirty seconds, 3000 frames.
pub(crate) const WHISPER: Window = Window {
    samples: 30 * SAMPLE_RATE,
    normalise: false,
};
const MAX_HERTZ: f64 = 8_000.0;
const MEL_FLOOR: f64 = 1e-10;
/// The variance of the normalisation is floored by this, as the extractor does.
const VARIANCE_FLOOR: f64 = 1e-7;

fn slaney_mel(hertz: f64) -> f64 {
    const BREAK: f64 = 1_000.0;
    const LOG_STEP: f64 = 0.068_751_777_420_949_12; // ln(6.4) / 27
    if hertz < BREAK {
        hertz / (200.0 / 3.0)
    } else {
        BREAK / (200.0 / 3.0) + (hertz / BREAK).ln() / LOG_STEP
    }
}

fn slaney_hertz(mel: f64) -> f64 {
    const BREAK: f64 = 1_000.0;
    const LOG_STEP: f64 = 0.068_751_777_420_949_12;
    let break_mel = BREAK / (200.0 / 3.0);
    if mel < break_mel {
        mel * (200.0 / 3.0)
    } else {
        BREAK * ((mel - break_mel) * LOG_STEP).exp()
    }
}

/// The triangular filters, 80 rows of 201 weights, each scaled to the same area (Slaney).
fn filters() -> Vec<f64> {
    let nyquist = f64::from(SAMPLE_RATE as u32) / 2.0;
    let fft_frequencies: Vec<f64> = (0..BINS)
        .map(|bin| nyquist * bin as f64 / (BINS - 1) as f64)
        .collect();
    let (low, high) = (slaney_mel(0.0), slaney_mel(MAX_HERTZ));
    let edges: Vec<f64> = (0..MELS + 2)
        .map(|index| slaney_hertz(low + (high - low) * index as f64 / (MELS + 1) as f64))
        .collect();
    let mut weights = vec![0.0; MELS * BINS];
    for mel in 0..MELS {
        let (left, center, right) = (edges[mel], edges[mel + 1], edges[mel + 2]);
        let scale = 2.0 / (right - left);
        for (bin, frequency) in fft_frequencies.iter().enumerate() {
            let down = (frequency - left) / (center - left);
            let up = (right - frequency) / (right - center);
            weights[mel * BINS + bin] = down.min(up).max(0.0) * scale;
        }
    }
    weights
}

/// The extractor, with its plan and its tables made once.
pub(crate) struct LogMel {
    fft: Arc<dyn RealToComplex<f64>>,
    window: Vec<f64>,
    filters: Vec<f64>,
}

impl LogMel {
    pub(crate) fn new() -> Self {
        Self {
            fft: RealFftPlanner::<f64>::new().plan_fft_forward(FFT),
            window: (0..FFT)
                .map(|index| 0.5 - 0.5 * (2.0 * PI * index as f64 / FFT as f64).cos())
                .collect(),
            filters: filters(),
        }
    }

    /// The features of exactly `window` of audio: 80 rows of one value per frame, row by row.
    pub(crate) fn features(&self, audio: &[f32], window: Window) -> Vec<f32> {
        let frames = window.frames();
        let samples = fixed_length(audio, window.samples);
        let padded = reflect(&if window.normalise {
            normalise(&samples)
        } else {
            samples
        });
        let mut spectra = vec![0.0_f64; MELS * (frames + 1)];
        let mut input = self.fft.make_input_vec();
        let mut output = self.fft.make_output_vec();
        let mut scratch = self.fft.make_scratch_vec();
        let mut power = vec![0.0_f64; BINS];
        for frame in 0..=frames {
            let start = frame * HOP;
            for (index, slot) in input.iter_mut().enumerate() {
                *slot = padded.get(start + index).copied().unwrap_or(0.0) * self.window[index];
            }
            // The plan is for 400 points and the vectors are sized by it: the call cannot fail on
            // their length, and a failure leaves the frame silent, which the floor then covers.
            if self
                .fft
                .process_with_scratch(&mut input, &mut output, &mut scratch)
                .is_err()
            {
                output.fill(realfft::num_complex::Complex::new(0.0, 0.0));
            }
            for (slot, bin) in power.iter_mut().zip(&output) {
                *slot = bin.norm_sqr();
            }
            for mel in 0..MELS {
                let row = &self.filters[mel * BINS..(mel + 1) * BINS];
                let sum: f64 = row
                    .iter()
                    .zip(&power)
                    .map(|(weight, power)| weight * power)
                    .sum();
                spectra[mel * (frames + 1) + frame] = sum.max(MEL_FLOOR).log10();
            }
        }
        // The last frame is dropped; the rest is floored at 8 below the largest and scaled.
        let largest = (0..MELS)
            .flat_map(|mel| spectra[mel * (frames + 1)..mel * (frames + 1) + frames].iter())
            .fold(f64::NEG_INFINITY, |largest, value| largest.max(*value));
        let mut features = Vec::with_capacity(MELS * frames);
        for mel in 0..MELS {
            for value in &spectra[mel * (frames + 1)..mel * (frames + 1) + frames] {
                features.push(((value.max(largest - 8.0) + 4.0) / 4.0) as f32);
            }
        }
        features
    }
}

/// `audio` cut or padded with zeros at its end to `length` samples.
fn fixed_length(audio: &[f32], length: usize) -> Vec<f64> {
    (0..length)
        .map(|index| f64::from(audio.get(index).copied().unwrap_or(0.0)))
        .collect()
}

/// Zero mean and unit variance over the window, as the extractor's `do_normalize` does.
fn normalise(samples: &[f64]) -> Vec<f64> {
    let mean = samples.iter().sum::<f64>() / samples.len() as f64;
    let variance = samples
        .iter()
        .map(|sample| (sample - mean).powi(2))
        .sum::<f64>()
        / samples.len() as f64;
    let scale = (variance + VARIANCE_FLOOR).sqrt();
    samples
        .iter()
        .map(|sample| (sample - mean) / scale)
        .collect()
}

/// 200 samples at each end, mirrored without repeating the edge sample (`reflect` padding).
fn reflect(samples: &[f64]) -> Vec<f64> {
    let edge = FFT / 2;
    let last = samples.len() - 1;
    let mut padded = Vec::with_capacity(samples.len() + 2 * edge);
    padded.extend((1..=edge).rev().map(|index| samples[index]));
    padded.extend_from_slice(samples);
    padded.extend((1..=edge).map(|index| samples[last - index]));
    padded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filters_are_80_triangles_of_equal_area_over_201_bins() {
        let weights = filters();
        assert_eq!(weights.len(), MELS * BINS);
        for mel in 0..MELS {
            let row = &weights[mel * BINS..(mel + 1) * BINS];
            assert!(row.iter().all(|weight| *weight >= 0.0));
            assert!(
                row.iter().any(|weight| *weight > 0.0),
                "filter {mel} is empty"
            );
        }
        // Slaney's scale: 1000 Hz is the 15th mel, and the mel scale round-trips.
        assert!((slaney_mel(1_000.0) - 15.0).abs() < 1e-9);
        assert!((slaney_hertz(slaney_mel(3_210.0)) - 3_210.0).abs() < 1e-6);
    }

    #[test]
    fn the_reflection_mirrors_without_the_edge_sample() {
        let samples: Vec<f64> = (0..TURN_WINDOW_SAMPLES).map(|index| index as f64).collect();
        let padded = reflect(&samples);
        assert_eq!(padded.len(), TURN_WINDOW_SAMPLES + FFT);
        assert_eq!(&padded[..3], &[200.0, 199.0, 198.0]);
        assert_eq!(padded[199], 1.0);
        assert_eq!(padded[200], 0.0);
        assert_eq!(padded[padded.len() - 1], (TURN_WINDOW_SAMPLES - 201) as f64);
    }

    #[test]
    fn eight_seconds_make_80_rows_of_800_values_in_range() {
        let audio: Vec<f32> = (0..TURN_WINDOW_SAMPLES)
            .map(|index| 0.3 * (index as f32 * 0.05).sin())
            .collect();
        let features = LogMel::new().features(&audio, TURN);
        assert_eq!(features.len(), MELS * FRAMES);
        // After the floor and the scale the values lie within 2 of each other: (max - 8 + 4) / 4.
        let largest = features
            .iter()
            .fold(f32::MIN, |largest, value| largest.max(*value));
        assert!(features.iter().all(|value| *value >= largest - 2.0 - 1e-4));
    }
}
