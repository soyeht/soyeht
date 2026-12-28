//! What the person does in an agent pane beyond typing and sending: the queue of waiting
//! messages, the sign-in card, the agent's questions, the subagent rows, earlier messages, and
//! telling the engine about a draft.

use crate::{
    composer_field::{ComposerEvent, ComposerField, new_form_field},
    views::selectable::selected_text,
    workbench::{Workbench, approval::Approval},
};
use gpui::{ClipboardItem, Context, Entity};
use soyeht_client::{
    Command, Connection,
    agent::TAIL,
    cards::elicitation,
    composer::{Submission, returned_text},
    race,
};
use std::time::Instant;

type Cx<'a, 'b> = &'a mut Context<'b, Workbench>;

impl Workbench {
    /// Puts the text selected in a transcript on the clipboard. False when nothing is selected.
    pub(crate) fn copy_transcript(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(text) = selected_text(cx) else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    /// Tells the engine about every composer that holds text, as often as the Mac does, so that a
    /// loop never sends over what the person is typing.
    pub(crate) fn beat_drafts(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let connected = self.state.connection == Connection::Connected;
        let drafts: Vec<(String, bool)> = self
            .panes
            .iter()
            .filter_map(|(pane_id, ui)| {
                let field = ui.field.as_ref()?;
                Some((pane_id.clone(), !field.read(cx).draft().text().is_empty()))
            })
            .collect();
        for (pane_id, has_draft) in drafts {
            if self
                .panes
                .of(&pane_id)
                .draft_beat
                .due(has_draft, connected, now)
            {
                self.send(Command::SetDraft {
                    pane_id,
                    active: true,
                });
            }
        }
    }

    /// The kept drafts, when the machine in view is this computer: only its texts are kept.
    pub(crate) fn drafts_in_view(&mut self) -> Option<&mut soyeht_client::composer::KeptDrafts> {
        self.kept_drafts
            .as_mut()
            .filter(|_| self.machines.in_view_is_local())
    }

    /// Syncs the local engine's open composer fields into `kept_drafts` and writes when due.
    pub(crate) fn sync_kept_drafts(&mut self, cx: &Context<Self>) {
        let now = Instant::now();
        self.record_local_drafts(now, cx);
        if let Some(kept) = self.kept_drafts.as_mut() {
            kept.tick(now);
        }
    }

    /// Writes the local engine's unsent composer drafts at once, on the way to quitting.
    pub(crate) fn flush_kept_drafts(&mut self, cx: &Context<Self>) {
        self.record_local_drafts(Instant::now(), cx);
        if let Some(kept) = self.kept_drafts.as_mut() {
            kept.flush();
        }
    }

    fn record_local_drafts(&mut self, now: Instant, cx: &Context<Self>) {
        let Some(kept) = self.kept_drafts.as_mut() else {
            return;
        };
        let panes = if self.machines.in_view_is_local() {
            Some(&self.panes)
        } else {
            self.machines.parked_local_panes()
        };
        let Some(panes) = panes else {
            return;
        };
        kept.sync(
            panes.iter().filter_map(|(pane_id, ui)| {
                let field = ui.field.as_ref()?;
                Some((pane_id.as_str(), field.read(cx).draft().text()))
            }),
            now,
        );
    }

    pub(crate) fn toggle_subagent(
        &mut self,
        pane_id: &str,
        subagent_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.panes.of(pane_id).open.toggle_subagent(subagent_id);
        cx.notify();
    }

    /// How many messages of an agent's transcript the view draws.
    pub(crate) fn transcript_limit(&self, pane_id: &str) -> usize {
        self.panes.get(pane_id).map_or(TAIL, |ui| ui.window.limit())
    }

    /// "Load earlier messages": draws the messages already held beyond the last ones, and when
    /// all of them are drawn asks the engine for the page before the oldest.
    pub(crate) fn load_earlier(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let Some(view) = self.state.agent(pane_id) else {
            return;
        };
        let request = self.panes.of(pane_id).window.load_earlier(pane_id, view);
        if let Some(request) = request {
            self.send(request);
        }
        cx.notify();
    }

    /// False when the request could not be sent, which the person is shown.
    pub(crate) fn remove_queued(&mut self, pane: &str, prompt: &str, back: Option<String>) -> bool {
        self.send(Command::RemoveQueued {
            pane_id: pane.to_owned(),
            prompt_id: prompt.to_owned(),
            take_back: back,
        })
    }

    /// The person takes a message out of the queue: its text comes back to an empty composer
    /// (`restore_returned_prompts`), so a press that was not meant loses nothing. Another agent's
    /// message is not theirs to edit.
    pub(crate) fn take_back_queued(&mut self, pane: &str, prompt: &str, cx: Cx<'_, '_>) {
        let empty = self.composer_field(pane, cx).read(cx).draft().is_blank();
        let text = self.state.agent(pane).filter(|_| empty).and_then(|view| {
            let mut queue = view.cards.queue.iter();
            let item = queue.find(|item| item.prompt_id == prompt)?;
            item.agent_message.is_none().then(|| item.text.clone())
        });
        self.remove_queued(pane, prompt, text);
    }

    pub(crate) fn resume_queue(&mut self, pane_id: &str) {
        self.send(Command::ResumeQueue {
            pane_id: pane_id.to_owned(),
        });
    }

    pub(crate) fn start_sign_in(
        &mut self,
        pane_id: &str,
        method_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.state.begin_sign_in(pane_id);
        self.send(Command::StartSignIn {
            pane_id: pane_id.to_owned(),
            method_id,
        });
        cx.notify();
    }

    pub(crate) fn cancel_sign_in(&mut self, pane_id: &str) {
        self.send(Command::CancelSignIn {
            pane_id: pane_id.to_owned(),
        });
    }

    pub(crate) fn dismiss_sign_in(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        self.state.dismiss_sign_in_failure(pane_id);
        cx.notify();
    }

    /// The field of an agent's question for `key`, made when first needed. Return in a field
    /// answers the question.
    pub(crate) fn form_field(
        &mut self,
        pane_id: &str,
        request_id: &str,
        key: &str,
        title: &str,
        cx: &mut Context<Self>,
    ) -> Entity<ComposerField> {
        let palette = self.theme.palette();
        let handle = (request_id.to_owned(), key.to_owned());
        let field = match self
            .panes
            .get(pane_id)
            .and_then(|ui| ui.form_fields.get(&handle))
        {
            Some(field) => field.clone(),
            None => {
                let field = new_form_field(palette, cx);
                let (owner, request_id) = (pane_id.to_owned(), request_id.to_owned());
                cx.subscribe(
                    &field,
                    move |this, _, event: &ComposerEvent, cx| match event {
                        ComposerEvent::Submit => {
                            this.answer_elicitation(&owner, &request_id, true, cx)
                        }
                        ComposerEvent::Dismiss => this.close_menu(cx),
                        ComposerEvent::Attach => {}
                    },
                )
                .detach();
                self.panes
                    .of(pane_id)
                    .form_fields
                    .insert(handle, field.clone());
                field
            }
        };
        field.update(cx, |field, _| field.style(palette, title));
        field
    }

    /// Answers the agent's question with what the person typed, or declines it.
    pub(crate) fn answer_elicitation(&mut self, pane: &str, req: &str, ok: bool, cx: Cx<'_, '_>) {
        let open = self
            .state
            .agent(pane)
            .and_then(|view| view.cards.elicitation.as_ref())
            .is_some_and(|open| open.request_id == req);
        if !open {
            return;
        }
        let typed = ok.then(|| {
            self.panes
                .get(pane)
                .into_iter()
                .flat_map(|ui| ui.form_fields.iter())
                .filter(|((request, _), _)| request == req)
                .map(|((_, key), field)| (key.clone(), field.read(cx).draft().text().to_owned()))
                .collect::<Vec<_>>()
        });
        // Declining waits too: the second click would decline the next question.
        let answer = elicitation::response(pane, req, typed);
        self.send_answer(Approval::Elicitation(req.to_owned()), answer, cx);
    }

    /// A card of a pane was drawn. Behind a sheet nobody sees it: its time starts when the sheet
    /// goes, so the second click on the sheet's close button does not fall on the card.
    pub(crate) fn pane_card_shown(&mut self, card: Approval, cx: Cx<'_, '_>) {
        if !self.sheet_is_modal() {
            self.approvals.shown(card, cx.background_executor().now());
        }
    }

    /// Sends the one answer of a card, unless the card has just appeared or was answered already.
    pub(crate) fn send_answer(&mut self, card: Approval, answer: Command, cx: Cx<'_, '_>) {
        let now = cx.background_executor().now();
        if self.approvals.may_answer(&card, now) && self.send(answer) {
            self.approvals.mark_answered(&card);
        }
        cx.notify();
    }

    /// Sends the composer's text to the agent. The text leaves the composer only once the
    /// engine's queue has taken it: a message that could not be sent stays to be sent again. One
    /// the engine then does not take comes back (`restore_returned_prompts`).
    pub(crate) fn submit_prompt(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let Some(field) = self.panes.get(pane_id).and_then(|ui| ui.field.clone()) else {
            return;
        };
        let attachments = self
            .staged(pane_id)
            .map(|staged| staged.items().to_vec())
            .unwrap_or_default();
        let typed = field.read(cx).draft().text().to_owned();
        let command = match self.state.submit_prompt(pane_id, &typed, attachments) {
            Submission::Send(command) => command,
            Submission::Blank => return,
            Submission::Refused => {
                cx.notify();
                return;
            }
        };
        if self.send(command) {
            field.update(cx, |field, cx| field.clear(cx));
            if let Some(kept) = self.drafts_in_view() {
                kept.sent(pane_id, typed, Instant::now());
            }
            if let Some(staged) = self
                .panes
                .get_mut(pane_id)
                .and_then(|ui| ui.staged.as_mut())
            {
                staged.take();
            }
        }
        cx.notify();
    }

    /// Puts back in their composers the messages the engine did not take, with their files, in
    /// front of whatever was typed or attached since (`soyeht_client::composer`).
    pub(crate) fn restore_returned_prompts(&mut self, cx: &mut Context<Self>) {
        let returned = self.state.take_returned_prompts();
        for prompt in returned {
            let field = self.composer_field(&prompt.pane_id, cx);
            let newer = field.read(cx).draft().text().to_owned();
            let text = returned_text(&prompt.typed, &newer);
            field.update(cx, |field, cx| field.replace(&text, cx));
            if let Some(kept) = self.drafts_in_view() {
                kept.returned(&prompt.pane_id, &prompt.typed, &text, Instant::now());
            }
            self.panes
                .of(&prompt.pane_id)
                .staged
                .get_or_insert_default()
                .restore(prompt.attachments);
            cx.notify();
        }
    }

    pub(crate) fn toggle_thought(
        &mut self,
        pane_id: &str,
        message_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.panes.of(pane_id).open.toggle_thought(message_id);
        cx.notify();
    }

    /// "Show more" under a long reply: draws its next page.
    pub(crate) fn show_more_of_reply(
        &mut self,
        (pane_id, message): (&str, &str),
        cx: &mut Context<Self>,
    ) {
        self.panes.of(pane_id).open.show_more_of_reply(message);
        cx.notify();
    }

    pub(crate) fn cancel_turn(&mut self, pane_id: &str) {
        self.send(Command::Cancel {
            pane_id: pane_id.to_owned(),
        });
    }

    pub(crate) fn set_config(
        &mut self,
        pane_id: &str,
        config_id: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(change) = self.state.config_change(pane_id, config_id, value) {
            self.send(change);
        }
        self.close_menu(cx);
        cx.notify();
    }

    pub(crate) fn answer_permission(&mut self, pane: &str, req: &str, opt: &str, cx: Cx<'_, '_>) {
        let open = self
            .state
            .agent(pane)
            .and_then(|view| view.permission.as_ref())
            .or_else(|| self.state.web_permission(pane))
            .is_some_and(|open| open.request_id == req);
        if open {
            let answer = Command::AnswerPermission {
                pane_id: pane.to_owned(),
                request_id: req.to_owned(),
                option_id: opt.to_owned(),
            };
            self.send_answer(Approval::Permission(req.to_owned()), answer, cx);
        }
    }
}

impl Workbench {
    /// The race popover of `pane_id` has just opened on what the composer holds now.
    pub(crate) fn begin_race(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let prompt = self
            .panes
            .get(pane_id)
            .and_then(|ui| ui.field.clone())
            .map(|field| field.read(cx).draft().text().to_owned())
            .unwrap_or_default();
        self.race.begin(pane_id, prompt);
        self.send(Command::LoadHarnesses { rescan: false });
    }

    /// Starts the race: one task for each harness chosen, each dispatched to a pane and a
    /// worktree of its own. The composer's text goes with them.
    pub(crate) fn start_race(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let Some((prompt, chosen)) = self
            .race
            .choices(pane_id)
            .map(|(prompt, chosen)| (prompt.to_owned(), chosen.to_vec()))
        else {
            return;
        };
        let Some(workspace_id) = self
            .state
            .pane(pane_id)
            .map(|pane| pane.workspace_id.clone())
        else {
            return;
        };
        let harnesses: Vec<_> = race::candidates(self.state.harnesses())
            .into_iter()
            .filter(|harness| chosen.contains(&harness.id))
            .collect();
        if !race::can_start(&prompt, harnesses.len()) {
            return;
        }
        for task in race::tasks(&workspace_id, &prompt, &harnesses) {
            let ticket = self.next_ticket();
            self.send(Command::CreateTask {
                task: Box::new(task),
                ticket,
            });
        }
        if let Some(field) = self.panes.get(pane_id).and_then(|ui| ui.field.clone()) {
            field.update(cx, |field, cx| field.clear(cx));
        }
        self.race.end();
        self.close_menu(cx);
        cx.notify();
    }

    /// The answer to the question "Keep this one" asked: the other tasks of the race are
    /// cancelled, and their panes close as the engine confirms.
    pub(crate) fn answer_keep_race(&mut self, pane_id: &str, keep: bool, cx: &mut Context<Self>) {
        self.race.answered();
        if keep && let Some(plan) = self.state.race_keep_plan(pane_id) {
            for command in self.state.keep_race(&plan) {
                self.send_telling(command);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use crate::workbench::machines::testing;
    use gpui::{Focusable, TestAppContext};

    #[gpui::test]
    fn elicitation_fields_are_tab_stops(cx: &mut TestAppContext) {
        let workbench = testing::agent_window(cx);
        workbench.update(cx, |this, cx| {
            let first = this.form_field("t", "req-1", "a", "First", cx);
            let second = this.form_field("t", "req-1", "b", "Second", cx);
            assert!(first.focus_handle(cx).tab_stop);
            assert!(second.focus_handle(cx).tab_stop);
        });
    }
}
