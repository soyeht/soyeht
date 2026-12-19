//! `move.push`: the sheet's "Push the branch" (contract 26, sections 8.4 and 9.2, slice M14). A move
//! that is over its limits says so before anything is fenced, and the way out is to push the
//! branch, so that `origin` has the commits and the bundle shrinks.
//!
//! The push is a step of its own that the person asked for, never a part of a move: it is a
//! request that answers when git has finished (or failed), it makes no row, and it holds no fence.
//! It runs off the Core lock, with the credentials the person's own git has on this computer, and
//! never forced.

use super::{check, refused};
use crate::{core::Core, dispatch::Outcome, errors::Result, model, offload::Offload};
use serde_json::Value;
use soyeht_protocol::{MovePushParams, MovePushResult, MoveRefusal, method};
use soyeht_vcs::carry;
use std::{path::PathBuf, time::Duration};

/// A push waits on a network and on the person's credential helper.
const PUSH_DEADLINE: Duration = Duration::from_secs(120);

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
    // One push of a pane at a time: a second would race the first for the same remote ref.
    let key = push_key(&request.pane_id);
    if core.background.is_held(&key) {
        return Err(crate::errors::pane_busy("The branch is being pushed"));
    }
    core.background.hold(&key, PUSH_DEADLINE * 2);
    let (connection, params) = (connection.to_owned(), params.clone());
    Ok(Outcome::Offload(Offload::new(
        "Pushing the branch timed out",
        PUSH_DEADLINE,
        move || {
            carry::push(&folder, &super::rules())
                .map(|pushed| (pushed.branch, pushed.head))
                .map_err(failed)
        },
        move |core, pushed| {
            core.background.release(&key);
            let (branch, head) = pushed?;
            let result = model::to_value(&MovePushResult { branch, head })?;
            let stored = result.clone();
            core.mutate(&connection, method::MOVE_PUSH, &params, move |_| {
                Ok((stored, Vec::new()))
            })?;
            Ok(Outcome::Reply(result))
        },
    )))
}

/// A push that did not work, as the person is told: the kind in the log, never git's words, which
/// can hold the address of the origin with its credentials.
fn failed(error: carry::Error) -> crate::errors::Error {
    soyeht_platform::log::failure("engine.move_push_failed", &check::failure(error));
    refused(MoveRefusal::PushFailed, "The branch could not be pushed")
}
