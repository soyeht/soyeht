//! What the avatar screen asks of the engine (contract 19 section 2): add a picture to the library,
//! rename an avatar, and give a workspace an avatar with its settings. Each answer comes back as
//! an event, and so does each failure, in the engine's own words.

use super::picture::keep_face;
use crate::{
    Error, Result, attachments::Upload, commands::key, event::Event as ClientEvent,
    pairing::Refusal, rpc::Rpc,
};
use soyeht_protocol::{
    AttachmentRef, Avatar, AvatarAssignParams, AvatarAssignResult, AvatarBinding,
    AvatarCreateParams, AvatarCreateResult, AvatarHearing, AvatarRenameParams, AvatarRenameResult,
    AvatarVoice, Request,
};
use uuid::Uuid;

/// The `kind` of an avatar made from a picture the person gave. The wire's kind is an open string.
const UPLOADED: &str = "uploaded";

/// The settings of `avatar.assign`, without the key the client adds.
#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    pub workspace_id: String,
    pub avatar_id: String,
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub hearing: Option<AvatarHearing>,
    pub voice: Option<AvatarVoice>,
    pub persona: String,
    /// The revision of the binding this client holds, or `0` when the workspace has none: a newer
    /// binding is not overwritten by an older copy.
    pub base_revision: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Adds `picture` (a PNG within the engine's limits) to the library as `name`, and keeps `face`,
    /// a small copy of it, on this device for the picker.
    Create {
        name: String,
        picture: Vec<u8>,
        face: Option<Vec<u8>>,
    },
    Rename {
        avatar_id: String,
        name: String,
    },
    Assign(Box<Assignment>),
}

/// Which step of the screen a failure belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Create,
    Rename,
    Assign,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Created(Avatar),
    Renamed(Avatar),
    Assigned(AvatarBinding),
    Failed { step: Step, refusal: Refusal },
}

impl Command {
    fn step(&self) -> Step {
        match self {
            Self::Create { .. } => Step::Create,
            Self::Rename { .. } => Step::Rename,
            Self::Assign(_) => Step::Assign,
        }
    }

    /// What the replica learns when this command fails: the engine's refusal in its own words, or
    /// why no answer came.
    pub fn failure(&self, error: &Error) -> Event {
        Event::Failed {
            step: self.step(),
            refusal: Refusal::of(error),
        }
    }
}

/// Carries `command` out on the connection that is up.
pub(crate) fn run(rpc: &Rpc, command: &Command) -> Result<Option<ClientEvent>> {
    let event = match command {
        Command::Create {
            name,
            picture,
            face,
        } => Event::Created(create(rpc, name, picture, face.as_deref())?),
        Command::Rename { avatar_id, name } => {
            let renamed: AvatarRenameResult =
                serde_json::from_value(rpc.call(&Request::AvatarRename(AvatarRenameParams {
                    avatar_id: avatar_id.clone(),
                    name: name.clone(),
                    idempotency_key: key(),
                }))?)?;
            Event::Renamed(renamed.avatar)
        }
        Command::Assign(assignment) => {
            let assigned: AvatarAssignResult =
                serde_json::from_value(rpc.call(&Request::AvatarAssign(AvatarAssignParams {
                    workspace_id: assignment.workspace_id.clone(),
                    avatar_id: assignment.avatar_id.clone(),
                    harness: assignment.harness.clone(),
                    model: assignment.model.clone(),
                    effort: assignment.effort.clone(),
                    hearing: assignment.hearing.clone(),
                    voice: assignment.voice.clone(),
                    persona: Some(assignment.persona.clone()),
                    base_revision: assignment.base_revision.clone(),
                    acknowledged_package: None,
                    idempotency_key: key(),
                }))?)?;
            Event::Assigned(assigned.binding)
        }
    };
    Ok(Some(ClientEvent::Avatar(event)))
}

fn create(rpc: &Rpc, name: &str, picture: &[u8], face: Option<&[u8]>) -> Result<Avatar> {
    let reference = AttachmentRef {
        attachment_id: Uuid::new_v4().to_string(),
        mime_type: "image/png".to_owned(),
        name: "face.png".to_owned(),
        bytes: picture.len().to_string(),
    };
    let request = Request::AvatarCreate(AvatarCreateParams {
        name: name.to_owned(),
        kind: UPLOADED.to_owned(),
        picture: reference.clone(),
        image_provider: None,
        image_model: None,
        voice: None,
        idempotency_key: key(),
    });
    let upload = Upload {
        reference,
        bytes: picture.to_vec(),
    };
    let created: AvatarCreateResult =
        serde_json::from_value(rpc.call_with_uploads(&request, &[upload])?)?;
    // A failure to keep the small copy is told in the log, not to the person: the avatar exists in
    // the library either way and the picker draws its initial.
    if let Some(face) = face
        && let Err(error) = keep_face(&created.avatar.avatar_id, face)
    {
        soyeht_platform::log::failure("avatar.face_not_kept", &error);
    }
    Ok(created.avatar)
}
