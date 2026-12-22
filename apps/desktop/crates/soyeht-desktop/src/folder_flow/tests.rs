use super::*;
use crate::{
    folder::OpenFolder,
    open_menu::Menu,
    shortcuts,
    tasks_ui::CreateTask,
    workbench::machines::{self, testing},
};
use gpui::{Entity, KeyBinding, Modifiers, TestAppContext, VisualTestContext};
use soyeht_client::{Event, Snapshot, machines::MachineId};
use soyeht_protocol::client_policy::MACHINE_FOLDER_NOT_CHOOSABLE;

fn listing(path: &str, parent: Option<&str>, folders: &[&str]) -> FolderListResult {
    FolderListResult {
        path: path.to_owned(),
        parent: parent.map(str::to_owned),
        folders: folders.iter().map(|name| (*name).to_owned()).collect(),
        truncated: false,
    }
}

fn home() -> FolderListResult {
    listing("/home/ana", Some("/home"), &["api", "web"])
}

/// The engine answers the last request with `listed`.
fn answer(cx: &mut TestAppContext, workbench: &Entity<Workbench>, listed: FolderListResult) {
    workbench.update(cx, |this, cx| {
        let ticket = testing::last_ticket(this);
        let event = Event::FolderListed {
            ticket,
            listing: listed,
        };
        testing::tell(this, vec![event], cx);
    });
}

/// The engine refuses the last request.
fn refuse(cx: &mut TestAppContext, workbench: &Entity<Workbench>) {
    workbench.update(cx, |this, cx| {
        let event = Event::FolderListFailed {
            ticket: testing::last_ticket(this),
            why: "This folder cannot be read.",
        };
        testing::tell(this, vec![event], cx);
    });
}

/// The folder the picker would choose now; none while it is closed or has none.
fn shown(cx: &TestAppContext, workbench: &Entity<Workbench>) -> Option<String> {
    cx.read(|cx| {
        let choice = workbench.read(cx).folder_choice.as_ref()?;
        choice.picker.folder().map(str::to_owned)
    })
}

fn open(cx: &TestAppContext, workbench: &Entity<Workbench>) -> bool {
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

fn click(window: &mut VisualTestContext, selector: &'static str) {
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"));
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
}

#[gpui::test]
fn every_way_to_a_folder_opens_the_list_of_a_machine_that_lists_its_folders(
    cx: &mut TestAppContext,
) {
    // The welcome's button and the "+" menu's row, then the start form's chip.
    let ways: [fn(&mut Workbench, &mut Context<Workbench>); 2] =
        [Workbench::choose_folder, Workbench::choose_start_folder];
    for way in ways {
        let workbench = testing::listing_window(cx);
        workbench.update(cx, way);
        assert!(open(cx, &workbench));
        assert!(!cx.did_prompt_for_paths(), "no dialog of this computer");
    }
    // The Open Folder action of the menu and its key.
    let workbench = testing::listing_window(cx);
    let window = cx.add_empty_window();
    window.update(|window, cx| {
        workbench.update(cx, |this, cx| {
            this.open_folder_action(&OpenFolder, window, cx);
        });
    });
    assert!(cx.read(|cx| workbench.read(cx).folder_choice.is_some()));
    assert!(!cx.did_prompt_for_paths());
}

#[gpui::test]
fn no_place_says_a_folder_cannot_be_chosen_on_a_machine_that_lists_its_folders(
    cx: &mut TestAppContext,
) {
    let places: [fn(&mut Workbench, &mut Context<Workbench>); 3] = [
        |this, cx| {
            let empty = Snapshot {
                capabilities: testing::listing_snapshot().capabilities,
                ..Snapshot::default()
            };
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
    assert!(!open(cx, &workbench));
    let said = cx.read(|cx| workbench.read(cx).state.problem().map(str::to_owned));
    assert_eq!(said.as_deref(), Some(MACHINE_FOLDER_NOT_CHOOSABLE));
}

#[gpui::test]
fn the_picker_draws_that_it_reads_then_the_folders_or_that_there_are_none(cx: &mut TestAppContext) {
    let workbench = testing::listing_window(cx);
    workbench.update(cx, Workbench::choose_folder);
    let window = drawn(cx, &workbench);
    assert!(window.debug_bounds("folder-picker").is_some());
    assert!(window.debug_bounds("folder-picker-loading").is_some());
    assert!(window.debug_bounds("folder-row-0").is_none());

    answer(window, &workbench, home());
    window.run_until_parked();
    assert!(window.debug_bounds("folder-row-1").is_some());
    assert!(window.debug_bounds("folder-picker-loading").is_none());

    click(window, "folder-row-0");
    answer(
        window,
        &workbench,
        listing("/home/ana/api", Some("/home/ana"), &[]),
    );
    window.run_until_parked();
    assert!(window.debug_bounds("folder-picker-empty").is_some());
}

#[gpui::test]
fn a_folder_that_cannot_be_read_says_so_and_nothing_listed_can_be_asked_again(
    cx: &mut TestAppContext,
) {
    let workbench = testing::listing_window(cx);
    workbench.update(cx, Workbench::choose_folder);
    let window = drawn(cx, &workbench);
    refuse(window, &workbench);
    window.run_until_parked();
    assert!(window.debug_bounds("folder-picker-failed").is_some());

    click(window, "folder-picker-again");
    assert!(window.debug_bounds("folder-picker-loading").is_some());
    answer(window, &workbench, home());
    window.run_until_parked();
    assert!(window.debug_bounds("folder-picker-failed").is_none());

    // A folder of the list that cannot be read leaves the list, with the reason under it.
    click(window, "folder-row-1");
    refuse(window, &workbench);
    window.run_until_parked();
    assert!(window.debug_bounds("folder-picker-failed").is_some());
    assert!(window.debug_bounds("folder-row-1").is_some());
    assert_eq!(shown(window, &workbench).as_deref(), Some("/home/ana"));
}

#[gpui::test]
fn the_pointer_goes_into_a_folder_up_and_chooses_it(cx: &mut TestAppContext) {
    let workbench = testing::listing_window(cx);
    workbench.update(cx, |this, cx| {
        this.open_start(cx);
        this.choose_start_folder(cx);
    });
    let window = drawn(cx, &workbench);
    answer(window, &workbench, home());
    window.run_until_parked();
    click(window, "folder-row-1");
    assert_eq!(shown(window, &workbench), None, "nothing while it is asked");
    let web = listing("/home/ana/web", Some("/home/ana"), &["site"]);
    answer(window, &workbench, web.clone());
    window.run_until_parked();
    click(window, "folder-picker-up");
    answer(window, &workbench, home());
    window.run_until_parked();
    assert_eq!(shown(window, &workbench).as_deref(), Some("/home/ana"));
    click(window, "folder-row-1");
    answer(window, &workbench, web);
    window.run_until_parked();
    click(window, "folder-picker-choose");
    assert!(!open(window, &workbench));
    assert_eq!(start_folder(window, &workbench), "/home/ana/web");
}

#[gpui::test]
fn cancel_closes_the_picker_and_chooses_nothing(cx: &mut TestAppContext) {
    for way in ["folder-picker-cancel", "escape"] {
        let workbench = testing::listing_window(cx);
        workbench.update(cx, |this, cx| {
            this.open_start(cx);
            this.set_start_folder("/before", cx);
            this.choose_start_folder(cx);
        });
        let window = drawn(cx, &workbench);
        answer(window, &workbench, home());
        window.run_until_parked();
        if way == "escape" {
            window.simulate_keystrokes("escape");
        } else {
            click(window, way);
        }
        window.run_until_parked();
        assert!(!open(window, &workbench), "{way}");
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
    let workbench = testing::listing_window(cx);
    workbench.update(cx, |this, cx| {
        this.open_start(cx);
        this.choose_start_folder(cx);
    });
    let window = drawn(cx, &workbench);
    answer(window, &workbench, home());
    window.run_until_parked();
    window.simulate_keystrokes("down down enter");
    answer(
        window,
        &workbench,
        listing("/home/ana/web", Some("/home/ana"), &["a"]),
    );
    window.run_until_parked();
    assert_eq!(shown(window, &workbench).as_deref(), Some("/home/ana/web"));
    window.simulate_keystrokes("left");
    answer(window, &workbench, home());
    window.run_until_parked();
    // The folder just left is highlighted, so Right goes back into it.
    window.simulate_keystrokes("right");
    answer(
        window,
        &workbench,
        listing("/home/ana/web", Some("/home/ana"), &["a"]),
    );
    window.run_until_parked();
    window.simulate_keystrokes("backspace");
    answer(window, &workbench, home());
    window.run_until_parked();
    window.simulate_keystrokes("up enter");
    answer(
        window,
        &workbench,
        listing("/home/ana/api", Some("/home/ana"), &[]),
    );
    window.run_until_parked();
    window.simulate_keystrokes(&shortcuts::CREATE_TASK.binding());
    window.run_until_parked();
    assert!(!open(window, &workbench));
    assert_eq!(start_folder(window, &workbench), "/home/ana/api");
}

#[gpui::test]
fn the_folder_chosen_is_opened_as_a_workspace_of_that_machine(cx: &mut TestAppContext) {
    // A folder that is a workspace brings it forward.
    let workbench = testing::listing_window(cx);
    workbench.update(cx, Workbench::choose_folder);
    answer(
        cx,
        &workbench,
        listing("/not-here/two", Some("/not-here"), &[]),
    );
    workbench.update(cx, Workbench::choose_listed_folder);
    let selected = cx.read(|cx| workbench.read(cx).state.selected_workspace_id());
    assert_eq!(selected.as_deref(), Some("two"));

    // A machine with no workspace gets its first one: the engine is asked for it.
    let workbench = testing::listing_window(cx);
    workbench.update(cx, |this, cx| {
        let empty = Snapshot {
            capabilities: testing::listing_snapshot().capabilities,
            ..Snapshot::default()
        };
        testing::tell(this, vec![Event::Connected(empty)], cx);
        this.choose_folder(cx);
    });
    answer(cx, &workbench, home());
    let asked = cx.read(|cx| testing::last_ticket(workbench.read(cx)));
    workbench.update(cx, Workbench::choose_listed_folder);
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
    workbench.update(window, Workbench::close_folder_picker);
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
    assert!(!open(cx, &workbench), "it was of the machine left");
    let late = || Event::FolderListed {
        ticket,
        listing: home(),
    };
    workbench.update(cx, |this, cx| testing::tell(this, vec![late()], cx));
    assert!(!open(cx, &workbench));
    workbench.update(cx, |this, cx| {
        machines::switch(this, &remote, cx);
        testing::tell(this, vec![late()], cx);
    });
    assert!(!open(cx, &workbench));
}

#[gpui::test]
fn choose_keeps_the_picker_while_the_machine_is_out_of_reach(cx: &mut TestAppContext) {
    let workbench = testing::listing_window(cx);
    workbench.update(cx, |this, cx| {
        this.open_start(cx);
        this.choose_start_folder(cx);
    });
    answer(cx, &workbench, home());
    workbench.update(cx, |this, cx| {
        testing::tell(this, vec![Event::Disconnected("gone".into())], cx);
        this.choose_listed_folder(cx);
    });
    assert!(open(cx, &workbench));
    assert_eq!(start_folder(cx, &workbench), "/not-here/work");
}
