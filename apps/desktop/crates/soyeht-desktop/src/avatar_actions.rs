//! What the window does for the avatar panes (ADR 0166, slice 11): once a frame it looks at each
//! avatar pane for the conversation, and it carries out what the conversation asks. The rules are
//! `soyeht_voice::Conversation`'s; the voice session of the app plugs in through `Workbench::voice`.

use crate::{avatar::pane::AvatarUi, workbench::Workbench};
use gpui::Context;
use soyeht_client::{Command, local_preferences::LocalPreferences};
use soyeht_voice::{Conversation, Look, SessionConfig, Step};
use std::{cell::RefCell, collections::HashSet, rc::Rc};

/// An avatar pane as the state says it is now.
struct Found {
    pane_id: String,
    workspace_id: String,
    avatar_id: String,
    config: SessionConfig,
}

fn avatar_panes(wb: &Workbench) -> Vec<Found> {
    wb.state
        .panes()
        .iter()
        .filter_map(|pane| {
            let binding = wb.state.avatar_binding_of(pane)?;
            let choice = wb.state.avatar_voice_of(pane)?;
            Some(Found {
                pane_id: pane.pane_id.clone(),
                workspace_id: pane.workspace_id.clone(),
                avatar_id: binding.avatar_id.clone(),
                config: SessionConfig {
                    hearing_provider: choice.hearing_provider,
                    language: choice.language,
                    voice_provider: choice.voice_provider,
                    voice: choice.voice,
                },
            })
        })
        .collect()
}

/// Looks at every avatar pane: makes the conversation of one that has none (or has it for another
/// avatar), drops those of panes that are no longer avatar panes, finds each face, and gives the
/// conversation what the pane says now.
pub(crate) fn settle_avatars(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    let selected = wb.state.selected_workspace_id();
    let found = avatar_panes(wb);
    let keep: HashSet<&str> = found.iter().map(|f| f.pane_id.as_str()).collect();
    wb.panes.forget_avatars_except(&keep);
    for avatar in &found {
        ensure_avatar(wb, avatar);
        crate::avatar::pane::load_face(wb, &avatar.pane_id, &avatar.avatar_id, cx);
        let shown = selected.as_deref() == Some(avatar.workspace_id.as_str());
        let Some(conversation) = conversation_of(wb, &avatar.pane_id) else {
            continue;
        };
        let mut steps = conversation.borrow_mut().set_stage_shown(shown);
        steps.extend(observe_avatar(wb, avatar, &conversation));
        carry_out(wb, &avatar.pane_id, steps);
    }
}

/// The pane's avatar, made when it has none and again when the pane has another avatar now.
fn ensure_avatar(wb: &mut Workbench, avatar: &Found) {
    let current = wb
        .panes
        .get(&avatar.pane_id)
        .and_then(|ui| ui.avatar.as_ref());
    if current.is_some_and(|held| held.avatar_id == avatar.avatar_id) {
        return;
    }
    let aloud = wb.preferences.as_deref().is_some_and(|directory| {
        LocalPreferences::load(directory).reads_aloud(&avatar.workspace_id)
    });
    let conversation = Conversation::new(wb.voice.clone(), wb.avatar_wake(), aloud);
    // The old one, for another avatar, is dropped here, and its voice stops.
    wb.panes.of(&avatar.pane_id).avatar = Some(AvatarUi::new(&avatar.avatar_id, conversation));
}

pub(crate) fn conversation_of(wb: &Workbench, pane_id: &str) -> Option<Rc<RefCell<Conversation>>> {
    let ui = wb.panes.get(pane_id)?.avatar.as_ref()?;
    Some(Rc::clone(&ui.conversation))
}

fn observe_avatar(
    wb: &Workbench,
    avatar: &Found,
    conversation: &RefCell<Conversation>,
) -> Vec<Step> {
    let view = wb.state.agent(&avatar.pane_id);
    let active = wb
        .state
        .panes()
        .iter()
        .find(|pane| pane.pane_id == avatar.pane_id)
        .and_then(|pane| pane.agent.as_ref())
        .and_then(|agent| agent.active_prompt_id.as_deref());
    conversation.borrow_mut().observe(Look {
        messages: view.map_or(&[], |view| view.messages()),
        current: view.is_some_and(soyeht_client::agent::AgentView::is_current),
        active_prompt: active,
        config: &avatar.config,
    })
}

/// Does what the conversation asked of the window.
fn carry_out(wb: &mut Workbench, pane_id: &str, steps: Vec<Step>) {
    for step in steps {
        match step {
            Step::Follow(on) => {
                if let Some(command) = wb.state.follow_agent(pane_id, on) {
                    wb.send(command);
                }
            }
            Step::Send(text) => {
                // What the person said, as typed: an engine that does not take it gives it back to
                // the composer, and `prompt_returned` tells the conversation.
                wb.send(Command::Prompt {
                    pane_id: pane_id.to_owned(),
                    text: text.clone(),
                    attachments: Vec::new(),
                    typed: Some(text),
                });
            }
            Step::Cancel => wb.cancel_turn(pane_id),
        }
    }
}

/// The engine did not take a message of `pane_id`: a conversation waiting for its reply is told.
pub(crate) fn prompt_returned(wb: &Workbench, pane_id: &str) {
    if let Some(conversation) = conversation_of(wb, pane_id) {
        conversation.borrow_mut().turn_refused();
    }
}

/// Gives the conversation of the pane something to do and carries out what it asks.
fn with_conversation(
    wb: &mut Workbench,
    pane_id: &str,
    cx: &mut Context<Workbench>,
    act: impl FnOnce(&mut Conversation) -> Vec<Step>,
) {
    let Some(conversation) = conversation_of(wb, pane_id) else {
        return;
    };
    let steps = act(&mut conversation.borrow_mut());
    carry_out(wb, pane_id, steps);
    cx.notify();
}

/// The microphone button.
pub(crate) fn toggle_avatar_voice(wb: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    with_conversation(wb, pane_id, cx, Conversation::toggle_voice);
}

/// The speaker button: remembered for the workspace on this device.
pub(crate) fn toggle_read_aloud(wb: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    let mut chosen = false;
    with_conversation(wb, pane_id, cx, |conversation| {
        chosen = !conversation.speak_replies();
        conversation.set_speak_replies(chosen)
    });
    if let (Some(directory), Some(pane)) = (
        wb.preferences.as_deref(),
        wb.state.panes().iter().find(|pane| pane.pane_id == pane_id),
    ) && let Err(error) = LocalPreferences::change(directory, |saved| {
        saved.set_reads_aloud(&pane.workspace_id, chosen);
    }) {
        soyeht_platform::log::failure("desktop.read_aloud_not_saved", &error);
    }
}

/// A click on the stage stops the avatar speaking.
pub(crate) fn interrupt_avatar(wb: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    with_conversation(wb, pane_id, cx, |conversation| {
        conversation.interrupt();
        Vec::new()
    });
}
