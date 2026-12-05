//! The avatar of a workspace as a pane (ADR 0166, slice 11; contract 20, section 6): the face the
//! stage draws, the conversation it shows, and the folder the face is read from. The rules are
//! `soyeht_voice::Conversation`'s; this is the window's part of it.

use super::{AvatarStage, Drive, Driver, load_folder};
use crate::{theme::Palette, workbench::Workbench};
use gpui::{AppContext, Context, Entity, Task};
use soyeht_avatar::{Audio, State};
use soyeht_client::profile;
use soyeht_voice::{Conversation, Face, StageVoice};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

/// The folder of the packages of the avatars, in the profile's data directory: one folder per
/// avatar, `<avatarId>/avatar.json` (ADR 0166, section 6).
const FACES: &str = "avatar-faces";
/// The package a device draws for an avatar it has none for. It is how a face is tried before the
/// builder (slice 9b) and the library (slice 12) put real ones in `FACES`.
const FIXTURE: &str = "fixture";
/// Below the floor of the mouth's energy tier: a voice with no sound in it.
const SILENCE_DB: f64 = -120.0;

/// What the pane has of the avatar's face.
pub(crate) enum FaceSource {
    /// Not looked for yet.
    Unasked,
    /// The package is being read and decoded.
    Loading {
        _reading: Task<()>,
    },
    Ready(Entity<AvatarStage>),
    /// The device has no package for this avatar.
    Missing,
    /// The package is there and was refused.
    Failed,
}

/// What the window keeps of an avatar pane: its conversation and its face.
pub(crate) struct AvatarUi {
    /// Shared with the stage's driver, which asks it what the avatar does every frame.
    pub conversation: Rc<RefCell<Conversation>>,
    pub face: FaceSource,
}

impl AvatarUi {
    pub fn new(conversation: Conversation) -> Self {
        Self {
            conversation: Rc::new(RefCell::new(conversation)),
            face: FaceSource::Unasked,
        }
    }
}

/// The stage's driver: the state is the conversation's face and the audio is what it plays.
struct PaneDriver(Rc<RefCell<Conversation>>);

impl Driver for PaneDriver {
    fn drive(&mut self, _step: f64) -> Drive {
        let conversation = self.0.borrow();
        Drive {
            state: state_of(conversation.face()),
            audio: conversation.heard().map(audio_of),
        }
    }
}

fn state_of(face: Face) -> State {
    match face {
        Face::Idle => State::Idle,
        Face::Listening => State::Listening,
        Face::Thinking => State::Thinking,
        Face::Speaking => State::Speaking,
    }
}

/// The mouth reads a level in dB (the energy tier of the package's mouth).
fn audio_of(voice: StageVoice) -> Audio {
    let db = if voice.level > 0.0 {
        20.0 * f64::from(voice.level).log10()
    } else {
        SILENCE_DB
    };
    Audio {
        position: voice.position,
        db: Some(db),
    }
}

/// The folder to draw for `avatar_id`: its own, else the fixture, when it holds a package.
fn folder_for(root: &std::path::Path, avatar_id: &str) -> Option<PathBuf> {
    [avatar_id, FIXTURE]
        .into_iter()
        .map(|name| root.join(name))
        .find(|folder| folder.join("avatar.json").is_file())
}

impl Workbench {
    /// Looks for the face of the avatar pane `pane_id` once, and reads it off the main thread.
    pub(crate) fn load_face(&mut self, pane_id: &str, avatar_id: &str, cx: &mut Context<Self>) {
        let Some(ui) = self
            .panes
            .get_mut(pane_id)
            .and_then(|ui| ui.avatar.as_mut())
            .filter(|avatar| matches!(avatar.face, FaceSource::Unasked))
        else {
            return;
        };
        let folder = profile::data_directory_of_profile()
            .ok()
            .and_then(|data| folder_for(&data.join(FACES), avatar_id));
        let Some(folder) = folder else {
            ui.face = FaceSource::Missing;
            return;
        };
        let conversation = Rc::clone(&ui.conversation);
        let (owner, palette) = (pane_id.to_owned(), self.theme.palette());
        let seed = owner
            .bytes()
            .fold(0u64, |h, b| h.wrapping_mul(31) ^ u64::from(b));
        let reading = cx
            .background_executor()
            .spawn(async move { load_folder(&folder) });
        let task = cx.spawn(async move |this, cx| {
            let loaded = reading.await;
            let landed = this.update(cx, |this, cx| {
                this.face_loaded(&owner, loaded, conversation, palette, seed, cx)
            });
            if landed.is_err() {
                // The window went away while the package was being read.
            }
        });
        ui.face = FaceSource::Loading { _reading: task };
    }

    fn face_loaded(
        &mut self,
        pane_id: &str,
        loaded: Result<super::Avatar, super::LoadError>,
        conversation: Rc<RefCell<Conversation>>,
        palette: &'static Palette,
        seed: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(ui) = self
            .panes
            .get_mut(pane_id)
            .and_then(|ui| ui.avatar.as_mut())
        else {
            return;
        };
        ui.face = match loaded {
            Ok(avatar) => FaceSource::Ready(cx.new(|_| {
                AvatarStage::new(Arc::new(avatar), PaneDriver(conversation), seed, palette)
            })),
            Err(error) => {
                soyeht_platform::log::failure("desktop.avatar_load_failed", &error);
                FaceSource::Failed
            }
        };
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stage_follows_the_conversation_face_for_face() {
        assert_eq!(state_of(Face::Idle), State::Idle);
        assert_eq!(state_of(Face::Listening), State::Listening);
        assert_eq!(state_of(Face::Thinking), State::Thinking);
        assert_eq!(state_of(Face::Speaking), State::Speaking);
    }

    #[test]
    fn a_level_is_given_to_the_mouth_in_decibels_and_silence_is_far_below_its_floor() {
        let loud = audio_of(StageVoice {
            position: 0.5,
            level: 0.1,
        });
        assert_eq!(loud.position, 0.5);
        assert!((loud.db.unwrap() + 20.0).abs() < 1e-6);
        let quiet = audio_of(StageVoice {
            position: 0.0,
            level: 0.0,
        });
        assert_eq!(quiet.db, Some(SILENCE_DB));
    }

    #[test]
    fn a_face_is_read_from_the_avatars_folder_else_from_the_fixture() {
        let root = std::env::temp_dir().join(format!("soyeht-faces-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write = |name: &str| {
            std::fs::create_dir_all(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("avatar.json"), "{}").unwrap();
        };
        assert_eq!(folder_for(&root, "a1"), None);
        write(FIXTURE);
        assert_eq!(folder_for(&root, "a1"), Some(root.join(FIXTURE)));
        write("a1");
        assert_eq!(folder_for(&root, "a1"), Some(root.join("a1")));
        let _ = std::fs::remove_dir_all(&root);
    }
}
