//! Closing processes: one or many at once. The registry is written once for all of them, under the
//! state lock; the processes are then ended and waited for with the lock released (ADR 0171).

use super::{Closing, Live, State, error, reach};
use crate::{
    Error, Result,
    child::{Child, FIRST_PAUSE, LAST_PAUSE, Reach},
    wire::{MAX_CLOSE_MANY, Response},
    wire_kind,
};
use soyeht_platform::log;
use std::{
    collections::BTreeSet,
    sync::{
        Arc, MutexGuard, Weak,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Instant,
};

/// Answers a `CloseMany`: refused when it names too many, else [`close_answer`].
pub(super) fn close_many_answer(state: MutexGuard<'_, State>, instance_ids: &[String]) -> Response {
    if instance_ids.len() > MAX_CLOSE_MANY {
        return error(wire_kind::INVALID_PARAMS, "too many processes to close");
    }
    close_answer(state, instance_ids)
}

/// Closes `instance_ids` and answers when every process is gone. The registry is written once
/// for all of them and the wait happens with the state released.
pub(super) fn close_answer(mut state: MutexGuard<'_, State>, instance_ids: &[String]) -> Response {
    let closing = mark_closed(&mut state, instance_ids);
    drop(state);
    end_all(closing).map_or_else(
        |e| error(wire_kind::OPERATION_FAILED, &e.to_string()),
        |()| Response::Ok,
    )
}

/// Drops the closed processes from the registry, writes it once (logging and continuing if the
/// disk is full so the processes still end), and takes them out of the live set. A process the
/// registry does not know, or that was closed already, is not an error: a close is idempotent. One
/// that another request is still ending is returned too, so this close waits for it as well and
/// does not answer before it is gone (a new engine's close, while the connection it replaced is
/// still closing). The processes come in a fixed order, which is the order their locks are taken
/// in, whatever the request.
fn mark_closed(state: &mut State, instance_ids: &[String]) -> Vec<Arc<Live>> {
    let asked: BTreeSet<&str> = instance_ids.iter().map(String::as_str).collect();
    let before = state.registry.instances.len();
    state
        .registry
        .instances
        .retain(|_, instance| !asked.contains(instance.instance_id.as_str()));
    if state.registry.instances.len() != before
        && let Err(failure) = state.registry.save(&state.directory)
    {
        // The next write of the registry will reflect the drop, and a restarted supervisor drops
        // every prior instance anyway; end the processes all the same.
        log::failure("ptyd.registry_write_failed", &failure);
    }
    let mut lives = Vec::with_capacity(asked.len());
    for instance_id in asked {
        if let Some(live) = state.live.remove(instance_id) {
            let closing = Closing {
                live: Arc::downgrade(&live),
                held: Arc::downgrade(&live.held),
            };
            state.closing.insert(instance_id.to_owned(), closing);
            lives.push(live);
        } else if let Some(closing) = state.closing.get(instance_id)
            && let Some(live) = closing.live.upgrade()
        {
            lives.push(live);
        }
    }
    // What nothing holds any more is over.
    state
        .closing
        .retain(|_, closing| closing.held.strong_count() > 0);
    lives
}

/// The closed processes whose descriptors are not all given back yet, without those that a start
/// has already waited for in vain ([`waited_out`]).
pub(super) fn still_held(state: &State) -> Vec<Weak<AtomicBool>> {
    let held = state.closing.values().map(|closing| closing.held.clone());
    held.filter(|held| {
        held.upgrade()
            .is_some_and(|waited_out| !waited_out.load(Ordering::Relaxed))
    })
    .collect()
}

/// Waits until one of the processes `held` names has given its descriptors back. False when none
/// did by `deadline`: a program the person detached from a closed terminal holds the terminal open
/// for as long as it runs. The caller holds no lock: the threads that give the descriptors back
/// take the state's.
pub(super) fn wait_for_a_release(held: &[Weak<AtomicBool>], deadline: Instant) -> bool {
    let mut pause = FIRST_PAUSE;
    while held.iter().all(|one| one.strong_count() > 0) {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(pause);
        pause = (pause * 2).min(LAST_PAUSE);
    }
    true
}

/// No start waits again for what is still held of `held`: whatever holds it for this long is no
/// thread about to let go, and each wait keeps the engine's other requests waiting too. Logged
/// here, so once for each process and not for each refused start.
pub(super) fn waited_out(held: &[Weak<AtomicBool>]) {
    let stuck = held.iter().filter_map(Weak::upgrade);
    let count = stuck
        .filter(|waited_out| !waited_out.swap(true, Ordering::Relaxed))
        .count();
    if count > 0 {
        log::event(
            "ptyd.closed_process_still_held",
            &[
                ("kind", wire_kind::TOO_MANY_OPEN_FILES),
                ("count", &count.to_string()),
            ],
        );
    }
}

/// Ends every process still running, together, and announces their exits. A poisoned lock is
/// recovered and its process ended: a panic elsewhere says nothing about the process. A process
/// that cannot be looked at (`try_wait` fails, which on Unix means it is not our child any more
/// and its pid may belong to another process) is never signalled; the failure is returned after
/// the others are ended.
fn end_all(lives: Vec<Arc<Live>>) -> Result<()> {
    let mut failure: Option<Error> = None;
    let mut guards: Vec<_> = lives
        .iter()
        .map(|live| {
            let guard = live.child.lock().unwrap_or_else(|poisoned| {
                log::event("ptyd.child_lock_poisoned", &[]);
                poisoned.into_inner()
            });
            (guard, live)
        })
        .collect();
    let mut running: Vec<(&mut Child, Reach)> = Vec::new();
    for (guard, live) in &mut guards {
        match guard.gone() {
            Ok(true) => {}
            Ok(false) => running.push((&mut **guard, reach(live))),
            Err(error) => {
                failure.get_or_insert(error.into());
            }
        }
    }
    Child::end_together(&mut running);
    drop(running);
    drop(guards);
    for live in &lives {
        live.mark_exited();
    }
    failure.map_or(Ok(()), Err)
}

/// Records the exit status of the process under `key`. True when it is worth writing the registry:
/// a closed process is not listed and a restart marks every process closed, so its status is
/// not worth a durable write of the whole registry under the state lock, which closing many
/// processes would repeat for each (ADR 0171).
pub(super) fn record_exit(state: &mut State, key: &str, instance_id: &str, code: i32) -> bool {
    state
        .registry
        .instances
        .get_mut(key)
        .filter(|instance| instance.instance_id == instance_id)
        .is_some_and(|instance| {
            instance.exit_code = Some(code);
            !instance.closed
        })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::server::test_rig::state_with_one_process;
    use std::{fs::File, time::Duration};

    #[test]
    fn a_second_close_gets_the_process_the_first_is_still_ending_and_nothing_after() {
        let (mut state, directory) = state_with_one_process(File::open("/dev/null").unwrap(), None);
        let ids = ["one".to_owned()];

        let first = mark_closed(&mut state, &ids);
        assert_eq!(first.len(), 1);
        assert!(state.registry.instances.is_empty());
        let second = mark_closed(&mut state, &ids);
        assert_eq!(second.len(), 1, "the process is still being ended");
        assert!(Arc::ptr_eq(&first[0], &second[0]));

        // The close that held it is over, and so is the process.
        end_all(first).unwrap();
        drop(second);
        assert!(mark_closed(&mut state, &ids).is_empty());
        assert!(state.closing.is_empty());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_closed_process_is_held_until_its_last_descriptor_is_closed() {
        let (mut state, directory) = state_with_one_process(File::open("/dev/null").unwrap(), None);
        assert!(still_held(&state).is_empty(), "nothing is being closed");
        let closing = mark_closed(&mut state, &["one".to_owned()]);
        // The thread that reads the output still has the process when the close is over.
        let reading = Arc::clone(&closing[0]);
        end_all(closing).unwrap();
        let held = still_held(&state);
        assert_eq!(held.len(), 1);
        assert!(
            !wait_for_a_release(&held, Instant::now()),
            "it is still held"
        );

        let (given_back, deadline) = (held.clone(), Instant::now() + Duration::from_secs(60));
        let waiting = thread::spawn(move || wait_for_a_release(&given_back, deadline));
        // One that outlived a whole wait is not waited for by the next start.
        waited_out(&held);
        assert!(still_held(&state).is_empty());
        assert_eq!(held[0].strong_count(), 1, "though it is still held");
        drop(reading);
        assert!(waiting.join().unwrap());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_exited_process_does_not_overwrite_a_newer_instance_under_the_same_key() {
        let (mut state, directory) = state_with_one_process(File::open("/dev/null").unwrap(), None);
        assert!(!record_exit(&mut state, "key", "previous", 9));
        assert_eq!(state.registry.instances["key"].exit_code, None);
        assert!(record_exit(&mut state, "key", "one", 7));
        assert_eq!(state.registry.instances["key"].exit_code, Some(7));
        end_all(mark_closed(&mut state, &["one".to_owned()])).unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }
}
