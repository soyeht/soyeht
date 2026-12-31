//! `move.part.put`: one part of an artifact, as the attachment of the request (contract 26,
//! section 9.2).
//!
//! The part is held when its hash is the manifest's and its size is the one the manifest fixes,
//! and a part that is held again changes nothing (the request is idempotent by `(moveId,
//! artifact, index)`). When the last part of an artifact arrives, the artifact is read as a whole
//! against the manifest's hash, and one that does not match is dropped, so the carrier is told
//! which parts to send again. Writing, reading and hashing run off the Core lock.

use super::stage;
use crate::{core::Core, dispatch::Outcome, offload::Offload};
use crate::{
    errors::{self, Result},
    immutable_file::hex_digest,
    model,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    MoveArtifact, MovePartPutParams, MovePartPutResult, MoveSide, MoveState, limits, method,
};
use soyeht_store::moves;
use std::time::Duration;

/// Writing and hashing up to a whole artifact.
const PUT_DEADLINE: Duration = Duration::from_secs(30);

/// Takes the bytes of the part out of the connection, and makes the request name them by their
/// hash: a retry that sends the same part repeats the call, and one that sends other bytes
/// under the same key conflicts.
pub(crate) fn prepare(core: &mut Core, connection: &str, params: &mut Value) -> Result<Vec<u8>> {
    let request: MovePartPutParams = model::typed_params(params)?;
    let Some(client) = core.clients.get_mut(connection) else {
        return Err(errors::internal("Attachment connection is unknown"));
    };
    let bytes = client.attachments.commit(&request.data).map_err(|error| {
        crate::agents::attachments::upload_failure(
            error,
            format!(
                "A part of a move is at most {} bytes",
                limits::MOVE_PART_BYTES
            ),
        )
    })?;
    if bytes.len() > limits::MOVE_PART_BYTES {
        return Err(errors::attachment_limit_exceeded(format!(
            "A part of a move is at most {} bytes",
            limits::MOVE_PART_BYTES
        )));
    }
    let data = errors::required(
        params.get_mut("data").and_then(Value::as_object_mut),
        "A part is sent with its bytes",
    )?;
    data.insert("attachmentId".into(), json!(hex_digest(&bytes)));
    Ok(bytes)
}

/// What is read of the request under the lock.
struct Part {
    request: MovePartPutParams,
    artifact: MoveArtifact,
    manifest: soyeht_protocol::MoveManifest,
}

fn open(core: &Core, request: MovePartPutParams) -> Result<Part> {
    let row = moves::get(&core.store, &request.move_id)
        .map_err(errors::storage)?
        .filter(|row| row.side == MoveSide::Target && !row.is_final())
        .ok_or_else(|| errors::not_found("Move not found"))?;
    if !matches!(row.state, MoveState::Receiving | MoveState::Received) {
        return Err(errors::invalid("The move has received its parts"));
    }
    let manifest = errors::required(row.manifest, "The move has no manifest")?;
    let artifact = manifest
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == request.artifact)
        .cloned()
        .ok_or_else(|| errors::invalid("The move has no such artifact"))?;
    Ok(Part {
        request,
        artifact,
        manifest,
    })
}

/// Refuses a part that is not the one the manifest names at this place.
fn check(part: &Part, bytes: &[u8]) -> Result<()> {
    let request = &part.request;
    let expected = part
        .artifact
        .part_hashes
        .get(request.index as usize)
        .ok_or_else(|| errors::invalid("The artifact has no such part"))?;
    let size = stage::expected_size(&part.artifact, request.index)?;
    // `prepare` named the bytes by their hash, so the part is hashed once.
    if request.sha256 != *expected
        || bytes.len() as u64 != size
        || request.data.attachment_id != request.sha256
    {
        return Err(errors::invalid(
            "The part is not the one the manifest names",
        ));
    }
    Ok(())
}

pub(crate) fn part_put(
    core: &mut Core,
    connection: &str,
    params: &Value,
    bytes: Option<Vec<u8>>,
) -> Result<Outcome> {
    let request: MovePartPutParams = model::typed_params(params)?;
    if let Some(result) = core.repeated_mutation(connection, method::MOVE_PART_PUT, params)? {
        return Ok(Outcome::Reply(result));
    }
    let bytes = errors::required(bytes, "A part is sent with its bytes")?;
    let part = open(core, request)?;
    check(&part, &bytes)?;
    crate::keep_awake::note_work(core);
    let data = core.directory.clone();
    let move_id = part.request.move_id.clone();
    let (connection, params) = (connection.to_owned(), params.clone());
    Ok(Outcome::Offload(Offload::new(
        "Keeping a part of the move timed out",
        PUT_DEADLINE,
        move || {
            let folder = stage::store_part(
                &data,
                &move_id,
                &part.request.artifact,
                part.request.index,
                &bytes,
            )?;
            // The artifact that this part completes is read as a whole before anything is built on it.
            stage::verify_whole(&folder, &part.artifact)?;
            Ok((stage::held(&folder, &part.manifest), part.request.move_id))
        },
        move |core, kept| {
            let (held, move_id) = kept?;
            settle(core, &connection, &params, &move_id, held).map(Outcome::Reply)
        },
    )))
}

/// Records what the part did, under the lock: the move is `received` when nothing is lacking.
fn settle(
    core: &mut Core,
    connection: &str,
    params: &Value,
    move_id: &str,
    held: stage::Held,
) -> Result<Value> {
    let Some(mut row) = moves::get(&core.store, move_id).map_err(errors::storage)? else {
        return Err(errors::not_found("Move not found"));
    };
    if row.is_final() {
        // Ended while the part was being written: what it wrote goes too.
        // Each one has a key of its own: a clean that runs already may have passed the part.
        super::commit::clean(
            core,
            move_id,
            &format!("late-part-{}", uuid::Uuid::new_v4()),
        )?;
        return Err(errors::not_found("Move not found"));
    }
    if !matches!(row.state, MoveState::Receiving | MoveState::Received) {
        return Err(errors::invalid("The move has received its parts"));
    }
    let events = stage::mark_received(&mut row, &held.missing)?;
    row.updated_unix = core.now_unix();
    let result = model::to_value(&MovePartPutResult {
        received: held.count,
        missing: held.missing,
    })?;
    stage::save_row(
        core,
        (connection, method::MOVE_PART_PUT, params),
        &row,
        result,
        events,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{offload::Background, test_panes::core_with_agent};
    use soyeht_protocol::{ErrorKind, MoveArtifactKind};

    fn late_settle(state: MoveState) -> (errors::Error, bool) {
        let move_id = "move-late-part";
        let (mut core, directory) = core_with_agent(&[]);
        core.background = Background::inline();
        let mut row = super::super::receive::test_row(move_id);
        row.state = state;
        stage::save_engine_row(&mut core, &row, json!({}), Vec::new()).unwrap();
        let folder = stage::store_part(
            &directory,
            move_id,
            &MoveArtifactKind::Transcript,
            0,
            b"part",
        )
        .unwrap();
        let held = stage::Held {
            count: 1,
            missing: Vec::new(),
        };
        let error = settle(&mut core, "conn", &json!({}), move_id, held).unwrap_err();
        let kept = folder.exists();
        crate::test_paths::remove_after(core, directory);
        (error, kept)
    }

    #[test]
    fn a_late_part_keeps_staged_files_while_the_move_is_still_active() {
        for state in [
            MoveState::Materializing,
            MoveState::Arrived,
            MoveState::Starting,
        ] {
            let (error, kept) = late_settle(state.clone());
            assert_eq!(errors::kind(&error), ErrorKind::InvalidParams, "{state:?}");
            assert!(kept, "staged files were deleted in {state:?}");
        }
    }

    #[test]
    fn a_late_part_cleans_staged_files_once_the_move_is_final() {
        for state in [MoveState::Cancelled, MoveState::Started] {
            let (error, kept) = late_settle(state.clone());
            assert_eq!(errors::kind(&error), ErrorKind::NotFound, "{state:?}");
            assert!(!kept, "staged files stayed in {state:?}");
        }
    }
}
