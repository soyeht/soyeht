//! `move.push`: the sheet's "Push the branch" (contract 26, sections 8.4 and 9.2, slice M14). A move
//! that is over its limits says so before anything is fenced, and the way out is to push the
//! branch, so that `origin` has the commits and the bundle shrinks.
//!
//! The push is a step of its own that the person asked for, never a part of a move: it is a
//! request that answers when git has finished (or failed), it makes no row, and it holds no fence.
//! It runs off the Core lock, with the credentials the person's own git has on this computer, with
//! no question to a person (the same access as a clone's) and never forced.

use super::{check, refused};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    offload::Offload,
};
use serde_json::Value;
use soyeht_protocol::{MovePushParams, MovePushResult, MoveRefusal, method};
use soyeht_vcs::carry::{self, Rules};
use std::{path::PathBuf, time::Duration};

/// The git commands that run before the push itself (the repository, what it is in the middle
/// of, the branch, the head, the origin), each with its own deadline: an upper bound, so the
/// request outlives all of them and the push.
const GIT_CALLS_BEFORE_THE_PUSH: u32 = 8;
/// What the request waits for after git's own deadlines, for the answer to be made.
const MARGIN: Duration = Duration::from_secs(10);

/// How long the request waits for git: every deadline git has, and a margin. The commands end by
/// their own deadlines first, and the push is then refused as `push_failed`; this one is the
/// request's, and answers the same if it ever comes first (`typed`).
fn deadline(rules: &Rules) -> Duration {
    rules.limits.command.timeout * GIT_CALLS_BEFORE_THE_PUSH + rules.limits.fetch_timeout + MARGIN
}

fn push_key(pane: &str) -> String {
    format!("move-push:{pane}")
}

pub(super) fn push(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let request: MovePushParams = model::typed_params(params)?;
    if let Some(result) = core.repeated_mutation(connection, method::MOVE_PUSH, params)? {
        return Ok(Outcome::Reply(result));
    }
    let folder: PathBuf = match check::facts(core, &request.pane_id)? {
        check::Known::Facts(facts) => facts.folder,
        check::Known::Settled(reason) => return Err(refused(reason, "The pane cannot be pushed")),
    };
    let rules = super::rules();
    let wait = deadline(&rules);
    // One push of a pane at a time: a second would race the first for the same remote ref.
    let key = push_key(&request.pane_id);
    if core.background.is_held(&key) {
        return Err(errors::pane_busy("The branch is being pushed"));
    }
    core.background.hold(&key, wait * 2);
    let protocols = super::clone::protocols(core.hooks.clone_local_origins());
    let delay = core.hooks.move_push_delay();
    let (connection, params) = (connection.to_owned(), params.clone());
    Ok(Outcome::Offload(Offload::new(
        "Pushing the branch timed out",
        wait,
        move || {
            std::thread::sleep(delay);
            carry::push(&folder, &rules, &protocols)
                .map(|pushed| (pushed.branch, pushed.head))
                .map_err(failed)
        },
        move |core, pushed| {
            core.background.release(&key);
            let (branch, head) = pushed.map_err(typed)?;
            let result = model::to_value(&MovePushResult { branch, head })?;
            let stored = result.clone();
            core.mutate(&connection, method::MOVE_PUSH, &params, move |_| {
                Ok((stored, Vec::new()))
            })?;
            Ok(Outcome::Reply(result))
        },
    )))
}

/// A push that did not work, as the person is told: the reason git has for it (a head that is
/// detached, no origin, a repository in the middle of something), or `push_failed`, with the kind
/// in the log and never git's words, which can hold the address of the origin with credentials.
fn failed(error: carry::Error) -> errors::Error {
    match check::refusal_of(error) {
        Ok(finding) => refused(finding.reason, "The branch cannot be pushed"),
        Err(error) => {
            soyeht_platform::log::failure("engine.move_push_failed", &error);
            refused(MoveRefusal::PushFailed, "The branch could not be pushed")
        }
    }
}

/// What the request answers: a refusal stays what it is, and anything else (the request's own
/// deadline, which only comes first when git's do not) is `push_failed`.
fn typed(error: errors::Error) -> errors::Error {
    match error {
        errors::Error::RecordedRpc(_) => error,
        other => {
            soyeht_platform::log::failure("engine.move_push_failed", &other);
            refused(MoveRefusal::PushFailed, "The branch could not be pushed")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(error: &errors::Error) -> Option<MoveRefusal> {
        match error {
            errors::Error::RecordedRpc(rpc) => rpc.data.move_reason.clone(),
            _ => None,
        }
    }

    #[test]
    fn the_request_outlives_every_deadline_git_has_and_expiry_is_push_failed() {
        let rules = super::super::rules();
        assert!(
            deadline(&rules)
                > rules.limits.command.timeout * GIT_CALLS_BEFORE_THE_PUSH
                    + rules.limits.fetch_timeout
        );
        let expired = typed(errors::internal("Pushing the branch timed out"));
        assert_eq!(reason(&expired), Some(MoveRefusal::PushFailed));
        let busy = failed(carry::Refusal::DetachedHead.into());
        assert_eq!(reason(&typed(busy)), Some(MoveRefusal::DetachedHead));
        let broken = failed(carry::Error::Command(soyeht_vcs::Error::CommandFailed));
        assert_eq!(reason(&broken), Some(MoveRefusal::PushFailed));
    }
}
