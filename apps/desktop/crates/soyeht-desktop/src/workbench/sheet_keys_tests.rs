//! Keyboard tests for the trust prompt, uninstall sheet, and "Start with an agent" form.

use super::{
    Workbench,
    keyboard_tests::{Person, a_phone_asks, code, composer, window_itself},
    machines::{self, testing},
};
use crate::{open_menu::Menu, pairing_ui, views::menus::active_row};
use gpui::{Context, FocusHandle, Focusable, Keystroke, TestAppContext};
use serde_json::json;
use soyeht_client::{
    Command, Event, Snapshot,
    uninstall::{Projects, Uninstall, Way},
};
use soyeht_protocol::ProjectTrustChoice;

fn undecided_snapshot() -> Snapshot {
    let mut shot = testing::snapshot("agent");
    shot.trust = serde_json::from_value(json!([
        {"workspaceId": "w", "trust": "undecided"}
    ]))
    .unwrap();
    shot
}

fn trust_restrict(this: &mut Workbench, cx: &mut Context<Workbench>) -> FocusHandle {
    this.trust_keys("w", cx).restrict
}

fn trust_allow(this: &mut Workbench, cx: &mut Context<Workbench>) -> FocusHandle {
    this.trust_keys("w", cx).trust
}

fn start_prompt(this: &mut Workbench, cx: &mut Context<Workbench>) -> FocusHandle {
    this.start.as_ref().unwrap().field.focus_handle(cx)
}

fn start_text(person: &mut Person) -> String {
    person.does(|this, _, cx| {
        this.start
            .as_ref()
            .unwrap()
            .field
            .read(cx)
            .draft()
            .text()
            .to_owned()
    })
}

fn two_workspace_snapshot() -> Snapshot {
    let mut shot = testing::snapshot("agent");
    let mut ws2 = shot.workspaces[0].clone();
    ws2.workspace_id = "w2".into();
    ws2.name = "Second".into();
    ws2.path = "/tmp/second".into();
    shot.workspaces.push(ws2);
    shot
}

pub(super) fn ask_to_uninstall(this: &mut Workbench) {
    this.uninstall = Uninstall::of(Way::Ask { afterwards: None });
    this.uninstall.ask();
}

/// Waits until what is on the screen can be answered, and presses the button after the held one.
fn arms_and_answers_next(person: &mut Person) {
    person.waits_to_arm();
    person.does(|this, _, _| this.sent.clear());
    person.keys("tab");
    person.activates("enter");
}

/// The arrow down goes to the first row of the menu in front.
#[track_caller]
fn goes_to_the_first_row(person: &mut Person) {
    person.types_in(window_itself);
    person.keys("down");
    assert_eq!(person.does(|_, _, cx| active_row(cx)), Some(0));
}

#[track_caller]
fn sent_trust(person: &mut Person, expected: ProjectTrustChoice) {
    person.sees(|this| {
        matches!(
            this.sent.as_slice(),
            [Command::SetProjectTrust { workspace_id, trust }]
                if workspace_id == "w" && *trust == expected
        )
    });
}

#[track_caller]
fn escape_closes_menu(person: &mut Person) {
    person.escapes();
    person.sees(|this| !this.menus.any_open());
}

#[track_caller]
fn escape_defers_trust(person: &mut Person) {
    person.escapes();
    person.sees(|this| this.state.trust_prompt().is_none());
}

#[track_caller]
fn open_add_machine(person: &mut Person) -> FocusHandle {
    person.does(|this, _, cx| machines::form::open(this, cx));
    let target = person.does(|this, _, cx| this.machines.adding().unwrap().target.focus_handle(cx));
    person.types_in(|_, _| target.clone());
    target
}

fn chip_escapes_back(
    person: &mut Person,
    menu: Menu,
    chip: fn(&mut Workbench, &mut Context<Workbench>) -> FocusHandle,
) {
    person.activates("space");
    person.sees(|this| this.menus.is_open(&menu));
    person.types_in(window_itself);
    escape_closes_menu(person);
    person.types_in(chip);
}

#[gpui::test]
fn trust_and_uninstall_sheets_walk_buttons_answer_and_restore_focus(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.is_told(Event::Connected(undecided_snapshot()));

    // Trust sheet opens on "Keep restricted", never on "Trust".
    person.types_in(trust_restrict);
    person.keys("tab");
    person.types_in(trust_allow);
    person.keys("left");
    person.types_in(trust_restrict);
    person.keys("right");
    person.types_in(trust_allow);
    person.keys("shift-tab");
    person.types_in(trust_restrict);

    // Other keys reach nothing under the sheet; Escape defers and restores focus.
    person.keys("x");
    assert!(person.does(|this, _, cx| {
        this.state.trust_prompt().is_some()
            && this
                .panes
                .get("t")
                .and_then(|ui| ui.field.as_ref())
                .is_none_or(|f| f.read(cx).draft().text().is_empty())
    }));
    escape_defers_trust(&mut person);
    person.types_in(composer);

    // Reopening arms after ARMS_AFTER and lets Space/Enter send the chosen answer.
    person.does(|this, _, cx| this.reopen_trust_prompt(cx));
    person.types_in(trust_restrict);
    arms_and_answers_next(&mut person);
    sent_trust(&mut person, ProjectTrustChoice::Trusted);
    person.escapes();

    // Uninstall sheet opens over Preferences on Cancel, walks controls, and restores focus.
    person.opens(Menu::Settings);
    person.does(|this, _, cx| {
        ask_to_uninstall(this);
        this.uninstall.found(Some(Projects {
            path: "/projects".into(),
            folders: 2,
        }));
        cx.notify();
    });
    person.types_in(|this, cx| this.uninstall_keys(cx).cancel);
    person.keys("right");
    person.types_in(|this, cx| this.uninstall_keys(cx).delete);
    person.keys("tab");
    person.types_in(|this, cx| this.uninstall_keys(cx).keep);
    person.keys("tab");
    person.types_in(|this, cx| this.uninstall_keys(cx).projects);
    person.activates("space");
    person.sees(|this| this.uninstall.deletes_projects());
    person.keys("left");
    person.types_in(|this, cx| this.uninstall_keys(cx).keep);
    person.keys("shift-tab shift-tab");
    person.types_in(|this, cx| this.uninstall_keys(cx).cancel);
    person.activates("enter");
    person.sees(|this| !this.uninstall.shown());
    person.leaves_prefs();
}

#[gpui::test]
fn trust_sheet_ignores_unarmed_and_held_key_presses(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.is_told(Event::Connected(undecided_snapshot()));
    person.types_in(trust_restrict);
    person.does(|this, _, _| this.sent.clear());

    let enter = Keystroke::parse("enter").unwrap();
    // Key pressed before arming and released after arming answers nothing.
    person.presses_down(&enter, false);
    person.waits_to_arm();
    person.lets_go_for_nothing(&enter);

    // After arming, a held key (auto-repeat) answers nothing on release.
    person.holds_for_nothing(&enter);

    // A fresh press after arming answers with the focused choice.
    person.activates("space");
    sent_trust(&mut person, ProjectTrustChoice::Restricted);
}

#[gpui::test]
fn start_form_walks_controls_and_navigates_folder_and_agent_lists(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.is_told(Event::Connected(two_workspace_snapshot()));
    person.does(|this, _, cx| this.open_start(cx));

    // Start button is disabled while prompt is blank, so Tab skips it.
    person.types_in(start_prompt);
    person.keys("tab");
    person.types_in(|this, cx| this.start_keys(cx).folder);
    person.keys("tab");
    person.types_in(|this, cx| this.start_keys(cx).agent);
    person.keys("tab");
    person.types_in(|this, cx| this.start_keys(cx).cancel);
    person.keys("tab");
    person.types_in(start_prompt);
    person.keys("shift-tab");
    person.types_in(|this, cx| this.start_keys(cx).cancel);

    // Folder list opens from the chip, takes arrows, picks with Enter, and returns to the chip.
    person.keys("tab tab");
    person.types_in(|this, cx| this.start_keys(cx).folder);
    person.activates("enter");
    person.sees(|this| this.menus.is_open(&Menu::StartFolder));
    goes_to_the_first_row(&mut person);
    person.keys("down");
    assert_eq!(person.does(|_, _, cx| active_row(cx)), Some(1));
    person.keys("enter");
    person.sees(|this| !this.menus.any_open());
    person.types_in(|this, cx| this.start_keys(cx).folder);

    // Escape from the folder and agent lists returns focus to the chip that opened them.
    chip_escapes_back(&mut person, Menu::StartFolder, |this, cx| {
        this.start_keys(cx).folder
    });
    person.keys("tab");
    person.types_in(|this, cx| this.start_keys(cx).agent);
    chip_escapes_back(&mut person, Menu::StartAgent, |this, cx| {
        this.start_keys(cx).agent
    });

    // Cancel closes the start form and restores focus to the composer.
    person.keys("tab");
    person.types_in(|this, cx| this.start_keys(cx).cancel);
    person.activates("enter");
    person.sees(|this| !this.start_shown());
    person.types_in(composer);
}

#[gpui::test]
fn covering_sheets_and_menus_block_trust_and_uninstall_underneath(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.is_told(Event::Connected(undecided_snapshot()));
    open_add_machine(&mut person);
    arms_and_answers_next(&mut person);
    person.sees(|this| this.sent.is_empty());

    // Closing the covering sheet uncovers trust on its safe button and arms it anew.
    person.escapes();
    person.sees(|this| this.machines.adding().is_none());
    person.types_in(trust_restrict);
    person.activates("enter");
    person.sees(|this| this.sent.is_empty());

    // A popup menu over trust keeps window focus and takes arrows/Enter instead of trust.
    person.opens(Menu::NewPane);
    person.waits_to_arm();
    goes_to_the_first_row(&mut person);
    person.keys("enter");
    person.sees(|this| {
        !this.menus.any_open()
            && this.start_shown()
            && !this
                .sent
                .iter()
                .any(|c| matches!(c, Command::SetProjectTrust { .. }))
    });

    // Pairing over uninstall blocks uninstall from stealing focus or taking keys.
    person.does(|this, _, cx| {
        this.defer_trust_prompt(cx);
        ask_to_uninstall(this);
        pairing_ui::open(this, cx);
    });
    person.types_in(window_itself);
    person.keys("tab");
    person.activates("enter");
    person.sees(|this| this.state.pairing.shown());
    person.escapes();
    person.sees(|this| this.uninstall.shown() && !this.state.pairing.shown());
    person.types_in(|this, cx| this.uninstall_keys(cx).cancel);
}

#[gpui::test]
fn closing_menu_over_start_form_keeps_focus_on_trust_prompt(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.does(|this, _, cx| {
        this.open_start(cx);
        let field = this.start.as_ref().unwrap().field.clone();
        field.update(cx, |field, cx| field.insert("hello", cx));
    });
    person.opens(Menu::StartFolder);
    person.is_told(Event::Connected(undecided_snapshot()));
    person.escapes();
    person.types_in(trust_restrict);
    person.keys("x");
    person.activates("enter");
    person.sees(|this| this.start_shown());
    assert_eq!(start_text(&mut person), "hello");
}

#[gpui::test]
fn disabling_start_button_returns_focus_to_prompt_field(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.does(|this, window, cx| {
        this.open_start(cx);
        let start = this.start_keys(cx).start;
        window.focus(&start, cx);
    });
    person.types_in(start_prompt);
}

#[gpui::test]
fn closing_trust_while_menu_open_restores_menu_focus_and_reopens_on_restrict(
    cx: &mut TestAppContext,
) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.is_told(Event::Connected(undecided_snapshot()));
    person.keys("tab");
    person.types_in(trust_allow);
    person.opens(Menu::NewPane);
    person.does(|this, _, cx| this.defer_trust_prompt(cx));
    goes_to_the_first_row(&mut person);
    person.escapes();
    person.does(|this, _, cx| this.reopen_trust_prompt(cx));
    person.types_in(trust_restrict);
}

#[gpui::test]
fn opening_a_menu_or_sheet_cancels_rename_and_keeps_keyboard_working(cx: &mut TestAppContext) {
    use crate::rename::RenameTarget;

    let start_rename = |person: &mut Person, typed: &'static str| {
        person.does(|this, window, cx| {
            this.sent.clear();
            this.begin_rename(RenameTarget::Pane("t".into()), "t", window, cx);
            let field = this.rename.as_ref().unwrap().field.clone();
            field.update(cx, |f, cx| f.replace(typed, cx));
        });
    };
    let cancelled = |this: &Workbench| {
        let renamed = |c: &Command| matches!(c, Command::RenamePane { .. });
        this.rename.is_none() && !this.sent.iter().any(renamed)
    };

    let mut person = Person::at(testing::agent_window(cx), cx);
    start_rename(&mut person, "renamed-menu");
    person.opens(Menu::NewPane);
    person.sees(cancelled);
    goes_to_the_first_row(&mut person);
    escape_closes_menu(&mut person);

    start_rename(&mut person, "renamed-trust");
    person.is_told(Event::Connected(undecided_snapshot()));
    person.sees(cancelled);
    person.types_in(trust_restrict);
    person.keys("tab");
    person.types_in(trust_allow);
    escape_defers_trust(&mut person);

    start_rename(&mut person, "renamed-prefs");
    person.opens(Menu::Settings);
    person.sees(cancelled);
    person.leaves_prefs();
}

#[gpui::test]
fn closing_quit_or_dismissing_menu_over_add_machine_or_pairing_restores_field_focus(
    cx: &mut TestAppContext,
) {
    use soyeht_client::quit_rule::Quit;

    let ask_quit = |person: &mut Person| {
        person.does(|this, _, cx| {
            this.quit.rule = Quit::Asking("unsaved".into());
            cx.notify();
        });
        person.types_in(window_itself);
    };

    let mut person = Person::at(testing::agent_window(cx), cx);
    let target = open_add_machine(&mut person);

    ask_quit(&mut person);
    person.escapes();
    person.sees(|this| this.quit.rule == Quit::Open);
    person.types_in(|_, _| target.clone());

    person.opens(Menu::NewPane);
    person.does(|this, _, cx| this.dismiss_menu(cx));
    person.types_in(|_, _| target);
    person.escapes();

    person.does(|this, _, cx| {
        testing::tell_of_devices(this, cx);
        testing::tell(this, vec![a_phone_asks("r1")], cx);
        pairing_ui::open(this, cx);
    });
    person.types_in(code("r1"));
    ask_quit(&mut person);
    person.escapes();
    person.types_in(code("r1"));
}

#[gpui::test]
fn create_task_ignores_covered_folder_picker_and_new_task_form_behind_menu(
    cx: &mut TestAppContext,
) {
    use crate::{
        destination::Destination,
        tasks_ui::{CreateAndDispatchTask, CreateTask, tests::open_and_fill_task},
    };
    use soyeht_protocol::FolderListResult;

    let behind_menu = |person: &mut Person,
                       dispatch: bool,
                       still_open: fn(&Workbench) -> bool,
                       after_escape: fn(&Workbench) -> bool| {
        person.opens(Menu::NewPane);
        person.presses(CreateTask);
        if dispatch {
            person.presses(CreateAndDispatchTask);
        }
        person.sees(|this| still_open(this) && this.sent.is_empty());
        person.escapes();
        person.presses(CreateTask);
        person.sees(after_escape);
    };

    let workbench = testing::listing_window(cx);
    let mut person = Person::at(workbench, cx);
    person.does(|this, _, cx| {
        this.choose_folder(cx);
        let ticket = testing::last_ticket(this);
        testing::tell(
            this,
            vec![Event::FolderListed {
                ticket,
                listing: FolderListResult {
                    path: "/home/ana".into(),
                    parent: Some("/home".into()),
                    roots: None,
                    folders: Vec::new(),
                    truncated: false,
                },
            }],
            cx,
        );
        this.sent.clear();
    });
    behind_menu(
        &mut person,
        false,
        |this| this.folder_choice.is_some(),
        |this| this.folder_choice.is_none(),
    );

    person.does(|this, _, cx| {
        this.select_destination(Destination::Tasks, cx);
        open_and_fill_task(this, cx);
        this.sent.clear();
    });
    behind_menu(
        &mut person,
        true,
        |this| this.tasks_ui.form_shown(),
        |this| {
            this.sent
                .iter()
                .any(|c| matches!(c, Command::CreateTask { .. }))
        },
    );
}

#[gpui::test]
fn escape_closes_add_machine_sheet_after_focus_leaves_fields(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::agent_window(cx), cx);
    open_add_machine(&mut person);
    person.does(|this, window, cx| window.focus(&this.focus, cx));
    person.types_in(window_itself);
    person.escapes();
    person.sees(|this| this.machines.adding().is_none());
}

#[gpui::test]
fn switching_workspace_outside_agents_does_not_focus_hidden_composer(cx: &mut TestAppContext) {
    use crate::destination::Destination;

    let mut person = Person::at(testing::agent_window(cx), cx);
    person.is_told(Event::Connected(two_workspace_snapshot()));
    person.does(|this, _, cx| {
        this.select_workspace("w2", cx);
        this.select_destination(Destination::Tasks, cx);
    });
    person.types_in(window_itself);
    let immediate = person.does(|this, window, cx| {
        this.choose_workspace("w", window, cx);
        window.focused(cx)
    });
    let win = person.does(|this, _, _| this.focus.clone());
    assert_eq!(immediate, Some(win));
    person.types_in(window_itself);
    person.does(|this, window, cx| this.choose_workspace("w", window, cx));
    person.types_in(window_itself);
}

#[gpui::test]
fn closing_menu_while_avatar_settings_is_open_keeps_focus_off_hidden_form(cx: &mut TestAppContext) {
    let opened = testing::agent_window(cx);
    let mut person = Person::at(opened, cx);
    person.does(|this, _, cx| {
        this.open_start(cx);
        crate::avatar_settings_ui::open(this, "w", cx);
    });
    person.opens(Menu::More("t".into()));
    person.escapes();
    person.sees(|this| crate::avatar_settings_ui::shown(this) && this.start_shown());
    person.types_in(window_itself);
    person.keys("x");
    assert_eq!(start_text(&mut person), "");
}
