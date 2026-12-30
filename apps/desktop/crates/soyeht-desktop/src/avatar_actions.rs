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

/// The `(pane_id, avatar_id)` pairs whose faces should be loaded now: only those in `selected`.
fn faces_to_load<'a>(
    selected: Option<&str>,
    panes: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>,
) -> Vec<(&'a str, &'a str)> {
    panes
        .into_iter()
        .filter_map(|(pane_id, workspace_id, avatar_id)| {
            (selected == Some(workspace_id)).then_some((pane_id, avatar_id))
        })
        .collect()
}

/// Looks at every avatar pane: makes the conversation of one that has none (or has it for another
/// avatar), drops those of panes that are no longer avatar panes, finds the selected workspace's
/// face, and gives each conversation what its pane says now.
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
    }
    let to_load = faces_to_load(
        selected.as_deref(),
        found.iter().map(|a| {
            (
                a.pane_id.as_str(),
                a.workspace_id.as_str(),
                a.avatar_id.as_str(),
            )
        }),
    );
    for (pane_id, avatar_id) in to_load {
        crate::avatar::pane::load_face(wb, pane_id, avatar_id, cx);
    }
    let talks: Vec<_> = found
        .iter()
        .filter_map(|avatar| Some((avatar, conversation_of(wb, &avatar.pane_id)?)))
        .collect();
    let any_voice_on = talks.iter().any(|(_, talk)| talk.borrow().voice_on());
    // Set stage visibility first so a hidden workspace stops reading aloud before the newly
    // selected one starts, and reading aloud stays muted while another workspace listens.
    for (avatar, conversation) in &talks {
        let shown = selected.as_deref() == Some(avatar.workspace_id.as_str())
            && (!any_voice_on || conversation.borrow().voice_on());
        let steps = conversation.borrow_mut().set_stage_shown(shown);
        carry_out(wb, &avatar.pane_id, steps, cx);
    }
    for (avatar, conversation) in &talks {
        let was_aloud = conversation.borrow().speak_replies();
        let steps = observe_avatar(wb, avatar, conversation);
        if was_aloud && !conversation.borrow().speak_replies() {
            save_read_aloud(wb, &avatar.workspace_id, false);
        }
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
    let agent = wb
        .state
        .panes()
        .iter()
        .find(|pane| pane.pane_id == avatar.pane_id)
        .and_then(|pane| pane.agent.as_ref());
    let active = agent.and_then(|agent| agent.active_prompt_id.as_deref());
    let queued = agent.is_some_and(|agent| !agent.queue.is_empty());
    conversation.borrow_mut().observe(Look {
        messages: view.map_or(&[], |view| view.messages()),
        current: view.is_some_and(soyeht_client::agent::AgentView::is_current),
        epoch: view.map_or(0, soyeht_client::agent::AgentView::read_epoch),
        active_prompt: active,
        queued_prompts: queued,
        awaiting_answer: view.is_some_and(soyeht_client::attention::waits),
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
                if !wb.remove_queued(pane_id, &prompt_id, None) {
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
    if let Some(workspace_id) = workspace_of(wb, pane_id) {
        crate::avatar_settings_ui::open(wb, &workspace_id, cx);
    }
}

/// Turns off voice on every pane other than `keep`, returning what the window must do for each.
fn silence_other_voices(
    keep: &str,
    conversations: impl IntoIterator<Item = (String, Rc<RefCell<Conversation>>)>,
) -> Vec<(String, Vec<Step>)> {
    let mut out = Vec::new();
    for (pane_id, conversation) in conversations {
        if pane_id == keep || !conversation.borrow().voice_on() {
            continue;
        }
        let steps = conversation.borrow_mut().toggle_voice();
        out.push((pane_id, steps));
    }
    out
}

fn silence_others(wb: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    let talks: Vec<_> = wb
        .state
        .panes()
        .iter()
        .filter_map(|pane| {
            let conversation = conversation_of(wb, &pane.pane_id)?;
            Some((pane.pane_id.clone(), conversation))
        })
        .collect();
    for (other, steps) in silence_other_voices(pane_id, talks) {
        carry_out(wb, &other, steps, cx);
    }
}

fn workspace_of(wb: &Workbench, pane_id: &str) -> Option<String> {
    let mut panes = wb.state.panes().iter();
    let pane = panes.find(|pane| pane.pane_id == pane_id)?;
    Some(pane.workspace_id.clone())
}

fn save_read_aloud(wb: &Workbench, workspace_id: &str, chosen: bool) {
    if let Some(directory) = wb.preferences.as_deref()
        && let Err(error) = LocalPreferences::change(directory, |saved| {
            saved.set_reads_aloud(workspace_id, chosen);
        })
    {
        soyeht_platform::log::failure("desktop.read_aloud_not_saved", &error);
    }
}

/// The microphone button. Only one voice runs in the window: turning one on ends any other.
pub(crate) fn toggle_avatar_voice(wb: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    let turning_on = conversation_of(wb, pane_id)
        .is_some_and(|c| !c.borrow().voice_on() && c.borrow().can_talk());
    if turning_on {
        silence_others(wb, pane_id, cx);
    }
    with_conversation(wb, pane_id, cx, Conversation::toggle_voice);
}

/// The speaker button: remembered for the workspace on this device.
pub(crate) fn toggle_read_aloud(wb: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    let turning_on = conversation_of(wb, pane_id).is_some_and(|c| !c.borrow().speak_replies());
    if turning_on {
        silence_others(wb, pane_id, cx);
    }
    let mut chosen = false;
    with_conversation(wb, pane_id, cx, |conversation| {
        chosen = !conversation.speak_replies();
        conversation.set_speak_replies(chosen)
    });
    if let Some(workspace_id) = workspace_of(wb, pane_id) {
        save_read_aloud(wb, &workspace_id, chosen);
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

    #[test]
    fn turning_voice_on_in_one_pane_turns_it_off_in_another_and_keeps_reading_aloud() {
        let factory: soyeht_voice::SessionFactory =
            Rc::new(|_, _| Box::new(soyeht_voice::RefusedSession(String::new())));
        let wake: soyeht_voice::Wake = std::sync::Arc::new(|| {});
        let a = Rc::new(RefCell::new(Conversation::new(
            Some(Rc::clone(&factory)),
            std::sync::Arc::clone(&wake),
            true,
        )));
        let b = Rc::new(RefCell::new(Conversation::new(Some(factory), wake, false)));
        a.borrow_mut().toggle_voice();
        assert!(a.borrow().voice_on() && a.borrow().speak_replies());
        let silenced =
            silence_other_voices("b", [("a".to_owned(), Rc::clone(&a)), ("b".to_owned(), b)]);
        assert_eq!(silenced, [("a".to_owned(), vec![Step::Follow(false)])]);
        assert!(!a.borrow().voice_on());
        assert!(a.borrow().speak_replies());
    }

    #[test]
    fn only_the_selected_workspace_loads_its_face_and_switching_loads_the_next() {
        let panes = [("p1", "w1", "a1"), ("p2", "w2", "a2"), ("p3", "w3", "a3")];
        assert_eq!(faces_to_load(Some("w1"), panes), [("p1", "a1")]);
        assert_eq!(faces_to_load(Some("w2"), panes), [("p2", "a2")]);
        assert!(faces_to_load(None, panes).is_empty());
    }
}
