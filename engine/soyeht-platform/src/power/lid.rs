//! The lid action of Windows' power plan, set to "do nothing" while the computer is kept awake
//! and put back after.
//!
//! The action is a setting of the plan, one value for mains power (AC) and one for the battery
//! (DC). The rule that makes it safe to touch:
//!
//! - only a value that is changed is recorded, and only a value the engine changed is put back:
//!   when a side already does nothing, it is neither written nor restored;
//! - the record is written, and made durable, **before** the plan is changed, so an engine that
//!   ends at any point leaves what it needs to put things back;
//! - what is put back is put back only while it still says what the engine set: a plan the
//!   person edited meanwhile is left as they made it;
//! - the record is read again, and acted on, when the engine starts (`recover`), so a crash or a
//!   power cut does not leave the lid doing nothing for good;
//! - the record is removed only when every side it names was written back, reads a value the
//!   person chose (anything but "do nothing") or belongs to a plan that is gone: a plan that
//!   could not be read or written leaves the record for the next try, and nothing is covered over
//!   a record that is still there.
//!
//! What it does not cover: a plan the person switches to during the hold keeps its own lid action
//! (the hold covers the plan that was in use when it was taken), and a person who deliberately
//! sets "do nothing" on a covered side during the hold gets the old value back at the end, since
//! the plan cannot say who wrote a "do nothing".
//!
//! This file has no system call: [`Plan`] is the plan, which Windows implements with `powrprof`
//! and the tests with a table.

use crate::fs::{self, WriteMode};
use std::path::{Path, PathBuf};

/// The lid action's value for "do nothing".
pub(super) const DO_NOTHING: u32 = 0;
/// What the record is called in the engine's data directory.
const RECORD: &str = "power-lid-record";
/// The first line of a record.
const MAGIC: &str = "soyeht-power-lid 1";

/// Which of the plan's two values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    /// On mains power.
    Ac,
    /// On the battery.
    Dc,
}

/// What reading the lid action of a plan gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reading {
    Value(u32),
    /// The plan, or its lid action, is not there: a plan the person deleted.
    NotFound,
    /// The system would not say.
    Failed,
}

/// The power plan, as far as the lid action goes.
pub(super) trait Plan {
    /// The plan in use, by name (a GUID in braces).
    fn active(&mut self) -> Option<String>;
    /// The value of the lid action of `scheme`.
    fn read(&mut self, scheme: &str, side: Side) -> Reading;
    /// Sets the value of the lid action of `scheme`.
    fn write(&mut self, scheme: &str, side: Side, value: u32) -> bool;
    /// Makes the system use the values of `scheme` as they are now.
    fn apply(&mut self, scheme: &str);
}

/// What the engine changed, and what it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Record {
    scheme: String,
    ac: Option<u32>,
    dc: Option<u32>,
}

impl Record {
    fn text(&self) -> String {
        let value = |side: &str, value: Option<u32>| {
            value.map_or(String::new(), |value| format!("{side}={value}\n"))
        };
        format!(
            "{MAGIC}\nscheme={}\n{}{}",
            self.scheme,
            value("ac", self.ac),
            value("dc", self.dc)
        )
    }

    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()? != MAGIC {
            return None;
        }
        let mut record = Self {
            scheme: String::new(),
            ac: None,
            dc: None,
        };
        for line in lines {
            let (name, value) = line.split_once('=')?;
            match name {
                "scheme" => record.scheme = value.to_owned(),
                "ac" => record.ac = Some(value.parse().ok()?),
                "dc" => record.dc = Some(value.parse().ok()?),
                _ => return None,
            }
        }
        (!record.scheme.is_empty()).then_some(record)
    }
}

/// The parts of a GUID, in the order of the system's structure.
pub(super) type Guid = (u32, u16, u16, [u8; 8]);

/// `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`.
pub(super) fn format_guid((first, second, third, rest): Guid) -> String {
    format!(
        "{{{first:08x}-{second:04x}-{third:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
        rest[0], rest[1], rest[2], rest[3], rest[4], rest[5], rest[6], rest[7]
    )
}

/// The parts of a GUID written as [`format_guid`] writes it.
pub(super) fn parse_guid(text: &str) -> Option<Guid> {
    let digits = text.strip_prefix('{')?.strip_suffix('}')?;
    let groups: Vec<&str> = digits.split('-').collect();
    let [first, second, third, fourth, fifth] = groups.as_slice() else {
        return None;
    };
    if [
        first.len(),
        second.len(),
        third.len(),
        fourth.len(),
        fifth.len(),
    ] != [8, 4, 4, 4, 12]
        || !digits
            .bytes()
            .all(|byte| byte == b'-' || byte.is_ascii_hexdigit())
    {
        return None;
    }
    let tail = format!("{fourth}{fifth}");
    let mut rest = [0u8; 8];
    for (index, byte) in rest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&tail[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some((
        u32::from_str_radix(first, 16).ok()?,
        u16::from_str_radix(second, 16).ok()?,
        u16::from_str_radix(third, 16).ok()?,
        rest,
    ))
}

/// Where the record lives.
#[derive(Debug, Clone)]
pub(super) struct Store {
    path: PathBuf,
}

impl Store {
    pub(super) fn in_directory(home: &Path) -> Self {
        Self {
            path: home.join(RECORD),
        }
    }

    fn load(&self) -> Option<Record> {
        // ignored: no file, or one that is not a record, is nothing to put back
        let text = std::fs::read_to_string(&self.path).ok()?;
        Record::parse(&text)
    }

    fn save(&self, record: &Record) -> std::io::Result<()> {
        fs::write_atomic(&self.path, record.text().as_bytes(), WriteMode::OwnerOnly)
    }

    fn clear(&self) {
        if let Err(error) = std::fs::remove_file(&self.path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            crate::log::failure("platform.power_lid_record_remove_failed", &error);
        }
    }
}

/// Sets the lid action to "do nothing" on the sides that are not, after recording them. Returns
/// whether closing the lid does nothing now, on both sides.
pub(super) fn cover(plan: &mut dyn Plan, store: &Store) -> bool {
    // A record that is still here is a run that did not put things back: do that first, and
    // leave the plan alone when it cannot be done (what is covered now would be lost).
    put_back(plan, store);
    if store.load().is_some() {
        return false;
    }
    let Some(scheme) = plan.active() else {
        return false;
    };
    let (Reading::Value(ac), Reading::Value(dc)) =
        (plan.read(&scheme, Side::Ac), plan.read(&scheme, Side::Dc))
    else {
        return false;
    };
    let record = Record {
        scheme: scheme.clone(),
        ac: (ac != DO_NOTHING).then_some(ac),
        dc: (dc != DO_NOTHING).then_some(dc),
    };
    if record.ac.is_none() && record.dc.is_none() {
        return true;
    }
    if let Err(error) = store.save(&record) {
        // Nothing is changed that cannot be put back.
        crate::log::failure("platform.power_lid_record_failed", &error);
        return false;
    }
    let wrote = |plan: &mut dyn Plan, side, before: Option<u32>| {
        before.is_none() || plan.write(&scheme, side, DO_NOTHING)
    };
    let covered = wrote(plan, Side::Ac, record.ac) & wrote(plan, Side::Dc, record.dc);
    plan.apply(&scheme);
    if !covered {
        put_back(plan, store);
    }
    covered
}

/// Puts back what a record says was changed, and removes the record once every side it names is
/// settled: written back, or holding a value the person chose since. A side that could not be
/// read or written keeps the record, for the next try.
pub(super) fn put_back(plan: &mut dyn Plan, store: &Store) {
    let Some(record) = store.load() else {
        return;
    };
    let mut touched = false;
    let mut settled = true;
    for (side, before) in [(Side::Ac, record.ac), (Side::Dc, record.dc)] {
        let Some(before) = before else {
            continue;
        };
        match plan.read(&record.scheme, side) {
            Reading::Value(DO_NOTHING) => {
                if plan.write(&record.scheme, side, before) {
                    touched = true;
                } else {
                    settled = false;
                }
            }
            // The person's own value, or what an earlier try wrote back.
            Reading::Value(_) => (),
            // A plan that is gone has nothing to put back, and must not block covering for ever.
            Reading::NotFound => (),
            Reading::Failed => settled = false,
        }
    }
    if touched && plan.active().as_deref() == Some(record.scheme.as_str()) {
        plan.apply(&record.scheme);
    }
    if settled {
        store.clear();
    } else {
        crate::log::event("platform.power_lid_not_put_back", &[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::scratch_dir;
    use std::collections::BTreeMap;

    /// A plan that is a table.
    struct Table {
        active: &'static str,
        values: BTreeMap<(&'static str, bool), u32>,
        applied: Vec<String>,
        refuse_writes: bool,
        /// The system will not say what the plan holds.
        unreadable: bool,
    }

    const ONE: &str = "{one}";

    fn table(ac: u32, dc: u32) -> Table {
        Table {
            active: ONE,
            values: BTreeMap::from([((ONE, true), ac), ((ONE, false), dc)]),
            applied: Vec::new(),
            refuse_writes: false,
            unreadable: false,
        }
    }

    impl Plan for Table {
        fn active(&mut self) -> Option<String> {
            Some(self.active.to_owned())
        }

        fn read(&mut self, scheme: &str, side: Side) -> Reading {
            if self.unreadable {
                return Reading::Failed;
            }
            let scheme = if scheme == ONE {
                ONE
            } else {
                return Reading::NotFound;
            };
            self.values
                .get(&(scheme, side == Side::Ac))
                .map_or(Reading::NotFound, |value| Reading::Value(*value))
        }

        fn write(&mut self, scheme: &str, side: Side, value: u32) -> bool {
            if self.refuse_writes || scheme != ONE {
                return false;
            }
            self.values.insert((ONE, side == Side::Ac), value);
            true
        }

        fn apply(&mut self, scheme: &str) {
            self.applied.push(scheme.to_owned());
        }
    }

    fn values(plan: &Table) -> (u32, u32) {
        (plan.values[&(ONE, true)], plan.values[&(ONE, false)])
    }

    fn store(name: &str) -> Store {
        Store::in_directory(&scratch_dir(name))
    }

    #[test]
    fn the_lid_does_nothing_while_covered_and_what_it_was_comes_back() {
        let mut plan = table(1, 2);
        let store = store("lid-cover");
        assert!(cover(&mut plan, &store));
        assert_eq!(values(&plan), (0, 0));
        assert!(
            store.load().is_some(),
            "the record is there while it is covered"
        );
        put_back(&mut plan, &store);
        assert_eq!(values(&plan), (1, 2));
        assert!(store.load().is_none());
        assert!(plan.applied.len() >= 2, "the system is told each time");
    }

    #[test]
    fn a_side_that_already_does_nothing_is_neither_written_nor_restored() {
        let mut plan = table(0, 1);
        let store = store("lid-one-side");
        assert!(cover(&mut plan, &store));
        assert_eq!(store.load().unwrap().ac, None);
        // The person changes the mains side to sleep meanwhile; the engine does not touch it.
        plan.values.insert((ONE, true), 1);
        put_back(&mut plan, &store);
        assert_eq!(values(&plan), (1, 1));
    }

    #[test]
    fn a_plan_that_does_nothing_on_both_sides_is_left_alone_and_leaves_no_record() {
        let mut plan = table(0, 0);
        let store = store("lid-nothing");
        assert!(cover(&mut plan, &store));
        assert!(store.load().is_none());
        assert!(plan.applied.is_empty());
        put_back(&mut plan, &store);
        assert_eq!(values(&plan), (0, 0));
    }

    #[test]
    fn a_value_the_person_changed_while_covered_is_not_overwritten() {
        let mut plan = table(1, 1);
        let store = store("lid-edited");
        assert!(cover(&mut plan, &store));
        plan.values.insert((ONE, false), 3);
        put_back(&mut plan, &store);
        assert_eq!(values(&plan), (1, 3));
    }

    #[test]
    fn a_crash_is_put_right_at_the_next_cover_or_recovery() {
        let store = store("lid-crash");
        let mut crashed = table(2, 1);
        assert!(cover(&mut crashed, &store));
        // The engine ended with the lid covered; a new run starts with the same plan.
        let mut plan = crashed;
        put_back(&mut plan, &store);
        assert_eq!(values(&plan), (2, 1));
        assert!(store.load().is_none());
        // Recovering with nothing to recover is a no-op.
        put_back(&mut plan, &store);
        assert_eq!(values(&plan), (2, 1));
    }

    #[test]
    fn a_record_stays_until_every_side_is_written_back_or_chosen_by_the_person() {
        let store = store("lid-kept");
        let mut plan = table(1, 2);
        assert!(cover(&mut plan, &store));

        // The plan refuses the write: the record stays and the plan is not covered over it.
        plan.refuse_writes = true;
        put_back(&mut plan, &store);
        assert!(store.load().is_some());
        assert_eq!(values(&plan), (0, 0));
        assert!(!cover(&mut plan, &store));
        assert_eq!(
            store.load().map(|record| (record.ac, record.dc)),
            Some((Some(1), Some(2)))
        );

        // The plan cannot be read: the same.
        plan.refuse_writes = false;
        plan.unreadable = true;
        put_back(&mut plan, &store);
        assert!(store.load().is_some());
        plan.unreadable = false;

        // One side is written back and the other is the person's now: nothing is left to do.
        plan.values.insert((ONE, false), 3);
        put_back(&mut plan, &store);
        assert_eq!(values(&plan), (1, 3));
        assert!(store.load().is_none());
    }

    #[test]
    fn a_plan_the_person_deleted_settles_the_record_and_does_not_block_covering() {
        let store = store("lid-deleted");
        let mut plan = table(1, 2);
        assert!(cover(&mut plan, &store));
        // The plan is gone; another is in use.
        plan.values.clear();
        put_back(&mut plan, &store);
        assert!(store.load().is_none(), "nothing is left to put back");

        plan.values.insert((ONE, true), 2);
        plan.values.insert((ONE, false), 2);
        assert!(
            cover(&mut plan, &store),
            "and the next cover is not refused"
        );
        assert_eq!(values(&plan), (0, 0));
    }

    #[test]
    fn a_plan_that_refuses_the_write_is_left_as_it_was_and_the_lid_is_not_covered() {
        let mut plan = table(1, 1);
        plan.refuse_writes = true;
        let store = store("lid-refused");
        assert!(!cover(&mut plan, &store));
        assert_eq!(values(&plan), (1, 1));
        assert!(store.load().is_none());
    }

    #[test]
    fn a_plan_without_the_setting_cannot_be_covered() {
        let mut plan = table(1, 1);
        plan.values.clear();
        assert!(!cover(&mut plan, &store("lid-absent")));
    }

    #[test]
    fn a_guid_reads_back_as_it_was_written() {
        let text = "{381b4222-f694-41f0-9685-ff5bb260df2e}";
        let guid = parse_guid(text).unwrap();
        assert_eq!(guid.0, 0x381b_4222);
        assert_eq!(guid.3, [0x96, 0x85, 0xff, 0x5b, 0xb2, 0x60, 0xdf, 0x2e]);
        assert_eq!(format_guid(guid), text);
        for other in [
            "",
            "{}",
            "381b4222-f694-41f0-9685-ff5bb260df2e",
            "{381b4222-f694-41f0-9685-ff5bb260df2}",
            "{381b4222-f694-41f0-9685-ff5bb260df2g}",
        ] {
            assert_eq!(parse_guid(other), None, "{other}");
        }
    }

    #[test]
    fn the_record_reads_back_and_a_foreign_file_is_not_one() {
        let record = Record {
            scheme: "{381b4222-f694-41f0-9685-ff5bb260df2e}".into(),
            ac: Some(1),
            dc: None,
        };
        assert_eq!(Record::parse(&record.text()), Some(record));
        for other in [
            "",
            "scheme=x\n",
            "soyeht-power-lid 1\nac=1\n",
            "soyeht-power-lid 1\nscheme=x\nac=sleep\n",
        ] {
            assert_eq!(Record::parse(other), None, "{other:?}");
        }
    }
}
