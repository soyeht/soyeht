//! The streams whose answer is still in the queue. The answer waits there for its commits, and the
//! frames of the stream, which wait for none, may not pass it: a client drops the bytes of a stream
//! it was not told of.

use super::Packet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::AtomicBool};

#[derive(Clone, Default)]
pub(super) struct Unanswered(Arc<Mutex<Vec<Arc<AtomicBool>>>>);

impl Unanswered {
    fn streams(&self) -> MutexGuard<'_, Vec<Arc<AtomicBool>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn add(&self, stream: &Arc<AtomicBool>) {
        self.streams().push(Arc::clone(stream));
    }

    /// The answer of `stream` left the queue.
    pub(super) fn remove(&self, stream: &Arc<AtomicBool>) {
        self.streams().retain(|other| !Arc::ptr_eq(other, stream));
    }

    /// Whether `packet` is a frame that waits for the answer of its stream.
    pub(super) fn holds(&self, packet: &Packet) -> bool {
        self.streams().iter().any(|stream| packet.is_of(stream))
    }
}
