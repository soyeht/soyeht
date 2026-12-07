//! Sample-rate conversion for the voice loop: the microphone's rate down to the 16 kHz the models
//! read, and a voice's rate (24 kHz for most models) up or down to the loudspeaker's. A windowed-sinc
//! resampler that keeps its state from one buffer to the next, so a stream cut into any number of
//! buffers comes out as it would in one.

use std::f64::consts::PI;

/// Zero crossings of the kernel on each side of the sample it computes.
const ZEROS: f64 = 16.0;
/// Points of the kernel's table per zero crossing; between them it is interpolated.
const TABLE_PER_ZERO: usize = 500;
/// The cutoff, as a share of the lower of the two Nyquist frequencies: a little below it, so what
/// lies between the cutoff and the Nyquist (where the kernel has not yet fallen away) does not fold
/// back into the speech.
const CUTOFF: f64 = 0.94;

pub struct Resampler {
    /// Input samples that one output sample advances.
    step: f64,
    /// Half of the kernel's width, in input samples.
    reach: f64,
    /// The kernel at `z = cutoff * distance` from 0 to `ZEROS`, with its window and its gain.
    table: Vec<f32>,
    /// The input samples from `base` on that a later output may still read.
    buffer: Vec<f32>,
    /// The index in the whole input of `buffer[0]`.
    base: i64,
    /// The input time of the next output sample.
    next: f64,
}

impl Resampler {
    pub fn new(from_rate: u32, to_rate: u32) -> Self {
        let step = f64::from(from_rate.max(1)) / f64::from(to_rate.max(1));
        let cutoff = (1.0 / step).min(1.0) * CUTOFF;
        let points = TABLE_PER_ZERO * ZEROS as usize;
        let table = (0..=points)
            .map(|index| {
                let z = index as f64 / TABLE_PER_ZERO as f64;
                let sinc = if z == 0.0 {
                    1.0
                } else {
                    (PI * z).sin() / (PI * z)
                };
                let v = z / ZEROS;
                let window = 0.42 + 0.5 * (PI * v).cos() + 0.08 * (2.0 * PI * v).cos();
                (cutoff * sinc * window) as f32
            })
            .collect();
        Self {
            step,
            reach: ZEROS / cutoff,
            table,
            buffer: Vec::new(),
            base: 0,
            next: 0.0,
        }
    }

    fn kernel(&self, distance: f64, cutoff: f64) -> f32 {
        let at = distance.abs() * cutoff * TABLE_PER_ZERO as f64;
        let index = at as usize;
        match (self.table.get(index), self.table.get(index + 1)) {
            (Some(low), Some(high)) => low + (high - low) * (at - index as f64) as f32,
            _ => 0.0,
        }
    }

    /// The output samples that `input` completes: the same stream, at the new rate.
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        self.buffer.extend_from_slice(input);
        let cutoff = ZEROS / self.reach;
        let last = self.base + self.buffer.len() as i64;
        let mut out = Vec::new();
        // An output needs every input sample within `reach` of its time.
        while ((self.next + self.reach).floor() as i64) < last {
            let first = ((self.next - self.reach).ceil() as i64).max(self.base);
            let end = (self.next + self.reach).floor() as i64;
            let mut sum = 0.0_f32;
            for index in first..=end {
                let Some(sample) = usize::try_from(index - self.base)
                    .ok()
                    .and_then(|at| self.buffer.get(at))
                else {
                    continue;
                };
                sum += sample * self.kernel(self.next - index as f64, cutoff);
            }
            out.push(sum);
            self.next += self.step;
        }
        // What no later output reads is let go.
        let keep_from = ((self.next - self.reach).ceil() as i64).max(self.base);
        let drop = usize::try_from(keep_from - self.base)
            .unwrap_or(0)
            .min(self.buffer.len());
        self.buffer.drain(..drop);
        self.base += drop as i64;
        out
    }

    /// The end of a stream: the outputs that the last samples hold, which `process` waits for more
    /// input to complete (the stream is taken to be silent after its end).
    pub fn finish(&mut self) -> Vec<f32> {
        let tail = vec![0.0; self.reach.ceil() as usize + 2];
        self.process(&tail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hertz: f64, seconds: f64) -> Vec<f32> {
        (0..(f64::from(rate) * seconds) as usize)
            .map(|index| (2.0 * PI * hertz * index as f64 / f64::from(rate)).sin() as f32)
            .collect()
    }

    fn peak(samples: &[f32]) -> f32 {
        // The ends hold the kernel's edge; the middle holds the tone.
        let middle = &samples[samples.len() / 4..samples.len() * 3 / 4];
        middle
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
    }

    #[test]
    fn a_tone_below_the_new_nyquist_keeps_its_level_and_its_length_follows_the_rates() {
        let mut resampler = Resampler::new(48_000, 16_000);
        let out = resampler.process(&tone(48_000, 1_000.0, 1.0));
        assert!((out.len() as i64 - 16_000).abs() <= 40, "{}", out.len());
        assert!((peak(&out) - 1.0).abs() < 0.02, "{}", peak(&out));
    }

    #[test]
    fn a_tone_above_the_new_nyquist_is_all_but_gone() {
        let mut resampler = Resampler::new(48_000, 16_000);
        let out = resampler.process(&tone(48_000, 12_000.0, 1.0));
        assert!(peak(&out) < 0.01, "{}", peak(&out));
    }

    #[test]
    fn a_rate_that_is_not_a_multiple_is_converted_too() {
        let mut resampler = Resampler::new(44_100, 16_000);
        let out = resampler.process(&tone(44_100, 440.0, 1.0));
        assert!((out.len() as i64 - 16_000).abs() <= 40, "{}", out.len());
        assert!((peak(&out) - 1.0).abs() < 0.02);
    }

    #[test]
    fn a_voice_goes_up_to_the_loudspeakers_rate_with_its_level_and_duration() {
        let mut resampler = Resampler::new(24_000, 48_000);
        let mut out = resampler.process(&tone(24_000, 500.0, 1.0));
        out.extend(resampler.finish());
        assert!((out.len() as i64 - 48_000).abs() <= 80, "{}", out.len());
        assert!((peak(&out) - 1.0).abs() < 0.02);
    }

    #[test]
    fn a_constant_keeps_its_value() {
        let mut resampler = Resampler::new(48_000, 16_000);
        let out = resampler.process(&vec![0.5; 9_600]);
        let middle = &out[out.len() / 4..out.len() * 3 / 4];
        assert!(middle.iter().all(|sample| (sample - 0.5).abs() < 0.005));
    }

    #[test]
    fn the_way_a_stream_is_cut_into_buffers_does_not_change_it() {
        let input = tone(48_000, 700.0, 0.5);
        let mut whole = Resampler::new(48_000, 16_000);
        let all = whole.process(&input);
        let mut cut = Resampler::new(48_000, 16_000);
        let mut parts = Vec::new();
        for piece in input.chunks(333) {
            parts.extend(cut.process(piece));
        }
        assert_eq!(all, parts);
    }

    #[test]
    fn an_empty_buffer_gives_nothing_and_a_stream_with_no_samples_finishes_empty() {
        let mut resampler = Resampler::new(48_000, 16_000);
        assert!(resampler.process(&[]).is_empty());
        assert!(resampler.finish().len() <= 2);
    }
}
