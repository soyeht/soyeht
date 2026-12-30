//! What the window keeps for each agent pane besides what the engine says about it: the message
//! line, the scroll positions, the files waiting to be sent, the panel half filled in, and which
//! thoughts and subagents the person has opened. All of it hangs off one `PaneUi` per pane, so a
//! pane that closes takes its interface state with it in one step, and a new kind of state has
//! no list to remember.

use crate::{
    composer_field::{ComposerEvent, ComposerField, new_field},
    editor_ui::EditorUi,
    loop_form::LoopForm,
    views::{ConflictKeys, Replies},
    workbench::Workbench,
    writing_ui::WritingUi,
};
use gpui::{Context, Entity, FocusHandle, ScrollHandle};
use soyeht_client::{
    State, account,
    agent::{disclosure::Disclosures, window::TranscriptWindow},
    attachments::Staged,
    composer::DraftBeat,
    pane_close::Closing,
    pane_reset, slash,
    text_input::keys::Completion,
    transcript_rows::Rows,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[derive(Default)]
pub(crate) struct PaneUi {
    /// The message line of the pane's composer, made when first needed.
    pub field: Option<Entity<ComposerField>>,
    /// The scroll of the transcript and how many messages it had when last laid out, to follow
    /// the newest while it grows.
    pub transcript: Option<(ScrollHandle, usize)>,
    /// What the rows of the transcript were laid out at, so that a long one builds only the rows
    /// near the viewport.
    pub rows: Rc<RefCell<Rows>>,
    /// The sideways scroll of the composer's chip strip.
    pub chip_scroll: ScrollHandle,
    /// The sideways scroll of the composer's attachment chips.
    pub attachment_scroll: ScrollHandle,
    /// How many messages of the transcript are drawn.
    pub window: TranscriptWindow,
    /// The files attached to the pane's next message, with the latest refusal.
    pub staged: Option<Staged>,
    /// The composer's "/" list: which row is chosen and which query it was closed for.
    pub slash: slash::List,
    /// The vertical scroll of the composer's "/" list.
    pub slash_scroll: ScrollHandle,
    /// The row last scrolled into view in the "/" list.
    pub slash_scrolled: Option<usize>,
    /// The top of the composer card in window coordinates, for sizing the "/" list above it.
    pub composer_top: Option<f32>,
    /// The vertical scroll of the pane's permission card body.
    pub permission_scroll: ScrollHandle,
    /// The id of the permission request last drawn, and the scroll of each of its wells.
    pub permission_wells: (String, HashMap<String, ScrollHandle>),
    /// The loop panel the pane is editing.
    pub loop_form: Option<LoopForm>,
    /// When the composer's draft was last announced to the engine.
    pub draft_beat: DraftBeat,
    /// The thoughts, subagent rows and reply pages the person has opened.
    pub open: Disclosures,
    /// The fields of the questions the agent asks, by request and field.
    pub form_fields: HashMap<(String, String), Entity<ComposerField>>,
    /// What an editor pane keeps: the scroll, the find bar, the tabs' and the panel's scroll.
    pub editor: EditorUi,
    /// What a terminal pane keeps: where its screen is, a drag, the address under the pointer.
    pub terminal: crate::terminal_input::TerminalUi,
    /// What a text pane keeps: the field that holds the text and its scroll.
    pub writing: WritingUi,
    /// The keyboard handles of the choices of a conflict, made when its banner is first drawn.
    pub conflict_keys: Option<ConflictKeys>,
    /// The keyboard handles of an agent pane's controls, made when first needed.
    pub agent_keys: Option<crate::agent_keys::PaneKeys>,
    /// The keyboard handles of a pane's close/start-over/sign-out question strip.
    pub strip_keys: Option<crate::agent_keys::StripKeys>,
    /// Closing the pane waits for the person's answer to this question.
    pub closing: Option<Closing>,
    /// Yes to that question loses edits the engine does not have.
    pub closing_loses: bool,
    /// Starting the pane's conversation over waits for the person's answer.
    pub starting_over: bool,
    /// Signing the pane's agent out waits for the person's answer.
    pub signing_out: bool,
    /// What a web pane keeps: the page on screen and the address line.
    pub web: WebUi,
    /// The conversation and the face of the pane when it is its workspace's avatar.
    pub avatar: Option<crate::avatar::pane::AvatarUi>,
    /// The size of the pane's body as the last frame laid it out, which decides the side the
    /// avatar is on.
    pub body: Option<(f32, f32)>,
}

/// What a question under a pane's header asks about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asked {
    Close,
    StartOver,
    SignOut,
}

/// What the window keeps of a web pane besides the page itself.
#[derive(Default)]
pub(crate) struct WebUi {
    pub surface: Option<Entity<crate::web_surface::WebSurface>>,
    pub address: Option<Entity<ComposerField>>,
    /// The address the line was last set to, to tell the person's own edit from the page's.
    pub shown: String,
}

impl PaneUi {
    /// Drops what refers to messages and requests the pane no longer holds.
    fn forget_gone(&mut self, state: &State, pane_id: &str) {
        let Some(view) = state.agent(pane_id) else {
            return;
        };
        self.form_fields.retain(|(request, _), _| {
            view.cards
                .elicitation
                .as_ref()
                .is_some_and(|open| &open.request_id == request)
        });
        self.open.forget_gone(view);
    }
}

impl PaneUi {
    /// The question the pane waits on, and what asked it. Closing comes first: it takes the pane
    /// with it.
    pub fn question(&self) -> Option<(Closing, Asked)> {
        if let Some(closing) = &self.closing {
            return Some((closing.clone(), Asked::Close));
        }
        if self.starting_over {
            return Some((pane_reset::confirmation(), Asked::StartOver));
        }
        self.signing_out
            .then(|| (account::sign_out_question(), Asked::SignOut))
    }
}

/// The `PaneUi` of every pane that has one.
#[derive(Default)]
pub(crate) struct PaneUis(HashMap<String, PaneUi>);

impl PaneUis {
    pub fn get(&self, pane_id: &str) -> Option<&PaneUi> {
        self.0.get(pane_id)
    }

    pub fn get_mut(&mut self, pane_id: &str) -> Option<&mut PaneUi> {
        self.0.get_mut(pane_id)
    }

    /// The pane whose conflict has the button of `handle`.
    pub fn with_conflict_key(&self, handle: &FocusHandle) -> Option<&str> {
        self.0.iter().find_map(|(pane_id, ui)| {
            ui.conflict_keys
                .as_ref()
                .is_some_and(|keys| keys.has(handle))
                .then_some(pane_id.as_str())
        })
    }

    pub fn thought_is_open(&self, pane_id: &str, message_id: &str) -> bool {
        self.get(pane_id)
            .is_some_and(|ui| ui.open.thought_is_open(message_id))
    }

    /// The pages of the reply `message_id` that are drawn: the first, until the person asks for more.
    pub fn reply_pages(&self, pane_id: &str, message_id: &str) -> usize {
        self.get(pane_id)
            .map_or(1, |ui| ui.open.reply_pages(message_id))
    }

    pub fn subagent_is_open(&self, pane_id: &str, subagent_id: &str) -> bool {
        self.get(pane_id)
            .is_some_and(|ui| ui.open.subagent_is_open(subagent_id))
    }

    /// The pane's state, made when first needed.
    pub fn of(&mut self, pane_id: &str) -> &mut PaneUi {
        self.0.entry(pane_id.to_owned()).or_default()
    }

    /// Drops the avatar of every pane that is not one of `keep`, and says which it dropped: a pane
    /// that stopped being its workspace's avatar pane takes its voice with it, and the agent it
    /// followed is let go.
    pub fn forget_avatars_except(&mut self, keep: &std::collections::HashSet<&str>) -> Vec<String> {
        let mut dropped = Vec::new();
        for (pane_id, ui) in &mut self.0 {
            if ui.avatar.is_some() && !keep.contains(pane_id.as_str()) {
                ui.avatar = None;
                dropped.push(pane_id.clone());
            }
        }
        dropped
    }

    /// The package of `avatar_id` on this device changed: the panes that draw it read it again.
    pub fn face_changed(&mut self, avatar_id: &str) {
        for avatar in self.0.values_mut().filter_map(|ui| ui.avatar.as_mut()) {
            if avatar.avatar_id == avatar_id {
                avatar.face = crate::avatar::pane::FaceSource::Unasked;
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &PaneUi)> {
        self.0.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&String, &mut PaneUi)> {
        self.0.iter_mut()
    }

    /// Clears any in-flight loop submission across panes when the connection resets.
    pub fn clear_loop_submitting(&mut self) {
        for form in self.0.values_mut().filter_map(|ui| ui.loop_form.as_mut()) {
            form.submitting = None;
        }
    }

    /// Drops the state of panes that are gone, with the parse of their Markdown preview, and of
    /// messages and requests that are.
    pub fn forget_closed(&mut self, state: &State, markdown: &mut Replies) {
        self.0.retain(|pane_id, _| {
            let open = state.panes().iter().any(|pane| &pane.pane_id == pane_id);
            if !open {
                markdown.forget_preview(pane_id);
            }
            open
        });
        for (pane_id, ui) in &mut self.0 {
            ui.forget_gone(state, pane_id);
        }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// What each workspace's editor place keeps of its project panel.
#[derive(Default)]
pub(crate) struct ProjectPanels {
    /// The scroll of the project panel of each workspace's editor place that has no file open.
    pub(crate) tree_scroll: HashMap<String, ScrollHandle>,
}

impl Workbench {
    /// Drops what is kept per pane for panes that are gone, and per message for messages that are.
    pub(crate) fn forget_closed_panes(&mut self) {
        self.panes.forget_closed(&self.state, &mut self.markdown);
        if self.machines.in_view_is_local()
            && self.state.connection == soyeht_client::Connection::Connected
            && let Some(kept) = self.kept_drafts.as_mut()
        {
            kept.prune(
                self.state.panes().iter().map(|pane| pane.pane_id.as_str()),
                std::time::Instant::now(),
            );
        }
        self.state.forget_closed_panels();
        let open = |id: &String| {
            self.state
                .workspaces()
                .iter()
                .any(|workspace| &workspace.workspace_id == id)
        };
        let scrolls: HashMap<String, ScrollHandle> = self
            .panels
            .tree_scroll
            .iter()
            .filter(|(id, _)| open(id))
            .map(|(id, handle)| (id.clone(), handle.clone()))
            .collect();
        self.panels.tree_scroll = scrolls;
    }

    /// The message line of an agent's composer, made when first needed.
    pub(crate) fn composer_field(
        &mut self,
        pane_id: &str,
        cx: &mut Context<Self>,
    ) -> Entity<ComposerField> {
        if let Some(field) = self.panes.get(pane_id).and_then(|ui| ui.field.as_ref()) {
            return field.clone();
        }
        let field = new_field(self.theme.palette(), cx);
        field.update(cx, |field, _| field.allow_attachments());
        let owner = pane_id.to_owned();
        cx.subscribe(
            &field,
            move |this, _, event: &ComposerEvent, cx| match event {
                ComposerEvent::Submit => this.submit_prompt(&owner, cx),
                ComposerEvent::Dismiss => this.dismiss_composer(&owner, cx),
                ComposerEvent::Attach => {
                    if let Some(item) = cx.read_from_clipboard() {
                        this.paste_into_composer(&owner, &item, cx);
                    }
                }
            },
        )
        .detach();
        let owner = pane_id.to_owned();
        cx.subscribe(&field, move |this, _, event: &Completion, cx| {
            this.complete_slash(&owner, *event, cx)
        })
        .detach();
        if self.machines.in_view_is_local()
            && let Some(text) = self
                .kept_drafts
                .as_mut()
                .and_then(|kept| kept.take_restored(pane_id))
        {
            field.update(cx, |field, cx| field.replace(&text, cx));
        }
        self.panes.of(pane_id).field = Some(field.clone());
        field
    }

    /// The sideways scroll of an agent composer's chip strip, made when first needed.
    pub(crate) fn chip_scroll(&mut self, pane_id: &str) -> ScrollHandle {
        self.panes.of(pane_id).chip_scroll.clone()
    }

    /// The sideways scroll of an agent composer's attachment chips, made when first needed.
    pub(crate) fn attachment_scroll(&mut self, pane_id: &str) -> ScrollHandle {
        self.panes.of(pane_id).attachment_scroll.clone()
    }

    /// The scroll state of an agent's transcript, following the newest message while it grows;
    /// true when this frame scrolls it to the newest.
    pub(crate) fn transcript_scroll(
        &mut self,
        pane_id: &str,
        messages: usize,
    ) -> (ScrollHandle, bool) {
        let (handle, seen) = self
            .panes
            .of(pane_id)
            .transcript
            .get_or_insert_with(|| (ScrollHandle::new(), 0));
        let follows = *seen != messages;
        if follows {
            *seen = messages;
            handle.scroll_to_bottom();
        }
        (handle.clone(), follows)
    }

    /// What the rows of an agent's transcript measured, made when first needed.
    pub(crate) fn transcript_rows(&mut self, pane_id: &str) -> Rc<RefCell<Rows>> {
        self.panes.of(pane_id).rows.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use soyeht_client::{Event, Snapshot};

    fn state_with(agents: &[&str]) -> State {
        let pane = |id: &str| {
            json!({
                "paneId": id, "workspaceId": "w", "name": id, "cwd": "/work", "mode": "agent",
                "state": "idle", "source": "none", "confidence": 0.0, "phrase": "",
                "generation": 1, "cols": 80, "rows": 24, "record": false,
                "agent": {
                    "harness": "worker-harness", "version": "1", "fingerprint": "f", "options": [],
                    "authMethods": [], "queue": [], "draft": false, "role": "worker"
                }
            })
        };
        let snapshot = Snapshot {
            workspaces: vec![
                serde_json::from_value(
                    json!({"workspaceId": "w", "name": "w", "path": "/work", "layout": {}}),
                )
                .unwrap(),
            ],
            panes: agents
                .iter()
                .map(|id| serde_json::from_value(pane(id)).unwrap())
                .collect(),
            focus: None,
            cursor: 1,
            ..Snapshot::default()
        };
        let mut state = State::default();
        state.apply(Event::Connected(snapshot));
        state
    }

    /// Fills every field of a `PaneUi` that does not need a window. Written as a struct
    /// expression with no `..Default::default()`, so a field added to `PaneUi` fails to compile
    /// here until the test fills it too.
    fn used() -> PaneUi {
        PaneUi {
            field: None,
            transcript: Some((ScrollHandle::new(), 3)),
            rows: Rc::default(),
            chip_scroll: ScrollHandle::new(),
            attachment_scroll: ScrollHandle::new(),
            window: {
                let mut window = TranscriptWindow::default();
                window.reveal_page();
                window
            },
            staged: Some(Staged::default()),
            slash: slash::List::default(),
            slash_scroll: ScrollHandle::new(),
            slash_scrolled: Some(0),
            composer_top: Some(200.0),
            permission_scroll: ScrollHandle::new(),
            permission_wells: Default::default(),
            loop_form: None,
            draft_beat: DraftBeat::default(),
            open: {
                let mut open = Disclosures::default();
                open.toggle_thought("thought");
                open.show_more_of_reply("reply");
                open.toggle_subagent("subagent");
                open
            },
            form_fields: HashMap::new(),
            editor: EditorUi::default(),
            terminal: Default::default(),
            writing: WritingUi::default(),
            conflict_keys: None,
            agent_keys: None,
            strip_keys: None,
            closing: Some(Closing::Immediately),
            closing_loses: false,
            starting_over: true,
            signing_out: true,
            web: WebUi::default(),
            avatar: Some(crate::avatar::pane::AvatarUi::new(
                "avatar",
                soyeht_voice::Conversation::new(None, std::sync::Arc::new(|| {}), false),
            )),
            body: Some((1000.0, 400.0)),
        }
    }

    #[test]
    fn a_pane_that_stops_being_an_avatar_pane_drops_its_avatar_and_is_named_for_the_unfollow() {
        let avatar = |id: &str| {
            crate::avatar::pane::AvatarUi::new(
                id,
                soyeht_voice::Conversation::new(None, std::sync::Arc::new(|| {}), false),
            )
        };
        let mut uis = PaneUis::default();
        uis.of("kept").avatar = Some(avatar("a1"));
        uis.of("dropped").avatar = Some(avatar("a1"));
        uis.of("never-an-avatar");
        let keep = std::collections::HashSet::from(["kept"]);
        assert_eq!(uis.forget_avatars_except(&keep), ["dropped"]);
        assert!(uis.get("kept").unwrap().avatar.is_some());
        assert!(uis.get("dropped").unwrap().avatar.is_none());
        // Nothing is named twice.
        assert!(uis.forget_avatars_except(&keep).is_empty());
    }

    #[test]
    fn a_closed_pane_leaves_no_state_of_its_own() {
        let mut uis = PaneUis::default();
        *uis.of("kept") = used();
        *uis.of("closed") = used();
        let mut markdown = Replies::default();
        let preview = markdown.preview_blocks("closed", "# one");
        uis.forget_closed(&state_with(&["kept"]), &mut markdown);
        assert!(!std::sync::Arc::ptr_eq(
            &preview,
            &markdown.preview_blocks("closed", "# one")
        ));
        assert!(uis.get("closed").is_none());
        let kept = uis.get("kept").unwrap();
        assert_eq!(kept.window.limit(), 2 * soyeht_client::agent::TAIL);
        assert!(kept.open.subagent_is_open("subagent"));
        uis.forget_closed(&state_with(&[]), &mut Replies::default());
        assert!(uis.is_empty());
    }

    #[test]
    fn a_thought_of_a_message_that_is_gone_is_forgotten() {
        let mut uis = PaneUis::default();
        *uis.of("kept") = used();
        uis.forget_closed(&state_with(&["kept"]), &mut Replies::default());
        assert!(!uis.thought_is_open("kept", "thought"));
        assert_eq!(uis.reply_pages("kept", "reply"), 1);
    }
}
