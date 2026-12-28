//! What the microphone's callback does with a buffer: mix the channels down to one and bring the
//! rate to the models' 16 kHz.

use crate::resample::Resampler;
use cpal::{FromSample, Sample};
use soyeht_voice::SAMPLE_RATE;

/// Above 16-bit dither and quiet idle ADC noise (-80 dBFS), below any live microphone, so an open
/// unused input does not dilute speech while a live channel latches once and stays counted.
const SOUND_FLOOR: f32 = 1e-4;

/// The microphone's buffers, as mono samples at 16 kHz.
pub(crate) struct Capture {
    channels: usize,
    /// Pre-allocated per-channel latch so the audio callback never allocates or locks.
    active: Vec<bool>,
    active_count: usize,
    /// None when the device already runs at 16 kHz.
    resampler: Option<Resampler>,
    mono: Vec<f32>,
}

impl Capture {
    pub(crate) fn new(channels: u16, rate: u32) -> Self {
        let target = SAMPLE_RATE as u32;
        let channels = usize::from(channels.max(1));
        Self {
            channels,
            active: vec![false; channels],
            active_count: 0,
            resampler: (rate != target).then(|| Resampler::new(rate, target)),
            mono: Vec::new(),
        }
    }

    /// The 16 kHz samples that one buffer of interleaved frames completes.
    pub(crate) fn push<T>(&mut self, interleaved: &[T]) -> Vec<f32>
    where
        T: Sample + Copy,
        f32: FromSample<T>,
    {
        self.mono.clear();
        if self.channels == 1 {
            self.mono
                .extend(interleaved.iter().map(|sample| sample.to_sample::<f32>()));
        } else {
            for frame in interleaved.chunks_exact(self.channels) {
                let mut sum = 0.0_f32;
                for (active, sample) in self.active.iter_mut().zip(frame) {
                    let value = sample.to_sample::<f32>();
                    if !*active && value.abs() >= SOUND_FLOOR {
                        *active = true;
                        self.active_count += 1;
                    }
                    if *active {
                        sum += value;
                    }
                }
                self.mono.push(if self.active_count == 0 {
                    0.0
                } else {
                    sum / self.active_count as f32
                });
            }
        }
        match self.resampler.as_mut() {
            Some(resampler) => resampler.process(&self.mono),
            None => self.mono.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_channels_are_their_mean_and_a_16_khz_device_is_not_resampled() {
        let mut capture = Capture::new(2, 16_000);
        assert_eq!(
            capture.push(&[0.5_f32, 0.1, -0.5, -0.1, 0.2, 0.2]),
            [0.3, -0.3, 0.2]
        );
    }

    #[test]
    fn integer_samples_are_scaled_to_the_range_of_the_models() {
        let mut capture = Capture::new(1, 16_000);
        let out = capture.push(&[i16::MAX, i16::MIN, 0]);
        assert!((out[0] - 1.0).abs() < 1e-3 && (out[1] + 1.0).abs() < 1e-3 && out[2] == 0.0);
        let unsigned = capture.push(&[u16::MAX / 2 + 1, 0_u16]);
        assert!(unsigned[0].abs() < 1e-3 && (unsigned[1] + 1.0).abs() < 1e-3);
    }

    #[test]
    fn twenty_four_bit_samples_scale_into_the_models_range() {
        let mut capture = Capture::new(1, 16_000);
        let samples = [
            cpal::I24::from_sample(0.5_f32),
            cpal::I24::from_sample(-0.5_f32),
            cpal::I24::EQUILIBRIUM,
        ];
        let out = capture.push(&samples);
        assert!(out.iter().all(|sample| (-1.0..=1.0).contains(sample)));
        assert!((out[0] - 0.5).abs() < 1e-3 && (out[1] + 0.5).abs() < 1e-3 && out[2] == 0.0);
    }

    #[test]
    fn a_buffer_that_ends_in_half_a_frame_drops_the_half() {
        let mut capture = Capture::new(2, 16_000);
        assert_eq!(capture.push(&[0.2_f32, 0.4, 0.9]), [0.3]);
    }

    #[test]
    fn a_48_khz_microphone_comes_out_at_a_third_of_the_samples() {
        let mut capture = Capture::new(1, 48_000);
        let mut count = 0;
        for _ in 0..100 {
            count += capture.push(&[0.1_f32; 480]).len();
        }
        assert!((count as i64 - 16_000).abs() < 60, "{count}");
    }

    #[test]
    fn multi_channel_capture_averages_only_channels_that_carried_sound() {
        let mut six = Capture::new(6, 16_000);
        assert_eq!(six.push(&[0.0, 0.0, 0.6, 0.0, 0.0, 0.0]), [0.6]);
        // Tiny idle noise on another channel stays ignored; a second live channel latches and stays.
        assert_eq!(six.push(&[1e-6, 0.0, 0.4, 0.0, 0.0, 0.0]), [0.4]);
        assert_eq!(six.push(&[0.2, 0.0, 0.6, 0.0, 0.0, 0.0]), [0.4]);
        assert_eq!(six.push(&[0.0, 0.0, 0.6, 0.0, 0.0, 0.0]), [0.3]);
        // Stereo with one digitally silent channel keeps the live channel's full level.
        let mut stereo = Capture::new(2, 16_000);
        assert_eq!(stereo.push(&[0.5, 0.0, -0.5, 0.0]), [0.5, -0.5]);
    }
}
