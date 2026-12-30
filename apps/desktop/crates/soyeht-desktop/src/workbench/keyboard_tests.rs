//! Who has the keyboard after a menu, a sheet, a form or a place opens and closes.

use super::{
    ClosePane, NewTerminal, OpenNewPane, Workbench,
    approval::ARMS_AFTER,
    input::KeyTarget,
    machines::{self, testing},
};
use crate::{
    composer_field::ComposerField, destination::Destination, open_menu::Menu, pairing_ui,
    prefs::Section, rename::RenameTarget,
};
use gpui::{
    Context, Entity, FocusHandle, Focusable, KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext,
    VisualTestContext, Window,
};
use soyeht_client::{
    Event, Snapshot,
    machines::MachineId,
    pairing::{Event as Pairing, Refusal},
};
use soyeht_protocol::{ErrorKind, EventName};

/// A person at a window whose front pane is `t`. Each act is followed by the frames it asks for.
pub(super) struct Person<'a> {
    pub(super) workbench: Entity<Workbench>,
    pub(super) window: &'a mut VisualTestContext,
}

impl<'a> Person<'a> {
    pub(super) fn at(workbench: Entity<Workbench>, cx: &'a mut TestAppContext) -> Self {
        let window = testing::draw(cx, &workbench);
        let mut person = Self { workbench, window };
        person.does(|this, window, cx| {
            this.state.focus_pane("t");
            this.focus_input("t", window, cx);
        });
        person
    }

    pub(super) fn agent(state: &str, cx: &'a mut TestAppContext) -> Self {
        let mut person = Self::at(testing::agent_window(cx), cx);
        person.is_told(Event::Connected(agent_snapshot(state)));
        person.types_in(composer);
        person
    }

    pub(super) fn does<R>(
        &mut self,
        act: impl FnOnce(&mut Workbench, &mut Window, &mut Context<Workbench>) -> R,
    ) -> R {
        let made = self.workbench.update_in(self.window, act);
        self.window.run_until_parked();
        made
    }

    fn is_at_the_tasks(&mut self) {
        self.does(|this, _, cx| {
            this.destination = Destination::Tasks;
            cx.notify();
        });
    }

    pub(super) fn escapes(&mut self) {
        self.keys("escape");
    }

    pub(super) fn keys(&mut self, keystrokes: &str) {
        self.window.simulate_keystrokes(keystrokes);
        self.window.run_until_parked();
    }

    pub(super) fn activates(&mut self, key: &str) {
        self.window.simulate_keystrokes(key);
        self.window.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse(key).unwrap(),
        });
        self.window.run_until_parked();
    }

    fn presses(&mut self, action: impl gpui::Action) {
        self.window.dispatch_action(action);
        self.window.run_until_parked();
    }

    pub(super) fn presses_down(&mut self, keystroke: &Keystroke, is_held: bool) {
        self.window.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held,
            prefer_character_input: false,
        });
    }

    #[track_caller]
    pub(super) fn lets_go_for_nothing(&mut self, keystroke: &Keystroke) {
        self.window.simulate_event(KeyUpEvent {
            keystroke: keystroke.clone(),
        });
        self.window.run_until_parked();
        self.sees(|this| this.sent.is_empty());
    }

    /// A press held until the key repeats answers nothing.
    #[track_caller]
    pub(super) fn holds_for_nothing(&mut self, keystroke: &Keystroke) {
        self.presses_down(keystroke, false);
        self.presses_down(keystroke, true);
        self.lets_go_for_nothing(keystroke);
    }

    pub(super) fn waits_to_arm(&mut self) {
        self.window.executor().advance_clock(ARMS_AFTER);
        self.window.run_until_parked();
    }

    pub(super) fn opens(&mut self, menu: Menu) {
        self.does(|this, _, cx| this.toggle_menu(menu, cx));
    }

    pub(super) fn is_told(&mut self, event: Event) {
        self.does(|this, _, cx| testing::tell(this, vec![event], cx));
    }

    #[track_caller]
    pub(super) fn types_in(
        &mut self,
        what: impl FnOnce(&mut Workbench, &mut Context<Workbench>) -> FocusHandle,
    ) {
        let (held, expected) = self.does(|this, window, cx| (window.focused(cx), what(this, cx)));
        assert_eq!(held, Some(expected));
    }

    #[track_caller]
    pub(super) fn sees(&mut self, what: impl FnOnce(&Workbench) -> bool) {
        assert!(self.does(|this, _, _| what(this)));
    }

    pub(super) fn sent_any(&mut self, check: impl Fn(&soyeht_client::Command) -> bool) -> bool {
        self.does(|this, _, _| this.sent.iter().any(check))
    }

    pub(super) fn opens_skill_form(&mut self) {
        self.opens(Menu::Settings);
        self.does(|this, _, cx| {
            this.select_section(Section::Skills, cx);
            this.begin_skill(cx);
        });
    }

    #[track_caller]
    pub(super) fn leaves_prefs(&mut self) {
        self.sees(Workbench::prefs_open);
        self.types_in(|this, cx| {
            let section = this.prefs.section();
            this.prefs.section_handle(section, cx)
        });
        self.escapes();
        self.sees(|this| !this.prefs_open());
        self.types_in(composer);
    }

    #[track_caller]
    fn types_in_the_editor(&mut self) {
        let target = self.does(|this, window, cx| this.keys_target(window, cx));
        assert_eq!(target, Some(KeyTarget::Editor("t".into())));
    }
}

pub(super) fn window_itself(this: &mut Workbench, _: &mut Context<Workbench>) -> FocusHandle {
    this.focus.clone()
}

pub(super) fn composer(this: &mut Workbench, cx: &mut Context<Workbench>) -> FocusHandle {
    this.input_focus("t", cx)
}

/// The field for the code of the pairing request `id`.
fn code(id: &str) -> impl FnOnce(&mut Workbench, &mut Context<Workbench>) -> FocusHandle {
    move |this, cx| {
        let palette = this.theme.palette();
        let field: Entity<ComposerField> = this.pairing_ui.code_field(id, palette, cx);
        field.focus_handle(cx)
    }
}

fn a_phone_asks(id: &str) -> Event {
    Event::Notification {
        name: EventName::DevicePairRequested,
        params: serde_json::json!({
            "eventId": id, "at": "now", "requestId": id, "deviceName": "Phone",
            "fingerprint": "0123456789abcdef".repeat(4),
        }),
    }
}

#[gpui::test]
fn escape_closes_what_is_on_top_of_preferences_first(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.does(|this, _, cx| testing::tell_of_devices(this, cx));
    person.opens_skill_form();
    person.escapes();
    person.sees(|this| this.prefs.skill_form.is_none() && this.prefs_open());

    person.is_told(a_phone_asks("r"));
    person.does(|this, _, cx| pairing_ui::open(this, cx));
    person.types_in(code("r"));
    person.escapes();
    person.sees(|this| !this.state.pairing.shown());
    person.leaves_prefs();
}

#[gpui::test]
fn a_menu_leaves_the_keyboard_to_what_is_under_it_or_was_clicked(cx: &mut TestAppContext) {
    let gives_back = |person: &mut Person| {
        person.does(|this, _, cx| this.dismiss_menu(cx));
        person.types_in(composer);
    };
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.opens(Menu::Inbox);
    person.opens(Menu::NewPane);
    person.sees(|this| this.inbox.is_none() && this.menus.is_open(&Menu::NewPane));
    person.types_in(window_itself);
    gives_back(&mut person);

    person.opens(Menu::NewPane);
    let clicked = person.does(|this, window, cx| {
        this.dismiss_menu(cx);
        let field = cx.focus_handle();
        window.focus(&field, cx);
        field
    });
    person.types_in(|_, _| clicked);

    person.does(|this, _, cx| this.open_start(cx));
    person.opens(Menu::NewPane);
    person.escapes();
    person.types_in(|this, cx| this.start.as_ref().unwrap().field.focus_handle(cx));

    person.opens(Menu::StartAgent);
    person.escapes();
    person.types_in(|this, cx| this.start.as_ref().unwrap().field.focus_handle(cx));
    person.does(|this, _, cx| this.close_start(cx));

    for menu in [Menu::Inbox, Menu::Harness("t".into())] {
        person.opens(menu.clone());
        person.escapes();
        person.types_in(composer);

        person.opens(menu.clone());
        person.opens(menu.clone());
        person.types_in(composer);

        person.opens(menu.clone());
        gives_back(&mut person);

        // The press that opens this menu closes another one first.
        person.opens(Menu::NewPane);
        person.does(|this, _, cx| {
            this.dismiss_menu(cx);
            this.toggle_menu(menu, cx);
        });
        gives_back(&mut person);
    }
}

#[gpui::test]
fn the_pairing_sheet_follows_its_requests(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.does(|this, _, cx| {
        this.select_destination(Destination::Phone, cx);
        pairing_ui::open(this, cx);
    });
    person.escapes();
    person.sees(|this| !this.state.pairing.shown());

    person.does(|this, _, cx| testing::tell_of_devices(this, cx));
    person.is_told(a_phone_asks("r1"));
    person.is_told(a_phone_asks("r2"));
    for _ in 0..2 {
        person.does(|this, _, cx| pairing_ui::open(this, cx));
        person.types_in(code("r1"));
        person.does(|this, _, cx| pairing_ui::close(this, cx));
        person.types_in(window_itself);
    }

    person.does(|this, _, cx| pairing_ui::open(this, cx));
    person.is_told(Event::Pairing(Pairing::Decided {
        request_id: "r1".into(),
        approved: false,
    }));
    person.types_in(code("r2"));
    person.is_told(Event::Pairing(Pairing::DecideFailed {
        request_id: "r2".into(),
        refusal: Refusal {
            kind: Some(ErrorKind::NotFound),
            message: "gone".into(),
        },
    }));
    person.sees(|this| this.state.pairing.shown());
    person.types_in(window_itself);
    person.escapes();
    person.sees(|this| !this.state.pairing.shown());
}

#[gpui::test]
fn leaving_the_start_form_or_a_machine_gives_the_keys_to_the_pane(cx: &mut TestAppContext) {
    let workbench = testing::window(cx, false);
    let other = workbench.update(cx, |this, cx| {
        let other = this.machines.rows(None)[1].id.clone();
        for machine in [&other, &MachineId::local()] {
            machines::switch(this, machine, cx);
            let editor = Event::Connected(testing::snapshot("editor"));
            testing::tell(this, vec![editor], cx);
            this.state.focus_pane("t");
        }
        other
    });
    let mut person = Person::at(workbench, cx);
    let leave: [fn(&mut Workbench, &mut Context<Workbench>); 2] = [
        |this, cx| this.select_destination(Destination::Editor, cx),
        |this, cx| this.close_start(cx),
    ];
    for leave in leave {
        person.does(|this, _, cx| this.open_start(cx));
        person.does(|this, _, cx| leave(this, cx));
        person.types_in_the_editor();
    }

    person.is_told(Event::Connected(testing::snapshot("agent")));
    person.does(|this, window, cx| this.focus_input("t", window, cx));
    person.does(|this, _, cx| machines::switch(this, &other, cx));
    person.types_in_the_editor();
}

/// Whether the pane is on its way out.
fn closing(this: &Workbench) -> bool {
    this.panes.get("t").is_some_and(|ui| ui.closing.is_some())
}

#[gpui::test]
fn close_key_while_renaming_leaves_the_pane(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.does(|this, window, cx| {
        let workspace = RenameTarget::Workspace("w".into());
        this.begin_rename(workspace, "w", window, cx);
    });
    person.sees(|this| !this.pane_keys_enabled());
    person.presses(ClosePane);
    person.sees(|this| this.state.pane("t").is_some() && !closing(this));
    person.does(|this, window, cx| {
        this.cancel_rename(cx);
        this.focus_input("t", window, cx);
    });
    person.presses(ClosePane);
    person.sees(closing);
}

#[gpui::test]
fn new_terminal_while_zoomed_leaves_the_zoom(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.does(|this, _, cx| this.zoom_focused(cx));
    person.sees(|this| this.stage.zoom.is_zoomed());
    let before = person.does(|this, _, _| this.sent.len());
    person.presses(NewTerminal);
    person.sees(|this| !this.stage.zoom.is_zoomed() && this.sent.len() > before);
}

#[gpui::test]
fn new_pane_action_opens_the_menu_outside_the_agents_place(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.does(|this, _, cx| this.select_destination(Destination::Tasks, cx));
    person.sees(|this| !this.pane_keys_enabled() && !this.menus.is_open(&Menu::NewPane));
    person.presses(OpenNewPane);
    person.sees(|this| this.menus.is_open(&Menu::NewPane));
    person.is_told(Event::Disconnected("lost".into()));
    person.does(|this, _, cx| this.close_menu(cx));
    person.presses(OpenNewPane);
    person.sees(|this| !this.menus.is_open(&Menu::NewPane));
}

#[gpui::test]
fn new_terminal_is_unavailable_without_a_selected_workspace(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    let available = |person: &mut Person| {
        person.window.update(|window, cx| {
            window
                .available_actions(cx)
                .iter()
                .any(|action| action.partial_eq(&NewTerminal))
        })
    };
    assert!(available(&mut person));
    person.is_told(Event::Connected(Snapshot::default()));
    assert!(!available(&mut person));
}

#[gpui::test]
fn popup_menu_rows_move_with_arrows_home_end_and_pick_with_return_or_space(
    cx: &mut TestAppContext,
) {
    use crate::views::menus::{active_row, outside_rows, scroll_y};

    let mut person = Person::at(testing::agent_window(cx), cx);
    person.opens(Menu::NewPane);
    let active = |p: &mut Person| p.does(|_, _, cx| active_row(cx));
    let starts_a_pane = |p: &mut Person, keys: &str| {
        p.keys(keys);
        p.sees(|this| !this.menus.any_open() && this.start_shown());
    };
    assert_eq!(active(&mut person), None);

    person.keys("a enter space");
    assert_eq!(active(&mut person), None);
    person.sees(|this| this.menus.is_open(&Menu::NewPane) && !this.start_shown());

    person.keys("down");
    let first = active(&mut person).expect("first row");
    person.keys("up");
    let last = active(&mut person).expect("wrapped to last");
    assert!(last > first);
    person.keys("down");
    assert_eq!(active(&mut person), Some(first));
    person.keys("end");
    assert_eq!(active(&mut person), Some(last));
    person.keys("home");
    assert_eq!(active(&mut person), Some(first));
    starts_a_pane(&mut person, "enter");

    person.does(|this, _, cx| this.close_start(cx));
    person.opens(Menu::NewPane);
    starts_a_pane(&mut person, "down space");

    person.does(|this, _, cx| {
        this.close_start(cx);
        this.select_destination(Destination::Tasks, cx);
        this.open_new_task(cx);
        this.edit_new_task(cx, |form| {
            form.choice = Some(crate::tasks_ui::NewChoice::Priority)
        });
    });
    person.opens(Menu::NewPane);
    assert!(person.does(|_, _, cx| outside_rows(cx)) > 0);
    person.keys("end");
    assert_eq!(active(&mut person), Some(last));
    starts_a_pane(&mut person, "home enter");

    person.does(|this, _, cx| {
        this.close_start(cx);
        this.close_new_task(cx);
        this.select_destination(Destination::Agents, cx);
        let mut shot = testing::snapshot("agent");
        for i in 1..30 {
            let mut ws = shot.workspaces[0].clone();
            ws.workspace_id = format!("w{i}");
            ws.name = format!("Workspace {i}");
            ws.path = format!("/not-here/work-{i}");
            shot.workspaces.push(ws);
        }
        testing::tell(this, vec![Event::Connected(shot)], cx);
    });
    person.opens(Menu::Overflow);
    person.sees(|this| this.menus.is_open(&Menu::Overflow));
    assert_eq!(person.does(|_, _, cx| scroll_y(cx)), 0.0);
    person.keys("end");
    assert!(person.does(|_, _, cx| scroll_y(cx)) < 0.0);
    person.keys("home");
    assert_eq!(person.does(|_, _, cx| scroll_y(cx)), 0.0);
}

#[gpui::test]
fn composing_stops_escape_return_and_tab_from_closing_or_leaving_the_field(
    cx: &mut TestAppContext,
) {
    use gpui::EntityInputHandler;

    let mut person = Person::at(testing::agent_window(cx), cx);
    person.does(|this, _, cx| this.open_start(cx));
    let field = person.does(|this, _, _| this.start.as_ref().unwrap().field.clone());
    person.does(|_, window, cx| {
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "n", None, window, cx);
        });
    });
    person.keys("escape enter tab");
    person.sees(Workbench::start_shown);
    person.types_in(|_, cx| field.focus_handle(cx));

    person.does(|_, window, cx| {
        field.update(cx, |field, cx| field.unmark_text(window, cx));
    });
    person.escapes();
    person.sees(|this| !this.start_shown());
}

#[gpui::test]
fn overflow_closing_itself_and_sheets_over_add_machine_restore_focus(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.opens(Menu::Overflow);
    person.sees(|this| !this.menus.any_open());
    person.types_in(composer);

    person.does(|this, _, cx| machines::form::open(this, cx));
    let target = person.does(|this, _, cx| {
        let form = this.machines.adding().unwrap();
        form.target.focus_handle(cx)
    });
    person.types_in(|_, _| target.clone());
    person.opens(Menu::NewPane);
    person.types_in(window_itself);
    person.escapes();
    person.types_in(|_, _| target);
}

fn agent_snapshot(state: &str) -> Snapshot {
    let mut shot = testing::snapshot("agent");
    shot.panes[0].state = testing::typed(serde_json::json!(state));
    shot.panes[0].agent = Some(testing::typed(serde_json::json!({
        "harness": "a",
        "version": "1.0",
        "fingerprint": "f",
        "sessionId": "s1",
        "options": [],
        "authMethods": [],
        "queue": [],
        "commands": [],
        "draft": false,
        "role": "worker"
    })));
    shot
}

fn asks_to_close_workspace(this: &mut Workbench, cx: &mut Context<Workbench>) {
    this.closing_workspace = Some(("w".into(), vec!["t".into()]));
    cx.notify();
}

fn permission_request(id: &str) -> Event {
    Event::Notification {
        name: EventName::PanePermissionRequested,
        params: serde_json::json!({
            "eventId": id, "at": "2026-01-01T00:00:00Z", "requestId": id,
            "paneId": "t", "generation": 1, "promptId": "p1",
            "title": "Run command", "detail": "",
            "options": [
                {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                {"optionId": "deny", "name": "Deny", "kind": "reject_once"}
            ],
            "expiresAt": "2099-01-01T00:00:00Z"
        }),
    }
}

#[gpui::test]
fn tab_walks_agent_buttons_stops_turn_and_leaves_hidden_pane(cx: &mut TestAppContext) {
    use crate::agent_keys::{pane_keys, send_tooltip};

    assert_eq!(send_tooltip(true, false), "Stop agent");
    assert_eq!(send_tooltip(false, false), "Send message");
    assert!(send_tooltip(false, true).starts_with("Send message"));

    let mut person = Person::agent("working", cx);
    let attach =
        |this: &mut Workbench, cx: &mut Context<Workbench>| pane_keys(this, "t", cx).attach;

    person.keys("tab");
    person.types_in(attach);
    person.keys("tab");
    person.types_in(|this, cx| pane_keys(this, "t", cx).stop);
    person.keys("shift-tab");
    person.types_in(attach);
    person.keys("tab");

    let before = person.does(|this, _, _| this.sent.len());
    person.activates("space");
    person.sees(|this| {
        this.sent.len() == before + 1 && format!("{:?}", this.sent.last()).contains("Cancel")
    });

    // When the turn ends, Stop goes away and focus returns to the composer.
    person.is_told(Event::Connected(agent_snapshot("idle")));
    person.types_in(composer);

    // Focus never stays on a control of a hidden pane.
    person.keys("tab");
    person.types_in(attach);
    person.does(|this, _, cx| this.select_destination(Destination::Tasks, cx));
    person.types_in(window_itself);
}

#[gpui::test]
fn permission_card_takes_tab_only_guards_arming_and_ignores_auto_repeat(cx: &mut TestAppContext) {
    use crate::agent_keys::permission_handle;

    let mut person = Person::agent("working", cx);
    person.does(|this, _, cx| {
        let field = this.composer_field("t", cx);
        field.update(cx, |field, cx| field.insert("hello", cx));
    });
    person.is_told(permission_request("r1"));
    person.types_in(composer);

    // Return in the composer submits nothing to the permission card.
    person.does(|this, _, _| this.sent.clear());
    person.activates("enter");
    assert!(!person.sent_any(|cmd| format!("{cmd:?}").contains("r1")));

    // Tab reaches Allow; an unarmed press held across ARMS_AFTER and released answers nothing.
    person.keys("tab");
    person.types_in(|this, cx| permission_handle(this, "t", "r1", "allow", cx));
    person.does(|this, _, _| this.sent.clear());
    let enter = Keystroke::parse("enter").unwrap();
    person.presses_down(&enter, false);
    person.presses_down(&enter, true);
    person.waits_to_arm();
    person.lets_go_for_nothing(&enter);

    // After arming, a fresh press that is held down until auto-repeat also answers nothing.
    person.holds_for_nothing(&enter);

    // A key that goes down elsewhere ends the press: released back on Allow it answers nothing.
    person.presses_down(&enter, false);
    person.keys("tab");
    person.presses_down(&enter, true);
    person.keys("shift-tab");
    person.types_in(|this, cx| permission_handle(this, "t", "r1", "allow", cx));
    person.lets_go_for_nothing(&enter);

    person.activates("enter");
    person.activates("enter");
    person.sees(|this| {
        let sent = format!("{:?}", this.sent);
        this.sent.len() == 1 && sent.contains("r1") && sent.contains("allow")
    });

    // When the question goes away, focus returns to the composer and permission handles are gone.
    person.is_told(Event::Connected(agent_snapshot("working")));
    person.types_in(composer);
    person.sees(|this| {
        this.panes
            .get("t")
            .and_then(|ui| ui.agent_keys.as_ref())
            .is_some_and(|keys| !keys.has_permissions())
    });
}

#[gpui::test]
fn page_keys_scroll_transcript_and_tab_reaches_show_more_and_load_earlier(cx: &mut TestAppContext) {
    use crate::agent_keys::{pane_keys, show_more_key};

    let mut person = Person::agent("idle", cx);
    let limit = person.does(|this, _, _| this.transcript_limit("t"));
    let total = limit + 5;
    let long = "paragraph line\n\n".repeat(400);
    let events: Vec<Event> = (1..=total)
        .map(|i| {
            let text = if i == total {
                long.clone()
            } else {
                format!("message {i}\nline two\nline three")
            };
            Event::Notification {
                name: EventName::PaneUpdate,
                params: serde_json::json!({
                    "eventId": i.to_string(), "at": "now", "paneId": "t",
                    "kind": "agent_message_chunk", "generation": 1, "seq": i.to_string(),
                    "localId": format!("m{i}"), "text": text, "complete": true
                }),
            }
        })
        .collect();
    person.does(|this, _, cx| testing::tell(this, events, cx));
    person.types_in(composer);

    let scroll_y = |p: &mut Person| {
        p.does(|this, _, _| {
            let count = this.state.agent("t").map_or(0, |v| v.messages().len());
            f32::from(this.transcript_scroll("t", count).0.offset().y)
        })
    };
    let at_bottom = scroll_y(&mut person);
    assert!(at_bottom < 0.0, "transcript must overflow: {at_bottom}");
    person.keys("pageup");
    let after_up = scroll_y(&mut person);
    assert!(after_up > at_bottom, "{after_up} > {at_bottom}");
    person.keys("pagedown");
    let after_down = scroll_y(&mut person);
    assert!(after_down < after_up, "{after_down} < {after_up}");

    let load_earlier = person.does(|this, _, cx| pane_keys(this, "t", cx).load_earlier);
    let more_id = format!("m{total}");
    let show_more = person.does(|this, _, _| show_more_key(this, "t", &more_id).unwrap());
    let (mut saw_earlier, mut saw_more) = (false, false);
    for _ in 0..8 {
        person.keys("tab");
        let focused = person.does(|_, window, cx| window.focused(cx));
        saw_earlier |= focused == Some(load_earlier.clone());
        if focused == Some(show_more.clone()) {
            saw_more = true;
            break;
        }
    }
    assert!(saw_earlier, "Tab must reach Load earlier");
    assert!(saw_more, "Tab must reach Show more");

    // Expanding a reply until "Show more" vanishes returns focus to the composer.
    for _ in 0..8 {
        if person.does(|this, _, _| show_more_key(this, "t", &more_id).is_none()) {
            break;
        }
        person.activates("enter");
    }
    person.sees(|this| show_more_key(this, "t", &more_id).is_none());
    person.types_in(composer);
}

#[gpui::test]
fn close_question_strips_focus_cancel_escape_cancels_and_restores_focus(cx: &mut TestAppContext) {
    use crate::agent_keys::{pane_strip_keys, permission_handle, workspace_strip_keys};

    let mut person = Person::agent("working", cx);

    person.presses(ClosePane);
    person.sees(closing);
    person.types_in(|this, cx| pane_strip_keys(this, "t", cx).cancel);
    person.keys("tab");
    person.types_in(|this, cx| pane_strip_keys(this, "t", cx).confirm);
    person.escapes();
    person.sees(|this| !closing(this));
    person.types_in(composer);

    // The button the keyboard was on went away while the strip was open: the composer gets it.
    person.is_told(permission_request("r1"));
    person.keys("tab");
    person.types_in(|this, cx| permission_handle(this, "t", "r1", "allow", cx));
    person.presses(ClosePane);
    person.is_told(Event::Connected(agent_snapshot("working")));
    person.escapes();
    person.types_in(composer);

    // Leaving a destination while a pane close strip is open never focuses the hidden composer.
    person.presses(ClosePane);
    person.types_in(|this, cx| pane_strip_keys(this, "t", cx).cancel);
    person.is_at_the_tasks();
    person.types_in(window_itself);
    person.does(|this, _, cx| {
        this.select_destination(Destination::Agents, cx);
        this.answer_close("t", false, cx);
    });
    person.types_in(composer);

    // Opening and closing a menu while a strip is open preserves open_strip and does not steal.
    person.presses(ClosePane);
    person.does(|this, window, cx| this.focus_input("t", window, cx));
    person.opens(Menu::NewPane);
    person.escapes();
    person.types_in(composer);
    person.does(|this, _, cx| this.answer_close("t", false, cx));

    // A workspace close strip never steals focus from a rename field or a Tasks form, and
    // cancelling it from another destination never focuses the hidden composer.
    person.does(|this, window, cx| {
        this.begin_rename(RenameTarget::Workspace("w".into()), "w", window, cx);
        asks_to_close_workspace(this, cx);
    });
    person.types_in(|this, cx| this.rename.as_ref().unwrap().field.focus_handle(cx));
    person.does(|this, _, cx| this.cancel_rename(cx));
    person.types_in(|this, cx| workspace_strip_keys(this, cx).cancel);
    person.keys("tab");
    person.types_in(|this, cx| workspace_strip_keys(this, cx).confirm);
    person.is_at_the_tasks();
    person.escapes();
    person.sees(|this| this.closing_workspace.is_none());
    person.types_in(window_itself);

    person.does(|this, _, cx| {
        this.open_new_task(cx);
        asks_to_close_workspace(this, cx);
    });
    person.sees(|this| this.form_open());
    let strip_cancel = person.does(|this, _, cx| workspace_strip_keys(this, cx).cancel);
    assert_ne!(
        person.does(|_, window, cx| window.focused(cx)),
        Some(strip_cancel)
    );
    person.does(|this, _, cx| {
        this.close_new_task(cx);
        this.closing_workspace = None;
        this.select_destination(Destination::Agents, cx);
        cx.notify();
    });

    // After a pane closes, nothing of its handles is left.
    person.sees(|this| {
        this.panes
            .get("t")
            .is_some_and(|ui| ui.agent_keys.is_some() && ui.strip_keys.is_some())
    });
    person.is_told(Event::Connected(Snapshot::default()));
    person.sees(|this| this.panes.get("t").is_none());
}
