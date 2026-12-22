use super::*;
use crate::{
    folder::OpenFolder,
    open_menu::Menu,
    shortcuts,
    tasks_ui::CreateTask,
    workbench::machines::{self, testing},
};
use gpui::{Entity, KeyBinding, Modifiers, TestAppContext, VisualTestContext};
use soyeht_client::{Event, machines::MachineId};
use soyeht_protocol::client_policy::MACHINE_FOLDER_NOT_CHOOSABLE;

fn listing(path: &str, parent: &str, folders: &[&str]) -> FolderListResult {
    FolderListResult {
        path: path.to_owned(),
        parent: Some(parent.to_owned()),
        roots: None,
        folders: folders.iter().map(|name| (*name).to_owned()).collect(),
        truncated: false,
    }
}

fn home() -> FolderListResult {
    listing("/home/ana", "/home", &["api", "web"])
}

fn api() -> FolderListResult {
    listing("/home/ana/api", "/home/ana", &[])
}

fn web() -> FolderListResult {
    listing("/home/ana/web", "/home/ana", &["site"])
}

/// The window hears `event` about the last request it made, and settles.
fn hear(cx: &mut TestAppContext, workbench: &Entity<Workbench>, event: impl FnOnce(u64) -> Event) {
    workbench.update(cx, |this, cx| {
        let event = event(testing::last_ticket(this));
        testing::tell(this, vec![event], cx);
    });
    cx.run_until_parked();
}

/// The engine answers the last request with `listed`.
fn answer(cx: &mut TestAppContext, workbench: &Entity<Workbench>, listed: FolderListResult) {
    hear(cx, workbench, |ticket| Event::FolderListed {
        ticket,
        listing: listed,
    });
}

/// The engine refuses the last request.
fn refuse(cx: &mut TestAppContext, workbench: &Entity<Workbench>) {
    let why = "This folder cannot be read.";
    hear(cx, workbench, |ticket| Event::FolderListFailed {
        ticket,
        why,
    });
}

/// The folder the picker would choose now; none while it is closed or has none.
fn shown(cx: &TestAppContext, workbench: &Entity<Workbench>) -> Option<String> {
    cx.read(|cx| {
        let choice = workbench.read(cx).folder_choice.as_ref()?;
        choice.picker().folder().map(str::to_owned)
    })
}

fn open_now(cx: &TestAppContext, workbench: &Entity<Workbench>) -> bool {
    cx.read(|cx| workbench.read(cx).folder_choice.is_some())
}

fn start_folder(cx: &TestAppContext, workbench: &Entity<Workbench>) -> String {
    cx.read(|cx| {
        let start = workbench.read(cx).start.as_ref().unwrap();
        start.form.directory.clone()
    })
}

/// The window drawn with the app's key for a form's main button, as `app::run` binds it.
fn drawn<'a>(
    cx: &'a mut TestAppContext,
    workbench: &Entity<Workbench>,
) -> &'a mut VisualTestContext {
    cx.update(|cx| {
        cx.bind_keys([KeyBinding::new(
            &shortcuts::CREATE_TASK.binding(),
            CreateTask,
            Some("Workbench"),
        )]);
    });
    testing::draw(cx, workbench)
}

/// The picker opened from the welcome of a listing machine, drawn before any answer.
fn picking(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let workbench = testing::listing_window(cx);
    workbench.update(cx, Workbench::choose_folder);
    let window = drawn(cx, &workbench);
    (workbench, window)
}

/// The start form of a listing machine, whose folder is `/before`, with the picker it opened
/// showing the home folder.
fn picking_for_the_start_form(
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let workbench = testing::listing_window(cx);
    workbench.update(cx, |this, cx| {
        this.open_start(cx);
        this.set_start_folder("/before", cx);
        this.choose_start_folder(cx);
    });
    let window = drawn(cx, &workbench);
    answer(window, &workbench, home());
    (workbench, window)
}

fn click(window: &mut VisualTestContext, selector: &'static str) {
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"));
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
}

/// Presses `keys`, and the engine answers what they asked with `listed`.
fn press(
    window: &mut VisualTestContext,
    workbench: &Entity<Workbench>,
    keys: &str,
    listed: FolderListResult,
) {
    window.simulate_keystrokes(keys);
    answer(window, workbench, listed);
}

#[gpui::test]
fn every_way_to_a_folder_opens_the_list_of_a_machine_that_lists_its_folders(
    cx: &mut TestAppContext,
) {
    // The welcome's button and the "+" menu's row, the start form's chip, and the Open Folder
    // action of the menu and its key.
    let ways: [fn(&Entity<Workbench>, &mut VisualTestContext); 3] = [
        |workbench, window| workbench.update(window, Workbench::choose_folder),
        |workbench, window| workbench.update(window, Workbench::choose_start_folder),
        |workbench, window| {
            workbench.update_in(window, |this, window, cx| {
                this.open_folder_action(&OpenFolder, window, cx);
            });
        },
    ];
    for way in ways {
        let workbench = testing::listing_window(cx);
        let window = drawn(cx, &workbench);
        way(&workbench, window);
        window.run_until_parked();
        assert!(open_now(window, &workbench));
        assert!(!window.did_prompt_for_paths(), "no dialog of this computer");
    }
}

#[gpui::test]
fn no_place_says_a_folder_cannot_be_chosen_on_a_machine_that_lists_its_folders(
    cx: &mut TestAppContext,
) {
    let places: [fn(&mut Workbench, &mut Context<Workbench>); 3] = [
        |this, cx| {
            let empty = testing::empty_listing_snapshot();
            testing::tell(this, vec![Event::Connected(empty)], cx);
        },
        |this, cx| this.toggle_menu(Menu::NewPane, cx),
        |this, cx| {
            this.open_start(cx);
            this.toggle_menu(Menu::StartFolder, cx);
        },
    ];
    for place in places {
        let workbench = testing::listing_window(cx);
        workbench.update(cx, place);
        assert!(!testing::draws(cx, &workbench, "folder-refusal"));
    }
    // An engine from before `folder.list` still has the sentence, and no picker.
    let workbench = testing::window(cx, true);
    workbench.update(cx, Workbench::choose_folder);
    assert!(!open_now(cx, &workbench));
    cx.read(|cx| {
        let said = workbench.read(cx).state.problem();
        assert_eq!(said, Some(MACHINE_FOLDER_NOT_CHOOSABLE));
    });
}

#[gpui::test]
fn the_picker_draws_that_it_reads_then_the_folders_or_that_there_are_none(cx: &mut TestAppContext) {
    let (workbench, window) = picking(cx);
    assert!(window.debug_bounds("folder-picker").is_some());
    assert!(window.debug_bounds("folder-picker-loading").is_some());
    assert!(window.debug_bounds("folder-row-0").is_none());

    answer(window, &workbench, home());
    assert!(window.debug_bounds("folder-row-1").is_some());
    assert!(window.debug_bounds("folder-picker-loading").is_none());
    assert!(
        window
            .debug_bounds("folder-picker-no-folder-keys")
            .is_none()
    );

    click(window, "folder-row-0");
    answer(window, &workbench, api());
    assert!(window.debug_bounds("folder-picker-empty").is_some());
    // With no folder to open, the line under the list names only the key that chooses.
    assert!(
        window
            .debug_bounds("folder-picker-no-folder-keys")
            .is_some()
    );
}

/// The root of `drive` on a machine with two.
fn drive(drive: &str) -> FolderListResult {
    FolderListResult {
        path: drive.to_owned(),
        parent: None,
        roots: Some(vec![r"C:\".to_owned(), r"D:\".to_owned()]),
        folders: Vec::new(),
        truncated: false,
    }
}

#[gpui::test]
fn at_the_root_of_a_drive_the_other_drive_is_a_row_to_go_to(cx: &mut TestAppContext) {
    let (workbench, window) = picking(cx);
    answer(window, &workbench, drive(r"C:\"));
    assert!(window.debug_bounds("folder-row-0").is_some());
    assert!(window.debug_bounds("folder-row-1").is_none());
    assert!(window.debug_bounds("folder-picker-empty").is_none());
    assert!(
        window
            .debug_bounds("folder-picker-no-folder-keys")
            .is_none()
    );

    click(window, "folder-row-0");
    answer(window, &workbench, drive(r"D:\"));
    assert_eq!(shown(window, &workbench).as_deref(), Some(r"D:\"));
    press(window, &workbench, "enter", drive(r"C:\"));
    assert_eq!(shown(window, &workbench).as_deref(), Some(r"C:\"));
}

#[gpui::test]
fn a_folder_that_cannot_be_read_says_so_and_nothing_listed_can_be_asked_again(
    cx: &mut TestAppContext,
) {
    let (workbench, window) = picking(cx);
    refuse(window, &workbench);
    assert!(window.debug_bounds("folder-picker-failed").is_some());

    click(window, "folder-picker-again");
    assert!(window.debug_bounds("folder-picker-loading").is_some());
    answer(window, &workbench, home());
    assert!(window.debug_bounds("folder-picker-failed").is_none());

    // A folder of the list that cannot be read leaves the list, with the reason under it.
    click(window, "folder-row-1");
    refuse(window, &workbench);
    assert!(window.debug_bounds("folder-picker-failed").is_some());
    assert!(window.debug_bounds("folder-row-1").is_some());
    assert_eq!(shown(window, &workbench).as_deref(), Some("/home/ana"));
}

#[gpui::test]
fn the_pointer_goes_into_a_folder_up_and_chooses_it(cx: &mut TestAppContext) {
    let (workbench, window) = picking_for_the_start_form(cx);
    click(window, "folder-row-1");
    assert_eq!(shown(window, &workbench), None, "nothing while it is asked");
    answer(window, &workbench, web());
    click(window, "folder-picker-up");
    answer(window, &workbench, home());
    assert_eq!(shown(window, &workbench).as_deref(), Some("/home/ana"));
    click(window, "folder-row-1");
    answer(window, &workbench, web());
    click(window, "folder-picker-choose");
    assert!(!open_now(window, &workbench));
    assert_eq!(start_folder(window, &workbench), "/home/ana/web");
}

#[gpui::test]
fn cancel_closes_the_picker_and_chooses_nothing(cx: &mut TestAppContext) {
    for way in ["folder-picker-cancel", "folder-picker-close", "escape"] {
        let (workbench, window) = picking_for_the_start_form(cx);
        if way == "escape" {
            window.simulate_keystrokes("escape");
            window.run_until_parked();
        } else {
            click(window, way);
        }
        assert!(!open_now(window, &workbench), "{way}");
        assert_eq!(start_folder(window, &workbench), "/before");
        // The keyboard is back in the form's message line.
        window.simulate_input("hello");
        let typed = window.read(|cx| {
            let start = workbench.read(cx).start.as_ref().unwrap();
            start.field.read(cx).draft().text().to_owned()
        });
        assert_eq!(typed, "hello", "{way}");
    }
}

#[gpui::test]
fn the_keys_move_in_the_list_and_the_forms_key_chooses_the_folder_shown(cx: &mut TestAppContext) {
    let (workbench, window) = picking_for_the_start_form(cx);
    press(window, &workbench, "down down enter", web());
    assert_eq!(shown(window, &workbench).as_deref(), Some("/home/ana/web"));
    press(window, &workbench, "left", home());
    // The folder just left is highlighted, so Right goes back into it.
    press(window, &workbench, "right", web());
    assert_eq!(shown(window, &workbench).as_deref(), Some("/home/ana/web"));
    press(window, &workbench, "backspace", home());
    // A chord is none of these keys: it moves nothing and asks for nothing.
    let at = |cx: &VisualTestContext| {
        cx.read(|cx| {
            let choice = workbench.read(cx).folder_choice.as_ref().unwrap();
            (choice.picker().row(), choice.picker().loading())
        })
    };
    let before = at(window);
    window.simulate_keystrokes("shift-up alt-enter shift-backspace alt-escape");
    window.run_until_parked();
    assert_eq!(at(window), before);
    press(window, &workbench, "up enter", api());
    window.simulate_keystrokes(&shortcuts::CREATE_TASK.binding());
    window.run_until_parked();
    assert!(!open_now(window, &workbench));
    assert_eq!(start_folder(window, &workbench), "/home/ana/api");
}

#[gpui::test]
fn the_folder_chosen_is_opened_as_a_workspace_of_that_machine(cx: &mut TestAppContext) {
    // A folder that is a workspace brings it forward.
    let workbench = testing::listing_window(cx);
    workbench.update(cx, Workbench::choose_folder);
    let two = listing("/not-here/two", "/not-here", &[]);
    answer(cx, &workbench, two);
    workbench.update(cx, choose);
    let selected = cx.read(|cx| workbench.read(cx).state.selected_workspace_id());
    assert_eq!(selected.as_deref(), Some("two"));

    // A machine with no workspace gets its first one: the engine is asked for it.
    let workbench = testing::listing_window(cx);
    workbench.update(cx, |this, cx| {
        let empty = testing::empty_listing_snapshot();
        testing::tell(this, vec![Event::Connected(empty)], cx);
        this.choose_folder(cx);
    });
    answer(cx, &workbench, home());
    let asked = cx.read(|cx| testing::last_ticket(workbench.read(cx)));
    workbench.update(cx, choose);
    cx.read(|cx| {
        let window = workbench.read(cx);
        assert_eq!(testing::last_ticket(window), asked + 1, "workspace.create");
        assert_eq!(window.state.problem(), None);
        assert!(window.folder_choice.is_none());
    });
}

#[gpui::test]
fn nothing_under_the_picker_acts_or_takes_a_key(cx: &mut TestAppContext) {
    let workbench = testing::listing_window(cx);
    let window = drawn(cx, &workbench);
    let takes_keys = |window: &mut VisualTestContext| {
        window.update(|window, cx| {
            let workbench = workbench.read(cx);
            (
                workbench.keys_target(window, cx).is_some(),
                workbench.sheet_is_modal(),
            )
        })
    };
    assert_eq!(takes_keys(window), (true, false), "the terminal in front");
    workbench.update(window, Workbench::choose_folder);
    window.run_until_parked();
    assert_eq!(takes_keys(window), (false, true));
    workbench.update(window, close);
    window.run_until_parked();
    assert_eq!(takes_keys(window), (true, false));
}

#[gpui::test]
fn a_listing_that_arrives_after_the_machine_in_view_changed_opens_nothing(cx: &mut TestAppContext) {
    let workbench = testing::listing_window(cx);
    let (remote, ticket) = workbench.update(cx, |this, cx| {
        this.choose_folder(cx);
        let remote = this.machines.in_view().clone();
        let ticket = testing::last_ticket(this);
        machines::switch(this, &MachineId::local(), cx);
        (remote, ticket)
    });
    assert!(!open_now(cx, &workbench), "it was of the machine left");
    let late = |_| Event::FolderListed {
        ticket,
        listing: home(),
    };
    hear(cx, &workbench, late);
    assert!(!open_now(cx, &workbench));
    workbench.update(cx, |this, cx| machines::switch(this, &remote, cx));
    hear(cx, &workbench, late);
    assert!(!open_now(cx, &workbench));
}

#[gpui::test]
fn choose_keeps_the_picker_while_the_machine_is_out_of_reach(cx: &mut TestAppContext) {
    let (workbench, window) = picking_for_the_start_form(cx);
    workbench.update(window, |this, cx| {
        testing::tell(this, vec![Event::Disconnected("gone".into())], cx);
        choose(this, cx);
    });
    assert!(open_now(window, &workbench));
    assert_eq!(start_folder(window, &workbench), "/before");
}
