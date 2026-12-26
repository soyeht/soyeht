//! What the loudspeaker's callback plays: one sentence at a time, at the device's rate, and where
//! in it the callback is.

use soyeht_voice::{AudioError, PlaybackDone};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

struct Playing {
    samples: Vec<f32>,
    done: Option<PlaybackDone>,
}

/// The sentence being played, shared by the loop (which loads and cuts it) and the audio thread
/// (which plays it).
#[derive(Default)]
pub(crate) struct Player {
    playing: Mutex<Option<Playing>>,
    /// The device's frames played of the sentence.
    cursor: AtomicUsize,
    rate: AtomicU32,
    /// The device's stream ended under the player: no sentence is heard from it any more.
    failed: AtomicBool,
}

impl Player {
    /// The device runs at `rate` frames a second from now on.
    pub(crate) fn set_rate(&self, rate: u32) {
        self.rate.store(rate, Ordering::Relaxed);
    }

    /// The device's frames a second.
    pub(crate) fn rate(&self) -> u32 {
        self.rate.load(Ordering::Relaxed)
    }

    /// Plays `samples` (mono, at the device's rate) and says `done` at its end. A sentence that
    /// was still playing is cut: its `done` is dropped unsaid.
    pub(crate) fn load(&self, samples: Vec<f32>, done: PlaybackDone) {
        let mut playing = self.playing.lock().unwrap_or_else(|held| held.into_inner());
        self.cursor.store(0, Ordering::Relaxed);
        *playing = Some(Playing {
            samples,
            done: Some(done),
        });
    }

    /// Cuts the sentence: nothing is said of it.
    pub(crate) fn clear(&self) {
        let mut playing = self.playing.lock().unwrap_or_else(|held| held.into_inner());
        *playing = None;
        self.cursor.store(0, Ordering::Relaxed);
    }

    /// Whether the stream ended since the last call, which a loudspeaker answers by opening a new
    /// one: a sentence given to a dead stream would never be said.
    pub(crate) fn take_failed(&self) -> bool {
        self.failed.swap(false, Ordering::Relaxed)
    }

    /// The device failed under the sentence: it says so, and is played no more.
    pub(crate) fn fail(&self, error: AudioError) {
        self.failed.store(true, Ordering::Relaxed);
        let done = {
            let mut playing = self.playing.lock().unwrap_or_else(|held| held.into_inner());
            playing.take().and_then(|mut current| current.done.take())
        };
        if let Some(done) = done {
            done.finish(Err(error));
        }
    }

    /// Seconds of the sentence that have been played.
    pub(crate) fn position(&self) -> f64 {
        match self.rate() {
            0 => 0.0,
            rate => self.cursor.load(Ordering::Relaxed) as f64 / f64::from(rate),
        }
    }

    /// The next `out.len()` mono samples of the sentence, then silence. When the sentence has
    /// been played to its end, it says so.
    pub(crate) fn fill(&self, out: &mut [f32]) {
        out.fill(0.0);
        // The loop may be loading a sentence this moment: this buffer is silence, and the next one
        // is not, rather than the audio thread waiting.
        let Ok(mut playing) = self.playing.try_lock() else {
            return;
        };
        let Some(current) = playing.as_mut() else {
            return;
        };
        // A sentence that has been said stays here until the next one replaces it: it is freed on
        // the loop's thread, never on the audio thread.
        if current.done.is_none() {
            return;
        }
        let at = self.cursor.load(Ordering::Relaxed);
        let rest = current.samples.get(at..).unwrap_or_default();
        let count = rest.len().min(out.len());
        out[..count].copy_from_slice(&rest[..count]);
        self.cursor.store(at + count, Ordering::Relaxed);
        if count < out.len() || at + count >= current.samples.len() {
            let done = current.done.take();
            drop(playing);
            if let Some(done) = done {
                done.finish(Ok(()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    fn flag() -> (PlaybackDone, Arc<AtomicBool>) {
        let said = Arc::new(AtomicBool::new(false));
        let inner = said.clone();
        let done = PlaybackDone::new(move |result| {
            assert!(result.is_ok());
            inner.store(true, Ordering::Relaxed);
        });
        (done, said)
    }

    #[test]
    fn a_sentence_is_played_in_order_then_silence_and_says_when_it_ends() {
        let player = Player::default();
        player.set_rate(100);
        let (done, said) = flag();
        player.load(vec![0.1, 0.2, 0.3, 0.4, 0.5], done);
        let mut out = [9.0; 3];
        player.fill(&mut out);
        assert_eq!(out, [0.1, 0.2, 0.3]);
        assert!((player.position() - 0.03).abs() < 1e-9);
        assert!(!said.load(Ordering::Relaxed));
        player.fill(&mut out);
        assert_eq!(out, [0.4, 0.5, 0.0]);
        assert!(said.load(Ordering::Relaxed));
        player.fill(&mut out);
        assert_eq!(out, [0.0; 3]);
    }

    #[test]
    fn a_sentence_that_ends_on_a_buffer_boundary_says_so_at_once() {
        let player = Player::default();
        let (done, said) = flag();
        player.load(vec![0.1, 0.2], done);
        player.fill(&mut [0.0; 2]);
        assert!(said.load(Ordering::Relaxed));
    }

    #[test]
    fn a_device_that_fails_under_a_sentence_says_so_once() {
        let player = Player::default();
        let (said, seen) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let (inner, saw) = (said.clone(), seen.clone());
        player.load(
            vec![0.1; 10],
            PlaybackDone::new(move |result| {
                saw.store(result == Err(AudioError::Stream), Ordering::Relaxed);
                inner.store(true, Ordering::Relaxed);
            }),
        );
        player.fail(AudioError::Stream);
        assert!(said.load(Ordering::Relaxed) && seen.load(Ordering::Relaxed));
        player.fail(AudioError::Stream);
    }

    #[test]
    fn a_stream_that_ended_is_reported_once_so_the_speaker_opens_a_new_one() {
        let player = Player::default();
        assert!(!player.take_failed());
        // The device went away while nothing was playing.
        player.fail(AudioError::Stream);
        assert!(player.take_failed());
        assert!(!player.take_failed());
    }

    #[test]
    fn a_sentence_that_is_cut_says_nothing() {
        let player = Player::default();
        player.set_rate(10);
        let (done, said) = flag();
        player.load(vec![0.1; 100], done);
        player.fill(&mut [0.0; 5]);
        player.clear();
        assert_eq!(player.position(), 0.0);
        player.fill(&mut [0.0; 5]);
        assert!(!said.load(Ordering::Relaxed));
    }

    #[test]
    fn a_new_sentence_starts_from_its_beginning_and_drops_the_one_it_replaces() {
        let player = Player::default();
        let (first, first_said) = flag();
        let (second, second_said) = flag();
        player.load(vec![0.1; 10], first);
        player.fill(&mut [0.0; 4]);
        player.load(vec![0.7, 0.8], second);
        let mut out = [0.0; 2];
        player.fill(&mut out);
        assert_eq!(out, [0.7, 0.8]);
        assert!(second_said.load(Ordering::Relaxed) && !first_said.load(Ordering::Relaxed));
    }
}
