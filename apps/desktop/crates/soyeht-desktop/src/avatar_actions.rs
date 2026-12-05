//! What the window does for the avatar panes (ADR 0166, slice 11): once a frame it looks at each
//! avatar pane for the conversation, and it carries out what the conversation asks. The rules are
//! `soyeht_voice::Conversation`'s; the voice loop of the app plugs in through `Workbench::voice`.

use crate::{avatar::pane::AvatarUi, workbench::Workbench};
use gpui::Context;
use soyeht_client::{Command, local_preferences::LocalPreferences};
use soyeht_voice::{Conversation, Look, Step};

/// Looks at every avatar pane: makes the conversation of one that has none, finds its face,
/// and gives the conversation what the pane says now.
pub(crate) fn settle_avatars(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    let selected = wb.state.selected_workspace_id();
    let avatars: Vec<(String, String, String)> = wb
        .state
        .panes()
        .iter()
        .filter_map(|pane| {
            let binding = wb.state.avatar_binding_of(pane)?;
            Some((
                pane.pane_id.clone(),
                pane.workspace_id.clone(),
                binding.avatar_id.clone(),
            ))
        })
        .collect();
    for (pane_id, workspace_id, avatar_id) in avatars {
        ensure_avatar(wb, &pane_id, &workspace_id);
        crate::avatar::pane::load_face(wb, &pane_id, &avatar_id, cx);
        let shown = selected.as_deref() == Some(workspace_id.as_str());
        let Some(conversation) = conversation_of(wb, &pane_id) else {
            continue;
        };
        let mut steps = conversation.borrow_mut().set_stage_shown(shown);
        steps.extend(observe_avatar(wb, &pane_id, &conversation));
        carry_out(wb, &pane_id, steps);
    }
}

fn ensure_avatar(wb: &mut Workbench, pane_id: &str, workspace_id: &str) {
    if wb.panes.get(pane_id).is_some_and(|ui| ui.avatar.is_some()) {
        return;
    }
    let aloud = wb
        .preferences
        .as_deref()
        .is_some_and(|directory| LocalPreferences::load(directory).reads_aloud(workspace_id));
    let conversation = Conversation::new(wb.voice.clone(), aloud);
    wb.panes.of(pane_id).avatar = Some(AvatarUi::new(conversation));
}

pub(crate) fn conversation_of(
    wb: &Workbench,
    pane_id: &str,
) -> Option<std::rc::Rc<std::cell::RefCell<Conversation>>> {
    let ui = wb.panes.get(pane_id)?.avatar.as_ref()?;
    Some(std::rc::Rc::clone(&ui.conversation))
}

fn observe_avatar(
    wb: &Workbench,
    pane_id: &str,
    conversation: &std::cell::RefCell<Conversation>,
) -> Vec<Step> {
    let view = wb.state.agent(pane_id);
    let active = wb
        .state
        .panes()
        .iter()
        .find(|pane| pane.pane_id == pane_id)
        .and_then(|pane| pane.agent.as_ref())
        .and_then(|agent| agent.active_prompt_id.as_deref());
    conversation.borrow_mut().observe(Look {
        messages: view.map_or(&[], |view| view.messages()),
        current: view.is_some_and(soyeht_client::agent::AgentView::is_current),
        active_prompt: active,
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
                // The words of a turn the person spoke are not from the composer: a refusal is
                // the problem line, as for any request.
                wb.send(Command::Prompt {
                    pane_id: pane_id.to_owned(),
                    text,
                    attachments: Vec::new(),
                    typed: None,
                });
            }
            Step::Cancel => wb.cancel_turn(pane_id),
        }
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
