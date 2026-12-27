//! Reading on past a part of the recorded history that cannot be read.

use super::{Record, Screen};

/// Segments looked at in one read past damage, which is done under the Core lock.
const DAMAGE_PROBES: usize = 8;

impl Screen {
    /// What can be read after a read from `from` up to `to` failed, and where it begins: the record
    /// at `from` when another one is damaged, else the first segment after it that can be read.
    /// Nothing is read at the offset returned when that is where the disk ends, or when
    /// [`DAMAGE_PROBES`] segments could not be read: the next read goes on from there.
    pub fn read_after_damage(&self, from: u64, to: u64, maximum: usize) -> (u64, Vec<Record>) {
        let live_first = self.live.front().map(Record::from).unwrap_or(self.next);
        let disk_end = to.min(live_first);
        let mut at = from;
        for _ in 0..DAMAGE_PROBES {
            let end = self.log().and_then(|log| log.record_end(at));
            let Some(end) = end.filter(|_| at < disk_end) else {
                return (disk_end, Vec::new());
            };
            if let Ok(records) = self.read(at, end.min(disk_end), maximum) {
                return (at, records);
            }
            let next = self.log().and_then(|log| log.next_segment_offset(at));
            at = next.unwrap_or(disk_end);
        }
        (at.min(disk_end), Vec::new())
    }
}
