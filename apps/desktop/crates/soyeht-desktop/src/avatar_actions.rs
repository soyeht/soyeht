//! What the window does for the avatar panes (ADR 0166, slice 11): once a frame it looks at each
//! avatar pane for the conversation, and it carries out what the conversation asks. The rules are
//! `soyeht_voice::Conversation`'s; the voice session of the app plugs in through `Workbench::voice`.

use crate::{avatar::pane::AvatarUi, workbench::Workbench};
use gpui::Context;
use soyeht_client::{
    Command, Event, composer::ReturnedPrompt, local_preferences::LocalPreferences,
};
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
            Some(Found {
                pane_id: pane.pane_id.clone(),
                workspace_id: pane.workspace_id.clone(),
                avatar_id: binding.avatar_id.clone(),
                config: wb.state.avatar_voice_of(pane)?,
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
    // A pane that stopped being an avatar pane lets go of its agent's conversation as well.
    for dropped in wb.panes.forget_avatars_except(&keep) {
        carry_out(wb, &dropped, vec![Step::Follow(false)], cx);
    }
    for avatar in &found {
        ensure_avatar(wb, avatar, cx);
        crate::avatar::pane::load_face(wb, &avatar.pane_id, &avatar.avatar_id, cx);
        let shown = selected.as_deref() == Some(avatar.workspace_id.as_str());
        let Some(conversation) = conversation_of(wb, &avatar.pane_id) else {
            continue;
        };
        // What the stage being shown asks (to follow the pane) is done before the look: the
        // look must see the view as the follow left it, not current until its page has landed.
        let steps = conversation.borrow_mut().set_stage_shown(shown);
        carry_out(wb, &avatar.pane_id, steps, cx);
        let steps = observe_avatar(wb, avatar, &conversation);
        carry_out(wb, &avatar.pane_id, steps, cx);
    }
}

/// The pane's avatar, made when it has none and again when the pane has another avatar now.
fn ensure_avatar(wb: &mut Workbench, avatar: &Found, cx: &mut Context<Workbench>) {
    let current = wb
        .panes
        .get(&avatar.pane_id)
        .and_then(|ui| ui.avatar.as_ref());
    if current.is_some_and(|held| held.avatar_id == avatar.avatar_id) {
        return;
    }
    let replacing = current.is_some();
    let aloud = wb.preferences.as_deref().is_some_and(|directory| {
        LocalPreferences::load(directory).reads_aloud(&avatar.workspace_id)
    });
    let conversation = Conversation::new(wb.voice.clone(), wb.avatar_wake(), aloud);
    // The old one, for another avatar, is dropped here and its voice stops; its follow of the
    // agent ends with it, so the new one's begins with a read of its own.
    if replacing {
        carry_out(wb, &avatar.pane_id, vec![Step::Follow(false)], cx);
    }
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
        epoch: view.map_or(0, soyeht_client::agent::AgentView::read_epoch),
        active_prompt: active,
        config: &avatar.config,
    })
}

/// Does what the conversation asked of the window.
fn carry_out(wb: &mut Workbench, pane_id: &str, steps: Vec<Step>, cx: &mut Context<Workbench>) {
    for step in steps {
        match step {
            Step::Follow(on) => {
                if let Some(command) = wb.state.follow_agent(pane_id, on) {
                    wb.send_telling(command);
                }
            }
            Step::Send { text, spoken } => {
                // What the person said, as typed: an engine that does not take it gives it back
                // to the composer, and the conversation is told when it does (`Workbench::apply`).
                // A request the window cannot even queue comes back the same way.
                let queued = wb.send(Command::Prompt {
                    pane_id: pane_id.to_owned(),
                    text,
                    attachments: Vec::new(),
                    typed: Some(spoken.clone()),
                });
                if !queued {
                    wb.apply(
                        vec![Event::PromptReturned(ReturnedPrompt {
                            pane_id: pane_id.to_owned(),
                            typed: spoken,
                            attachments: Vec::new(),
                        })],
                        cx,
                    );
                }
            }
            Step::Cancel => wb.cancel_turn(pane_id),
            Step::Remove(prompt_id) => {
                if !wb.remove_queued(pane_id, &prompt_id) {
                    removal_failed(wb, pane_id, &prompt_id);
                }
            }
        }
    }
}

/// The engine did not take what `typed` holds, for `pane_id`: a conversation that sent it as a turn
/// the person spoke is told, and ends its wait.
pub(crate) fn prompt_returned(wb: &Workbench, pane_id: &str, typed: &str) {
    if let Some(conversation) = conversation_of(wb, pane_id) {
        conversation.borrow_mut().turn_refused(typed);
    }
}

/// The engine took what `typed` holds, for `pane_id`, as `prompt_id`: a conversation that sent it
/// as a turn the person spoke can take it out of the queue while it waits.
pub(crate) fn prompt_taken(wb: &Workbench, pane_id: &str, typed: &str, prompt_id: &str) {
    if let Some(conversation) = conversation_of(wb, pane_id) {
        conversation.borrow_mut().turn_taken(typed, prompt_id);
    }
}

/// The request to take `prompt_id` out of the queue failed, which the person is shown.
pub(crate) fn removal_failed(wb: &Workbench, pane_id: &str, prompt_id: &str) {
    if let Some(conversation) = conversation_of(wb, pane_id) {
        conversation.borrow_mut().removal_failed(prompt_id);
    }
}

/// What a voice session calls, from any thread, to have the window look again: it asks through a
/// channel of room for one look, since one look sees everything that happened before it.
pub(crate) fn wake_of(asked: async_channel::Sender<()>) -> soyeht_voice::Wake {
    std::sync::Arc::new(move || {
        if asked.try_send(()).is_err() {
            // A look is already asked for, or the window is gone: nothing to add.
        }
    })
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
    carry_out(wb, pane_id, steps, cx);
    cx.notify();
}

/// The settings button of the strip: the avatar screen of the pane's workspace.
pub(crate) fn open_avatar_settings_of(
    wb: &mut Workbench,
    pane_id: &str,
    cx: &mut Context<Workbench>,
) {
    let workspace = wb
        .state
        .panes()
        .iter()
        .find(|pane| pane.pane_id == pane_id)
        .map(|pane| pane.workspace_id.clone());
    if let Some(workspace_id) = workspace {
        crate::avatar_settings_ui::open(wb, &workspace_id, cx);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wake_from_another_thread_asks_for_one_look_and_never_blocks() {
        let (asked, looks) = async_channel::bounded::<()>(1);
        let wake = wake_of(asked);
        let there = std::sync::Arc::clone(&wake);
        std::thread::spawn(move || {
            // Many calls, a channel of room for one: none of them waits.
            for _ in 0..5 {
                there();
            }
        })
        .join()
        .unwrap();
        wake();
        assert_eq!(looks.try_recv(), Ok(()));
        assert!(looks.try_recv().is_err());
    }
}
