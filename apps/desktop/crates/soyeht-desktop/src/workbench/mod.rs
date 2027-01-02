//! The workbench: the root view. It owns the engine connection and the client state, turns
//! engine events into state changes, and turns keyboard and pointer input into commands.
//! Rendering lives in `views`.

use crate::{
    alerts::Alerts,
    destination::Destination,
    inbox_flow::Inbox,
    open_menu::OpenMenu,
    pairing_ui::PairingUi,
    pane_ui::{PaneUis, ProjectPanels},
    prefs::Prefs,
    rename::Rename,
    stage::Stage,
    start_flow::StartUi,
    switch_flow::SwitchDraft,
    tasks_ui::TasksUi,
    theme::ThemeName,
    views::Replies,
    web_page::WebRegistry,
    window_size::WindowSize,
    writing_ui::Places,
};
use gpui::{Context, FocusHandle, Task, actions};
use soyeht_client::{
    Command, Event, PackageOutcome, State, diagnostics, login_start::LoginStart, loops,
    machines::Set, screen::TerminalScreen, state::problem::kind, uninstall::Uninstall,
    update::Updates,
};
use soyeht_platform::log::Failure;

#[cfg(test)]
mod accidental_loss_tests;
pub(crate) mod approval;
#[cfg(test)]
mod approval_tests;
mod crash_notice;
mod effects;
mod focus;
mod forms;
mod input;
#[cfg(test)]
mod keyboard_tests;
mod lifecycle;
mod login_start;
pub(crate) mod machines;
mod menus;
mod pane_keys;
pub(crate) mod quit;
#[cfg(test)]
mod rail_prefs_tests;
#[cfg(test)]
mod sheet_keys_tests;
#[cfg(test)]
mod silent_failure_tests;
mod text_input;
mod web;
pub(crate) use focus::Modal;
pub(crate) use pane_keys::{
    ClosePane, FocusDown, FocusLeft, FocusNext, FocusPrevious, FocusRight, FocusUp, OpenNewPane,
    SplitDown, SplitRight, ZoomPane, bindings as pane_key_bindings, handlers as pane_key_handlers,
};
pub(crate) use text_input::input_surface;
#[cfg(test)]
pub(crate) use web::noted;

actions!(
    soyeht,
    [Quit, NewTerminal, Paste, CopySelection, ToggleInbox]
);

/// Engine events applied per frame at most, so a burst of output cannot starve painting.
const EVENTS_PER_BATCH: usize = 256;

pub struct Workbench {
    /// The engine of this computer and the machines beside it, and which one is in view.
    pub(crate) machines: machines::Roster,
    pub(crate) state: State,
    pub(crate) theme: ThemeName,
    /// Where the choices this device keeps for itself are written; `None` writes nowhere.
    pub(crate) preferences: Option<std::path::PathBuf>,
    /// Unsent composer texts of this computer's own engine, kept across restarts.
    pub(crate) kept_drafts: Option<soyeht_client::composer::KeptDrafts>,
    /// What the window says about drawing on a software renderer, when it does: the Setup page
    /// shows it. The log has it too (`graphics::log_software_renderer`).
    pub(crate) graphics_note: Option<String>,
    /// Keyboard focus of the window; terminals take their keys from it.
    pub(crate) focus: FocusHandle,
    pub(crate) destination: Destination,
    pub(crate) rail_open: bool,
    pub(crate) rail_places: crate::views::RailPlaces,
    pub(crate) menus: OpenMenu,
    /// What the open harness switch popover has chosen so far.
    pub(crate) switch: Option<SwitchDraft>,
    /// What a harness race keeps: the popover's choices and the question "Keep this one" asks.
    pub(crate) race: crate::race_flow::RaceUi,
    /// What the open needs-you picker holds: its search, its filter and its choice.
    pub(crate) inbox: Option<Inbox>,
    /// The size of the window as the last frame saw it, for popovers that fit inside it.
    pub(crate) window: WindowSize,
    /// Which Preferences panel is open and what is half done in it.
    pub(crate) prefs: Prefs,
    /// What the window keeps for each agent pane, dropped as one when the pane closes.
    pub(crate) panes: PaneUis,
    /// Numbers the requests that open a pane, so each answer is matched to its request.
    next_ticket: u64,
    /// The tasks surface: its view, the task open and the new-task form.
    pub(crate) tasks_ui: TasksUi,
    /// The Markdown of the replies on screen, parsed once per change.
    pub(crate) markdown: Replies,
    /// The "Start with an agent" form while it is open.
    pub(crate) start: Option<StartUi>,
    /// How the panes lie on the stage: scrolls, the pane to reveal and the drags.
    pub(crate) stage: Stage,
    /// Where the left button went down on the empty part of the top bar, while the window has not started
    /// moving yet (the move starts with the first motion; a second press maximizes).
    #[cfg(not(target_os = "windows"))]
    pub(crate) caption_pressed: Option<gpui::Point<gpui::Pixels>>,
    /// The text an input method is composing in the pane that has the keys, drawn at its caret
    /// until the method commits it.
    pub(crate) preedit: Option<text_input::Preedit>,
    /// The pane whose input takes keyboard focus on the next frame.
    pub(crate) focus_request: Option<String>,
    /// The first field of a form that just opened, which takes the keyboard on the next frame
    /// before any pane does.
    pub(crate) field_request: Option<FocusHandle>,
    /// Whether the window holds the keyboard for a sheet, or for a menu that a click has just
    /// closed (`hold_sheet_keys`).
    pub(crate) sheet_holds_keys: bool,
    /// The focus handle the open menu took, so a click outside knows it was still the menu's.
    pub(crate) menu_focus: Option<FocusHandle>,
    /// Where a request to quit stands.
    pub(crate) quit: quit::QuitUi,
    /// The picker of another machine's folders while it is open.
    pub(crate) folder_choice: Option<crate::folder_flow::FolderChoice>,
    /// The workspace whose close waits for an answer, and the panes its question names.
    pub(crate) closing_workspace: Option<(String, Vec<String>)>,
    /// The keyboard handles of the workspace close question strip, made when first needed.
    pub(crate) workspace_strip_keys: Option<crate::agent_keys::StripKeys>,
    /// The close-question strip currently holding focus, to restore focus when it closes.
    pub(crate) open_strip: Option<crate::agent_keys::OpenStrip>,
    /// Focus handles for the "Trust this folder?" sheet.
    pub(crate) trust_keys: Option<crate::views::TrustKeys>,
    /// Focus handles for the uninstall question sheet.
    pub(crate) uninstall_keys: Option<crate::views::UninstallKeys>,
    /// Focus handles for the "Start with an agent" form.
    pub(crate) start_keys: Option<crate::views::StartKeys>,
    /// The name of a workspace or pane being edited in place.
    pub(crate) rename: Option<Rename>,
    /// What each workspace's editor place keeps of its project panel.
    pub(crate) panels: ProjectPanels,
    /// The system notifications for requests agents wait on.
    pub(crate) alerts: Alerts,
    /// The places that list documents: each one's search and new-document form.
    pub(crate) places: Places,
    /// The web view of the window, when it has one: the pages of the web panes.
    pub(crate) web: Option<std::sync::Arc<WebRegistry>>,
    /// The web panes the frame being built draws.
    pub(crate) web_shown: std::collections::HashSet<String>,
    /// Whether the window asks for a newer version, and what it found (ADR 0122).
    pub(crate) updates: Updates,
    /// The daily check, for as long as the window lives.
    pub(crate) update_loop: Option<Task<()>>,
    /// Whether Soyeht starts at login, and the question the window asks once (ADR 0136).
    pub(crate) login_start: LoginStart,
    /// How the last "Copy diagnostics" went (contract 14, section 4).
    pub(crate) diagnostics: diagnostics::Phase,
    /// How this copy of the app is removed, and the question while it is open (ADR 0118).
    pub(crate) uninstall: Uninstall,
    /// What the pairing sheet and the list of devices keep: the field of each code.
    pub(crate) pairing_ui: PairingUi,
    /// When each visible approval card first drew, to ignore stray presses and duplicate sends.
    pub(crate) approvals: approval::Approvals,
    /// Makes the voice loop of an avatar pane when one starts. The window has none until the voice
    /// loop of the app (audio and models, slice 8a) is plugged in here; an avatar pane then shows
    /// its stage and what the avatar does, and no voice buttons.
    pub(crate) voice: Option<soyeht_voice::SessionFactory>,
    /// The voice models of this device, which the Voice panel of Preferences installs and removes and
    /// the voice sessions use; none when the window has no folder of its own.
    pub(crate) voice_models: Option<std::sync::Arc<crate::voice_models::VoiceModels>>,
    /// What the window keeps of the avatar screen of a workspace while it is open.
    pub(crate) avatar_ui: Option<crate::avatar_settings_ui::AvatarSheetUi>,
    /// How a voice session asks the window to look at its avatar pane again (`avatar_wake`).
    avatar_looks: async_channel::Sender<()>,
    _avatar_looks_task: Task<()>,
    /// The crash reports the notice "Soyeht closed unexpectedly" shows, none when it is not on
    /// screen (contract 16).
    pub(crate) crash_notice: Vec<String>,
    /// The open move of the machine in view and its sheet, when there is one (contract 26).
    pub(crate) moving: Option<soyeht_client::r#move::Held>,
    /// The task that hears the carrier of the open move.
    pub(crate) move_updates: Option<Task<()>>,
    /// The computers a session of the machine in view can move between, as the machines of the
    /// window last changed (`machines::hand_to_moves`).
    pub(crate) computers: crate::move_ui::Computers,
    /// What the window asked the engine in view for, in this order.
    #[cfg(test)]
    pub(crate) sent: Vec<Command>,
    _web_signals: Option<Task<()>>,
    /// Repaints once a second while an agent runs a turn, so the time in its header counts.
    _clock: Task<()>,
}

impl Workbench {
    pub fn new(set: Set, cx: &mut Context<Self>) -> Self {
        let clock = cx.spawn(async move |this, cx| {
            let mut beats = 0_u32;
            loop {
                cx.background_executor().timer(loops::CLOCK_BEAT).await;
                beats = beats.wrapping_add(1);
                let repaint = this.update(cx, |this, cx| {
                    machines::check_wake(this);
                    this.beat_drafts(cx);
                    this.sync_kept_drafts(cx);
                    if this.state.pairing.counting() {
                        crate::pairing_ui::settle(this, cx);
                        cx.notify();
                    }
                    // Only the clock of a pane on screen ticks: a repaint is the whole window.
                    if this.turn_clock_ticks() {
                        cx.notify();
                    }
                    // The ages and the resets of the Usage panel are in minutes.
                    if beats.is_multiple_of(60) && this.usage_clock_ticks() {
                        cx.notify();
                    }
                    // A message between agents leaves the headers at the beat after it ends.
                    if this.state.settle_message_flows() {
                        cx.notify();
                    }
                });
                if repaint.is_err() {
                    break;
                }
            }
        });
        let (avatar_looks, asked) = async_channel::bounded::<()>(1);
        let looks_task = cx.spawn(async move |this, cx| {
            while asked.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let mut workbench = Self {
            machines: machines::Roster::new(set),
            state: State::default().with_sizing(crate::views::sizing),
            theme: ThemeName::DEFAULT,
            preferences: None,
            kept_drafts: None,
            graphics_note: None,
            focus: cx.focus_handle(),
            destination: Destination::default(),
            rail_open: true,
            rail_places: crate::views::RailPlaces::default(),
            menus: OpenMenu::default(),
            switch: None,
            race: crate::race_flow::RaceUi::default(),
            inbox: None,
            window: WindowSize::default(),
            prefs: Prefs::default(),
            panes: PaneUis::default(),
            next_ticket: 0,
            tasks_ui: TasksUi::default(),
            markdown: Replies::default(),
            start: None,
            stage: Stage::new(),
            #[cfg(not(target_os = "windows"))]
            caption_pressed: None,
            preedit: None,
            focus_request: None,
            field_request: None,
            sheet_holds_keys: false,
            menu_focus: None,
            quit: quit::QuitUi::default(),
            folder_choice: None,
            closing_workspace: None,
            workspace_strip_keys: None,
            open_strip: None,
            trust_keys: None,
            uninstall_keys: None,
            start_keys: None,
            rename: None,
            panels: ProjectPanels::default(),
            alerts: Alerts::new(),
            places: Places::default(),
            web: None,
            web_shown: std::collections::HashSet::new(),
            voice: None,
            voice_models: None,
            avatar_ui: None,
            avatar_looks,
            _avatar_looks_task: looks_task,
            updates: Updates::new(true, 0),
            update_loop: None,
            login_start: LoginStart::default(),
            diagnostics: diagnostics::Phase::default(),
            uninstall: Uninstall::here(),
            pairing_ui: PairingUi::default(),
            approvals: approval::Approvals::default(),
            crash_notice: Vec::new(),
            moving: None,
            move_updates: None,
            computers: crate::move_ui::Computers::default(),
            #[cfg(test)]
            sent: Vec::new(),
            _web_signals: None,
            _clock: clock,
        };
        machines::listen(&mut workbench, cx);
        workbench
    }

    /// What a voice session of an avatar pane calls, from any thread, when it has something the
    /// window has not seen (a turn, a failure, the sentence that plays): the window looks again.
    pub(crate) fn avatar_wake(&self) -> soyeht_voice::Wake {
        crate::avatar_actions::wake_of(self.avatar_looks.clone())
    }

    /// Whether an agent pane's running-turn clock is on screen and needs the 1 s repaint.
    pub(crate) fn turn_clock_ticks(&self) -> bool {
        self.destination.shows(&soyeht_protocol::PaneMode::Agent) && self.state.shown_turn_running()
    }

    /// Whether the Usage panel is on screen and needs a repaint each minute.
    pub(crate) fn usage_clock_ticks(&self) -> bool {
        self.prefs_open() && self.prefs.section() == crate::prefs::Section::Usage
    }

    pub fn screen(&self, pane_id: &str) -> Option<&TerminalScreen> {
        self.state.screen(pane_id)
    }

    pub(crate) fn apply(&mut self, events: Vec<Event>, cx: &mut Context<Self>) {
        // A frame costs the same however little changed in it, and on a machine without a GPU that
        // is long: output of terminals the window does not show asks for none.
        let mut repaint = false;
        let previous_workspace = self.state.selected_workspace_id();
        let web_panes_may_change = Self::may_change_web_panes(&events);
        let connected = events
            .iter()
            .any(|event| matches!(event, Event::Connected(_)));
        let library_grew = events.iter().any(|event| {
            matches!(
                event,
                Event::Avatar(soyeht_client::avatar_settings::Event::Created(_))
            )
        });
        for event in events {
            // What the folder picker is shown goes to it and nowhere else.
            let event = match event {
                Event::FolderListed { ticket, listing } => {
                    crate::folder_flow::listed(self, ticket, listing);
                    repaint = true;
                    continue;
                }
                Event::FolderListFailed { ticket, why } => {
                    crate::folder_flow::not_listed(self, ticket, why);
                    repaint = true;
                    continue;
                }
                event => event,
            };
            if let Event::PromptReturned(returned) = &event {
                crate::avatar_actions::prompt_returned(self, &returned.pane_id, &returned.typed);
            }
            if let Event::PromptTaken {
                pane_id,
                typed,
                prompt_id,
            } = &event
            {
                crate::avatar_actions::prompt_taken(self, pane_id, typed, prompt_id);
                if let Some(kept) = self.drafts_in_view() {
                    kept.taken(pane_id, typed, std::time::Instant::now());
                }
            }
            if let Event::RemovalFailed { pane_id, prompt_id } = &event {
                crate::avatar_actions::removal_failed(self, pane_id, prompt_id);
            }
            if let Event::WebNavigateFailed { pane_id, url } = &event {
                self.web_navigate_failed(pane_id, url, cx);
            }
            if matches!(
                event,
                Event::Disconnected(_)
                    | Event::Connected(_)
                    | Event::Problem { .. }
                    | Event::ProjectTrustFailed { .. }
                    | Event::Pairing(soyeht_client::pairing::Event::DecideFailed { .. })
            ) {
                self.approvals.allow_retry();
            }
            self.tell_waiting_forms(&event, cx);
            if let Event::AvatarPackage(report) = &event
                && matches!(
                    report.outcome,
                    PackageOutcome::Kept | PackageOutcome::Forgotten
                )
            {
                self.panes.face_changed(&report.avatar_id);
            }
            // The open needs-you picker has a line of what each agent said, on screen or not.
            let told_by_inbox = self.inbox.is_some() && !matches!(event, Event::Terminal(_));
            repaint |= told_by_inbox || self.state.changes_view(&event);
            let of_an_editor = matches!(event, Event::Editor(_));
            let effects = self.state.apply(event);
            if of_an_editor {
                // A count that is due goes before the next write.
                self.count_writings(cx);
            }
            self.run_effects(effects);
        }
        if self.state.selected_workspace_id() != previous_workspace {
            self.tasks_ui.workspace_changed(cx);
        }
        self.sync_comment_drafts(cx);
        if connected {
            self.read_open_task_again();
        }
        self.state.draw_one_overdue_history();
        if web_panes_may_change {
            self.sync_web();
        }
        self.forget_closed_panes();
        self.cancel_gone_rename(cx);
        self.close_menu_of_gone_pane(cx);
        if self.machines.in_view_is_local() {
            self.raise_alerts(cx);
        }
        self.restore_failed_start(cx);
        self.restore_returned_prompts(cx);
        if library_grew {
            crate::avatar_settings_ui::library_changed(self, cx);
        }
        crate::avatar_settings_ui::settle(self, cx);
        crate::pairing_ui::settle(self, cx);
        if self.switch.is_some() {
            self.settle_switch(cx);
            self.choose_first_harness(cx);
        }
        if self.prefs_open() {
            self.sync_harness_loads(false);
        }
        if repaint {
            cx.notify();
        }
    }

    /// Queues a command for the engine. Typing and clicking never wait for the engine, so a
    /// command the queue cannot take is reported to the user instead; false means it was not taken.
    pub(crate) fn send(&mut self, command: Command) -> bool {
        let command = self.sized(command);
        let mut closing = None;
        match &command {
            Command::CreateWorkspace { ticket, .. } => self.state.expect_workspace(*ticket),
            Command::ClosePane { pane_id: id } | Command::CloseWorkspace { workspace_id: id } => {
                closing = Some(id.clone());
            }
            _ => {}
        }
        #[cfg(test)]
        self.sent.push(command.clone());
        let sent = match self.machines.engine() {
            Some(engine) => engine.send_for(&mut self.state, command),
            None => Err(soyeht_client::Error::Disconnected),
        };
        match sent {
            Ok(()) => true,
            Err(error) => {
                if let Some(id) = closing {
                    self.state.clear_closing(&id);
                }
                self.report_send_failure(&error);
                false
            }
        }
    }

    /// Reports a command that could not be queued to an engine in the window's banner.
    pub(crate) fn report_send_failure(&mut self, error: &soyeht_client::Error) {
        self.state.report_failure(
            kind::REQUEST_FAILED,
            &error.failure_kind(),
            error.to_string(),
        );
    }
}

#[cfg(test)]
mod repaint_tests;
