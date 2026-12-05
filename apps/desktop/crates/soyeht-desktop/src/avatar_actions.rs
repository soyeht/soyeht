//! What the window does for the avatar panes (ADR 0166, slice 11): once a frame it looks at each
//! avatar pane for the conversation, and it carries out what the conversation asks. The rules are
//! `soyeht_voice::Conversation`'s; the voice loop of the app plugs in through `Workbench::voice`.

use crate::{avatar::pane::AvatarUi, workbench::Workbench};
use gpui::Context;
use soyeht_client::{Command, local_preferences::LocalPreferences};
use soyeht_voice::{Conversation, Look, Step};

impl Workbench {
    /// Looks at every avatar pane: makes the conversation of one that has none, finds its face,
    /// and gives the conversation what the pane says now.
    pub(crate) fn settle_avatars(&mut self, cx: &mut Context<Self>) {
        let selected = self.state.selected_workspace_id();
        let avatars: Vec<(String, String, String)> = self
            .state
            .panes()
            .iter()
            .filter_map(|pane| {
                let binding = self.state.avatar_binding_of(pane)?;
                Some((
                    pane.pane_id.clone(),
                    pane.workspace_id.clone(),
                    binding.avatar_id.clone(),
                ))
            })
            .collect();
        for (pane_id, workspace_id, avatar_id) in avatars {
            self.ensure_avatar(&pane_id, &workspace_id);
            self.load_face(&pane_id, &avatar_id, cx);
            let shown = selected.as_deref() == Some(workspace_id.as_str());
            let Some(conversation) = self.conversation_of(&pane_id) else {
                continue;
            };
            let mut steps = conversation.borrow_mut().set_stage_shown(shown);
            steps.extend(self.observe_avatar(&pane_id, &conversation));
            self.carry_out(&pane_id, steps);
        }
    }

    fn ensure_avatar(&mut self, pane_id: &str, workspace_id: &str) {
        if self
            .panes
            .get(pane_id)
            .is_some_and(|ui| ui.avatar.is_some())
        {
            return;
        }
        let aloud = self
            .preferences
            .as_deref()
            .is_some_and(|directory| LocalPreferences::load(directory).reads_aloud(workspace_id));
        let conversation = Conversation::new(self.voice.clone(), aloud);
        self.panes.of(pane_id).avatar = Some(AvatarUi::new(conversation));
    }

    pub(crate) fn conversation_of(
        &self,
        pane_id: &str,
    ) -> Option<std::rc::Rc<std::cell::RefCell<Conversation>>> {
        let ui = self.panes.get(pane_id)?.avatar.as_ref()?;
        Some(std::rc::Rc::clone(&ui.conversation))
    }

    fn observe_avatar(
        &self,
        pane_id: &str,
        conversation: &std::cell::RefCell<Conversation>,
    ) -> Vec<Step> {
        let view = self.state.agent(pane_id);
        let active = self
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
    fn carry_out(&mut self, pane_id: &str, steps: Vec<Step>) {
        for step in steps {
            match step {
                Step::Follow(on) => {
                    if let Some(command) = self.state.follow_agent(pane_id, on) {
                        self.send(command);
                    }
                }
                Step::Send(text) => {
                    // The words of a turn the person spoke are not from the composer: a refusal is
                    // the problem line, as for any request.
                    self.send(Command::Prompt {
                        pane_id: pane_id.to_owned(),
                        text,
                        attachments: Vec::new(),
                        typed: None,
                    });
                }
                Step::Cancel => self.cancel_turn(pane_id),
            }
        }
    }

    /// The microphone button.
    pub(crate) fn toggle_avatar_voice(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation_of(pane_id) else {
            return;
        };
        let steps = conversation.borrow_mut().toggle_voice();
        self.carry_out(pane_id, steps);
        cx.notify();
    }

    /// The speaker button: remembered for the workspace on this device.
    pub(crate) fn toggle_read_aloud(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation_of(pane_id) else {
            return;
        };
        let on = !conversation.borrow().speak_replies();
        let steps = conversation.borrow_mut().set_speak_replies(on);
        self.carry_out(pane_id, steps);
        if let (Some(directory), Some(pane)) = (
            self.preferences.as_deref(),
            self.state
                .panes()
                .iter()
                .find(|pane| pane.pane_id == pane_id),
        ) && let Err(error) = LocalPreferences::change(directory, |saved| {
            saved.set_reads_aloud(&pane.workspace_id, on);
        }) {
            soyeht_platform::log::failure("desktop.read_aloud_not_saved", &error);
        }
        cx.notify();
    }

    /// A click on the stage stops the avatar speaking.
    pub(crate) fn interrupt_avatar(&mut self, pane_id: &str) {
        if let Some(conversation) = self.conversation_of(pane_id) {
            conversation.borrow_mut().interrupt();
        }
    }
}
