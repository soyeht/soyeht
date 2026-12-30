use crate::{
    core::Core, dispatch::Outcome, editor::resolve_in, errors, errors::Result, offload::Offload,
};
use serde_json::{Value, to_value};
use soyeht_protocol::{AttachmentRef, WritingAssetReadParams, WritingAssetReadResult, limits};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

const ASSET_READ_TIMEOUT: Duration = Duration::from_secs(5);

impl Core {
    pub(crate) fn writing_asset_read(&self, params: &Value) -> Result<Outcome> {
        let request: WritingAssetReadParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid writing asset read parameters"))?;
        let expected_digest = asset_digest(&request.asset)?.to_owned();
        let file = self.editor.stored(&request.file_id)?;
        let expected_revision = file.revision;
        super::documents::require_revision(&request.revision, expected_revision)?;
        self.writing_record(&file.file_id)?;
        let workspace = crate::model::workspace(&self.store, &file.workspace_id)?;
        let document_parent = Path::new(&file.relative_path)
            .parent()
            .ok_or_else(|| errors::invalid("Writing document has no containing folder"))?;
        let relative = document_parent
            .join(&request.asset)
            .to_str()
            .ok_or_else(|| errors::invalid("Writing asset path is not UTF-8"))?
            .to_owned();
        let root = PathBuf::from(workspace.path);
        let files = self.editor.files();
        let digest_for_read = expected_digest.clone();
        Ok(Outcome::Offload(Offload::new(
            "Writing asset read timed out",
            ASSET_READ_TIMEOUT,
            move || {
                let before = resolve_in(&*files, &root, &relative)?;
                let bytes = files
                    .read_binary(&root.join(&relative), limits::WRITING_IMAGE_BYTES)
                    .map_err(errors::io)?;
                let after = resolve_in(&*files, &root, &relative)?;
                if before.canonical != after.canonical
                    || !crate::png::has_signature(&bytes)
                    || crate::immutable_file::hex_digest(&bytes) != digest_for_read
                {
                    return Err(errors::stale_version(
                        "Writing asset changed during the bounded read",
                    ));
                }
                Ok(bytes)
            },
            move |core, read| {
                let bytes = read?;
                if core.editor.stored(&request.file_id)?.revision != expected_revision {
                    return Err(errors::stale_version(
                        "Writing asset changed during the bounded read",
                    ));
                }
                let reference = AttachmentRef {
                    attachment_id: Uuid::new_v4().to_string(),
                    mime_type: "image/png".into(),
                    name: format!("{expected_digest}.png"),
                    bytes: bytes.len().to_string(),
                };
                let result = to_value(WritingAssetReadResult {
                    file_id: request.file_id,
                    revision: request.revision,
                    image: reference.clone(),
                })
                .map_err(|_| errors::internal("Writing asset result cannot be encoded"))?;
                Ok(Outcome::Attachment {
                    result,
                    reference,
                    bytes,
                })
            },
        )))
    }
}

fn asset_digest(asset: &str) -> Result<&str> {
    let digest = asset
        .strip_prefix("assets/")
        .and_then(|value| value.strip_suffix(".png"))
        .ok_or_else(|| errors::invalid("Writing asset identifier is invalid"))?;
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(errors::invalid("Writing asset identifier is invalid"));
    }
    Ok(digest)
}

#[cfg(test)]
mod tests {
    use super::asset_digest;
    use crate::{
        dispatch::Outcome,
        errors,
        test_panes::{core_with_workspace, handshaken_connection},
    };
    use serde_json::json;
    use soyeht_protocol::ErrorKind;
    use std::fs;

    #[test]
    fn asset_identifier_is_exact_lowercase_content_address() {
        let valid = format!("assets/{}.png", "0123456789abcdef".repeat(4));
        assert_eq!(asset_digest(&valid).unwrap(), &valid[7..71]);
        for invalid in [
            "image.png",
            "assets/short.png",
            "assets/ABCDEF0123456789012345678901234567890123456789012345678901234567.png",
            "assets/../../outside.png",
        ] {
            assert!(asset_digest(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn asset_read_runs_off_the_lock_and_refuses_a_changed_revision() {
        let (mut core, root) = core_with_workspace("workspace");
        let (connection, _rx) = handshaken_connection(&mut core);
        fs::create_dir_all(root.join("Writing/Texts")).unwrap();
        fs::write(root.join("Writing/Texts/note.md"), "hello\n").unwrap();
        let open = json!({
            "jsonrpc": "2.0", "id": 1, "method": "writing.document.open",
            "params": {
                "workspaceId": "workspace",
                "path": "Writing/Texts/note.md",
                "kind": "text",
                "idempotencyKey": "open-note"
            }
        });
        let Outcome::Reply(opened) = core.dispatch_inline(&connection, open).unwrap() else {
            panic!("expected writing open reply");
        };
        let file_id = opened["document"]["file"]["fileId"]
            .as_str()
            .unwrap()
            .to_owned();
        let revision = opened["document"]["file"]["revision"]
            .as_str()
            .unwrap()
            .to_owned();
        let png = b"\x89PNG\r\n\x1a\nbody".to_vec();
        let digest = crate::immutable_file::hex_digest(&png);
        let asset = format!("assets/{digest}.png");
        let read = json!({
            "jsonrpc": "2.0", "id": 2, "method": "writing.asset.read",
            "params": {"fileId": file_id, "revision": revision, "asset": asset}
        });

        // The file is not on disk yet: dispatch returns an offload without reading under the lock.
        let Outcome::Offload(offload) = core.dispatch(&connection, read.clone()).unwrap() else {
            panic!("writing asset read should offload disk work");
        };
        let asset_path = root.join("Writing/Texts").join(&asset);
        fs::create_dir_all(asset_path.parent().unwrap()).unwrap();
        fs::write(&asset_path, &png).unwrap();
        let Outcome::Attachment {
            reference, bytes, ..
        } = offload.run_inline(&mut core).unwrap()
        else {
            panic!("expected attachment outcome");
        };
        assert_eq!(bytes, png);
        assert_eq!(reference.name, format!("{digest}.png"));

        // A document revision change while the read is off the lock is refused on apply.
        let Outcome::Offload(stale) = core.dispatch(&connection, read).unwrap() else {
            panic!("writing asset read should offload disk work");
        };
        let edit = json!({
            "jsonrpc": "2.0", "id": 3, "method": "writing.format",
            "params": {
                "fileId": file_id,
                "baseRevision": revision,
                "kind": "bold",
                "range": {"start": {"line": 0, "column": 0}, "end": {"line": 0, "column": 5}},
                "idempotencyKey": "edit-note"
            }
        });
        assert!(matches!(
            core.dispatch_inline(&connection, edit).unwrap(),
            Outcome::Reply(_)
        ));
        let refused = stale.run_inline(&mut core).err().unwrap();
        assert_eq!(errors::kind(&refused), ErrorKind::StaleVersion);
        crate::test_paths::remove_after(core, root);
    }
}
