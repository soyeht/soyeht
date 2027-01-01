//! Step 4 of section 10.1: the parts the target lacks, read from the source and written to the
//! target, `partsInFlight` at a time, each one tried again as often as `partRetries` allows.

use super::{
    carrier::{Call, End},
    outcome::{Cause, Outcome, Pause, Report},
    steps::{Next, Run, Step, Undo},
    wait::{Halt, Persist, is_lost},
};
use crate::{Error, attachments::Upload};
use sha2::{Digest, Sha256};
use soyeht_protocol::{
    AttachmentRef, ErrorKind, MoveArtifactKind, MoveManifest, MoveMissing, MovePart,
    MovePartGetParams, MovePartPutParams, MovePhase, MoveReceiveResult, MoveState, Request,
    client_policy,
};
use std::{
    collections::VecDeque,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// A part is a piece of binary data: the engine reads its type from nothing else.
const PART_MIME: &str = "application/octet-stream";
/// A part that failed is asked for again after this.
const PART_PAUSE: Duration = Duration::from_millis(client_policy::MOVE_PART_PAUSE_MS);
/// A part that met a lost connection waits at least a reconnect delay before trying again.
const RECONNECT_PAUSE: Duration = Duration::from_millis(client_policy::RECONNECT_DELAY_MS);
/// How often the whole of an artifact is sent again after the target found it wrong.
const ARTIFACT_ROUNDS: u32 = 2;

/// Why the parts could not all be copied.
enum Failure {
    /// A part failed more often than `partRetries` allows.
    Exhausted,
    /// The person cancelled, or an engine failed the move.
    Halt(Halt),
}

struct Work<'r> {
    run: &'r Run,
    /// Which time the artifact is sent: a part sent again is a new request.
    round: u32,
    manifest: &'r MoveManifest,
    queue: Mutex<VecDeque<(MoveArtifactKind, u32)>>,
    failure: Mutex<Option<Failure>>,
    done: AtomicU64,
    total: u64,
    /// When the last count was reported, on the clock of `Time`.
    reported: Mutex<Option<u64>>,
}

impl Work<'_> {
    fn failed(&self) -> bool {
        self.failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }
}

impl Call<'_, '_> {
    /// Copies what the target lacks, then asks the target what it still lacks. An artifact the
    /// target found wrong is sent again once; a second failure cancels both ends.
    pub(super) fn copy(&self, run: &mut Run) -> Next {
        let Some(manifest) = run.manifest.clone() else {
            return Next::End(Outcome::Paused(Pause::CannotFinish));
        };
        let mut missing = std::mem::take(&mut run.missing);
        for round in 0..ARTIFACT_ROUNDS {
            if missing.is_empty() {
                return Next::Go(Step::Materialize);
            }
            if let Err(failure) = self.copy_round(run, round, &manifest, &missing) {
                return match failure {
                    Failure::Exhausted => Next::End(Outcome::Paused(Pause::Copying)),
                    Failure::Halt(halt) => self.copy_halted(run, halt),
                };
            }
            match self.lacks(run, &manifest, round) {
                Ok(lacking) => missing = lacking,
                Err(halt) => return self.copy_halted(run, halt),
            }
        }
        if missing.is_empty() {
            return Next::Go(Step::Materialize);
        }
        let outcome = Outcome::Stopped {
            cause: Cause::ArtifactHash,
            try_again: true,
        };
        self.release(run, Undo::Both, outcome)
    }

    /// A copy or receive call failed for good. A target that refuses it as invalid may have moved
    /// on, from another window or device that finished the move: the move is followed from there.
    pub(super) fn copy_halted(&self, run: &mut Run, halt: Halt) -> Next {
        let tries = Persist::Times(client_policy::MOVE_PART_RETRIES);
        if let Halt::Failed(Error::Remote(remote)) = &halt
            && remote.data.kind == ErrorKind::InvalidParams
        {
            match self.status(End::Target, &run.move_id, tries) {
                Ok(Some(held)) if held.state == MoveState::Received => {
                    return Next::Go(Step::Materialize);
                }
                Ok(Some(held)) if held.state != MoveState::Receiving => {
                    return Next::Go(Step::WaitMaterialized);
                }
                Err(Halt::Failed(_)) => return Next::End(Outcome::Paused(Pause::Copying)),
                _ => {}
            }
        }
        self.undo(run, End::Target, halt)
    }

    /// What the target lacks, from `move.receive`, which it answers again with the same manifest.
    fn lacks(
        &self,
        run: &Run,
        manifest: &MoveManifest,
        round: u32,
    ) -> Result<Vec<MoveMissing>, Halt> {
        let request = self.receive_request(
            run,
            manifest.clone(),
            run.run_key(&format!("receive.{round}")),
        );
        let received: MoveReceiveResult = self.ask(End::Target, &request, Persist::Patient)?;
        Ok(received.missing)
    }

    fn copy_round(
        &self,
        run: &Run,
        round: u32,
        manifest: &MoveManifest,
        missing: &[MoveMissing],
    ) -> Result<(), Failure> {
        self.tell(Report::Phase(MovePhase::Sending));
        let queue: VecDeque<_> = missing
            .iter()
            .flat_map(|lacking| {
                lacking
                    .indexes
                    .iter()
                    .map(|index| (lacking.artifact.clone(), *index))
            })
            .collect();
        let total = queue
            .iter()
            .filter_map(|(kind, index)| part_bytes(manifest, kind, *index))
            .sum();
        let work = Work {
            run,
            round,
            manifest,
            queue: Mutex::new(queue),
            failure: Mutex::new(None),
            done: AtomicU64::new(0),
            total,
            reported: Mutex::new(None),
        };
        let workers = usize::try_from(client_policy::MOVE_PARTS_IN_FLIGHT).unwrap_or(1);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| self.work(&work));
            }
        });
        match work
            .failure
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
        {
            Some(failure) => Err(failure),
            None => Ok(()),
        }
    }

    /// One of the parts in flight: takes the next part until none is left or one failed.
    fn work(&self, work: &Work<'_>) {
        loop {
            let failed = work.failed();
            let next = work
                .queue
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front();
            let (false, Some((kind, index))) = (failed, next) else {
                return;
            };
            match self.copy_part(work, &kind, index) {
                Ok(bytes) => self.sent(work, bytes),
                Err(failure) => {
                    work.failure
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .get_or_insert(failure);
                    return;
                }
            }
        }
    }

    /// Tells the person how much has gone, at most every `progressMs` and when it is all.
    fn sent(&self, work: &Work<'_>, bytes: u64) {
        let done = work.done.fetch_add(bytes, Ordering::AcqRel) + bytes;
        let now = self.time.now_ms();
        let mut last = work.reported.lock().unwrap_or_else(PoisonError::into_inner);
        let due =
            last.is_none_or(|last| now.saturating_sub(last) >= client_policy::MOVE_PROGRESS_MS);
        if due || done >= work.total {
            *last = Some(now);
            self.tell(Report::Sent {
                done,
                total: work.total,
            });
        }
    }

    /// One part, read and written, tried again `partRetries` times when it fails.
    fn copy_part(
        &self,
        work: &Work<'_>,
        kind: &MoveArtifactKind,
        index: u32,
    ) -> Result<u64, Failure> {
        for attempt in 0..=client_policy::MOVE_PART_RETRIES {
            if self.control.is_cancelled() {
                return Err(Failure::Halt(Halt::Person));
            }
            match self.attempt_part(work, kind, index, attempt) {
                Ok(bytes) => return Ok(bytes),
                // ignored: the person's cancel is the reason that is told.
                Err(_) if self.control.is_cancelled() => return Err(Failure::Halt(Halt::Person)),
                // ignored: the part that failed for good is the reason that is told.
                Err(_) if work.failed() => return Err(Failure::Exhausted),
                // A part that did not come across whole, or a connection that dropped, is asked
                // for again.
                Err(failed) if is_retryable(&failed.error) => {
                    let pause = if is_lost(&failed.error) {
                        self.note_failure(failed.end);
                        let factor = 1u32
                            .checked_shl(u32::try_from(attempt).unwrap_or(u32::MAX))
                            .unwrap_or(u32::MAX);
                        RECONNECT_PAUSE.saturating_mul(factor)
                    } else {
                        PART_PAUSE
                    };
                    if attempt < client_policy::MOVE_PART_RETRIES {
                        self.time.pause(pause);
                    }
                }
                Err(failed) => return Err(Failure::Halt(Halt::Failed(failed.error))),
            }
        }
        Err(Failure::Exhausted)
    }

    fn attempt_part(
        &self,
        work: &Work<'_>,
        kind: &MoveArtifactKind,
        index: u32,
        attempt: u64,
    ) -> Result<u64, Attempt> {
        let get = Request::MovePartGet(MovePartGetParams {
            move_id: work.run.move_id.clone(),
            artifact: kind.clone(),
            index,
        });
        let at = |end| move |error: Error| Attempt { end, error };
        let (result, bytes) = self
            .source
            .machine
            .download(&get)
            .map_err(at(End::Source))?;
        let part: MovePart = serde_json::from_value(result)
            .map_err(Error::from)
            .map_err(at(End::Source))?;
        let expected = part_hash(work.manifest, kind, index)
            .ok_or(Error::Invalid("the manifest does not list this part"))
            .map_err(at(End::Source))?;
        if part.index != index || hash_of(&bytes) != expected || part.sha256 != expected {
            return Err(at(End::Source)(Error::Invalid(
                "a part that does not match its hash",
            )));
        }
        let length = bytes.len() as u64;
        let label = label_of(kind);
        // The key names the run, the round and the attempt, so that no two requests with different
        // content share one (contract 08, R09); the attachment is named by the key for the same
        // reason: the same attempt, sent again, is the same request.
        let key = work
            .run
            .run_key(&format!("put.{}.{label}.{index}.{attempt}", work.round));
        let params = MovePartPutParams {
            move_id: work.run.move_id.clone(),
            artifact: kind.clone(),
            index,
            sha256: expected.to_owned(),
            data: AttachmentRef {
                attachment_id: id_of(&key),
                mime_type: PART_MIME.to_owned(),
                name: format!("{label}-{index}"),
                bytes: length.to_string(),
            },
            idempotency_key: key,
        };
        let upload = Upload {
            reference: params.data.clone(),
            bytes,
        };
        self.target
            .machine
            .upload(&Request::MovePartPut(params), &upload)
            .map_err(at(End::Target))?;
        Ok(length)
    }
}

/// A failed attempt at a part, and which engine it failed at.
struct Attempt {
    end: End,
    error: Error,
}

/// A failure of one attempt at a part that another attempt may not have. An engine that no longer
/// holds the move (`not_found`: it cancelled the move itself, or finished it) ends the move, and
/// one that refuses the part as invalid (`invalid_params`) would refuse it again.
fn is_retryable(error: &Error) -> bool {
    match error {
        Error::Remote(remote) => !matches!(
            remote.data.kind,
            ErrorKind::NotFound | ErrorKind::InvalidParams
        ),
        error => is_lost(error) || matches!(error, Error::Invalid(_)),
    }
}

/// A UUID that is the same for the same key.
fn id_of(key: &str) -> String {
    let digest = Sha256::digest(key.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    uuid::Uuid::from_bytes(bytes).to_string()
}

fn hash_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn artifact<'m>(
    manifest: &'m MoveManifest,
    kind: &MoveArtifactKind,
) -> Option<&'m soyeht_protocol::MoveArtifact> {
    manifest
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == *kind)
}

fn part_hash<'m>(
    manifest: &'m MoveManifest,
    kind: &MoveArtifactKind,
    index: u32,
) -> Option<&'m str> {
    artifact(manifest, kind)?
        .part_hashes
        .get(usize::try_from(index).ok()?)
        .map(String::as_str)
}

/// The size of one part of an artifact: the part size, and the rest for the last.
fn part_bytes(manifest: &MoveManifest, kind: &MoveArtifactKind, index: u32) -> Option<u64> {
    let artifact = artifact(manifest, kind)?;
    let bytes: u64 = artifact.bytes.parse().ok()?;
    let part = soyeht_protocol::limits::MOVE_PART_BYTES as u64;
    Some(bytes.saturating_sub(u64::from(index) * part).min(part))
}

fn label_of(kind: &MoveArtifactKind) -> String {
    match serde_json::to_value(kind) {
        Ok(serde_json::Value::String(label)) => label,
        _ => "part".to_owned(),
    }
}
