//! Who has the keyboard after a menu, a sheet, a form or a place opens and closes.

use super::{
    ClosePane, NewTerminal, OpenNewPane, Workbench,
    input::KeyTarget,
    machines::{self, testing},
};
use crate::{
    composer_field::ComposerField, destination::Destination, open_menu::Menu, pairing_ui,
    prefs::Section, rename::RenameTarget,
};
use gpui::{Context, Entity, FocusHandle, Focusable, TestAppContext, VisualTestContext, Window};
use soyeht_client::{
    Event, Snapshot,
    machines::MachineId,
    pairing::{Event as Pairing, Refusal},
};
use soyeht_protocol::{ErrorKind, EventName};

/// A person at a window whose front pane is `t`. Each act is followed by the frames it asks for.
struct Person<'a> {
    workbench: Entity<Workbench>,
    window: &'a mut VisualTestContext,
}

impl<'a> Person<'a> {
    fn at(workbench: Entity<Workbench>, cx: &'a mut TestAppContext) -> Self {
        let window = testing::draw(cx, &workbench);
        let mut person = Self { workbench, window };
        person.does(|this, window, cx| {
            this.state.focus_pane("t");
            this.focus_input("t", window, cx);
        });
        person
    }

    fn does<R>(
        &mut self,
        act: impl FnOnce(&mut Workbench, &mut Window, &mut Context<Workbench>) -> R,
    ) -> R {
        let made = self.workbench.update_in(self.window, act);
        self.window.run_until_parked();
        made
    }

    fn escapes(&mut self) {
        self.keys("escape");
    }

    fn keys(&mut self, keystrokes: &str) {
        self.window.simulate_keystrokes(keystrokes);
        self.window.run_until_parked();
    }

    fn presses(&mut self, action: impl gpui::Action) {
        self.window.dispatch_action(action);
        self.window.run_until_parked();
    }

    fn opens(&mut self, menu: Menu) {
        self.does(|this, _, cx| this.toggle_menu(menu, cx));
    }

    fn is_told(&mut self, event: Event) {
        self.does(|this, _, cx| testing::tell(this, vec![event], cx));
    }

    #[track_caller]
    fn types_in(
        &mut self,
        what: impl FnOnce(&mut Workbench, &mut Context<Workbench>) -> FocusHandle,
    ) {
        let (held, expected) = self.does(|this, window, cx| (window.focused(cx), what(this, cx)));
        assert_eq!(held, Some(expected));
    }

    #[track_caller]
    fn sees(&mut self, what: impl FnOnce(&Workbench) -> bool) {
        assert!(self.does(|this, _, _| what(this)));
    }

    #[track_caller]
    fn types_in_the_editor(&mut self) {
        let target = self.does(|this, window, cx| this.keys_target(window, cx));
        assert_eq!(target, Some(KeyTarget::Editor("t".into())));
    }
}

fn window_itself(this: &mut Workbench, _: &mut Context<Workbench>) -> FocusHandle {
    this.focus.clone()
}

fn composer(this: &mut Workbench, cx: &mut Context<Workbench>) -> FocusHandle {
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
    person.opens(Menu::Settings);
    person.does(|this, _, cx| {
        this.select_section(Section::Skills, cx);
        this.begin_skill(cx);
    });
    person.escapes();
    person.sees(|this| this.prefs.skill_form.is_none() && this.prefs_open());

    person.is_told(a_phone_asks("r"));
    person.does(|this, _, cx| pairing_ui::open(this, cx));
    person.types_in(code("r"));
    person.escapes();
    person.sees(|this| !this.state.pairing.shown() && this.prefs_open());
    person.types_in(window_itself);
    person.escapes();
    person.sees(|this| !this.prefs_open());
    person.types_in(composer);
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
