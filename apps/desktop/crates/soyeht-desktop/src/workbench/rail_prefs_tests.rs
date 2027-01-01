//! Keyboard access for the rail, the Preferences shortcut, and the Preferences sheet.

use super::{
    Workbench,
    keyboard_tests::{Person, composer, window_itself},
    machines::testing,
};
use crate::{destination::Destination, open_menu::Menu, prefs::Section, shortcuts::ON_MAC};
use gpui::{
    Focusable, Keystroke, Modifiers, MouseButton, Pixels, Point, TestAppContext, point, px,
};
use soyeht_client::{Command, Event};
use soyeht_protocol::{UsageProvider, UsageReading};

fn prefs_keystroke() -> &'static str {
    if ON_MAC { "cmd-," } else { "ctrl-," }
}

fn usage_reading() -> UsageReading {
    testing::typed(serde_json::json!({
        "provider": "claude",
        "state": "ok",
        "source": "cli",
        "fetchedAt": "2026-01-01T00:00:00Z",
        "primary": { "label": "5h", "used": 0.4, "resetsAt": "2026-01-01T05:00:00Z" }
    }))
}

fn one_skill() -> Event {
    Event::Skills {
        workspace_id: None,
        listing: testing::typed(serde_json::json!({
            "userDirectory": "/tmp/skills",
            "items": [{
                "name": "review",
                "description": "Checks diffs",
                "path": "/tmp/skills/review/SKILL.md",
                "scope": "user",
                "revision": "1",
                "editable": true
            }]
        })),
    }
}

fn tab_times(person: &mut Person, count: usize) {
    for _ in 0..count {
        person.keys("tab");
    }
}

fn bounds_center(person: &mut Person, selector: &'static str) -> Point<Pixels> {
    person
        .window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing selector {selector}"))
        .center()
}

fn mouse_press(person: &mut Person, down: Point<Pixels>, up: Point<Pixels>) {
    person
        .window
        .simulate_mouse_down(down, MouseButton::Left, Modifiers::none());
    person
        .window
        .simulate_mouse_up(up, MouseButton::Left, Modifiers::none());
    person.window.run_until_parked();
}

fn click_selector(person: &mut Person, selector: &'static str) {
    let at = bounds_center(person, selector);
    mouse_press(person, at, at);
}

fn press_and_cancel(person: &mut Person, selector: &'static str) {
    let at = bounds_center(person, selector);
    mouse_press(person, at, point(px(0.0), px(0.0)));
}

#[track_caller]
fn closes_prefs(person: &mut Person) {
    person.escapes();
    person.sees(|this| !this.prefs_open());
}

fn prefs_with_skill(cx: &mut TestAppContext) -> Person<'_> {
    let mut person = Person::at(testing::agent_window(cx), cx);
    person.is_told(one_skill());
    person.opens(Menu::Settings);
    person
}

fn tell_harnesses(person: &mut Person, with_modes: bool) {
    person.does(|this, _, cx| {
        crate::prefs::tests::fail_harnesses(this, cx);
        testing::tell(this, vec![harnesses_event(with_modes)], cx);
    });
}

fn harnesses_event(with_modes: bool) -> Event {
    let options = if with_modes {
        serde_json::json!([{
            "id": "mode", "name": "Mode", "type": "select", "category": "mode",
            "currentValue": "default",
            "options": [
                {"value": "default", "name": "Default"},
                {"value": "plan", "name": "Plan"}
            ]
        }])
    } else {
        serde_json::json!([])
    };
    Event::Harnesses(
        vec![testing::typed(serde_json::json!({
            "id": "claude", "name": "Claude", "available": true,
            "capabilities": [], "options": options, "authMethods": []
        }))],
        None,
    )
}

fn open_task_detail(person: &mut Person) {
    let mut shot = testing::snapshot("agent");
    shot.tasks = vec![serde_json::json!({
        "taskId": "task-1",
        "workspaceId": "w",
        "title": "Fix focus",
        "description": "Keep focus in sheet",
        "mustNotChange": "Nothing",
        "state": "todo",
        "priority": "high",
        "blocking": { "kind": "question", "reason": "Waiting on answer" },
        "currentAttempt": 0,
        "createdAt": "2026-01-01T00:00:00Z",
        "updatedAt": "2026-01-01T00:00:00Z"
    })];
    person.is_told(Event::Connected(shot));
    person.does(|this, _, cx| {
        this.select_destination(Destination::Tasks, cx);
        this.open_task("w", "task-1", cx);
    });
}

#[gpui::test]
fn preferences_shortcut_opens_from_panes_and_ignores_modal_sheets(cx: &mut TestAppContext) {
    // From a terminal pane: shortcut opens Preferences without sending bytes to the terminal,
    // while Tab still reaches the terminal when Preferences is closed.
    let mut person = Person::at(testing::window(cx, false), cx);
    person.does(|this, _, _| this.sent.clear());
    person.keys("tab");
    person.sees(|this| {
        this.sent
            .iter()
            .any(|cmd| matches!(cmd, Command::Input { bytes, .. } if bytes == b"\t"))
    });

    person.does(|this, _, _| this.sent.clear());
    person.keys(prefs_keystroke());
    person.sees(|this| {
        this.prefs_open()
            && !this
                .sent
                .iter()
                .any(|cmd| matches!(cmd, Command::Input { .. }))
    });
    closes_prefs(&mut person);

    // Under a modal sheet (front_modal is Some), the shortcut does nothing.
    person.opens(Menu::NewPane);
    person.keys(prefs_keystroke());
    person.sees(|this| !this.prefs_open() && this.menus.is_open(&Menu::NewPane));
    person.escapes();

    // From an agent pane with the composer focused, the shortcut opens Preferences.
    let mut agent = Person::agent("idle", cx);
    agent.types_in(composer);
    agent.keys(prefs_keystroke());
    agent.sees(Workbench::prefs_open);
}

#[gpui::test]
fn rail_places_usage_rings_and_settings_gear_are_tab_stops_when_free(cx: &mut TestAppContext) {
    let mut person = Person::at(testing::window(cx, false), cx);
    person.is_told(Event::Usage(vec![usage_reading()]));
    person.does(|this, _, cx| this.select_destination(Destination::Phone, cx));
    person.types_in(window_itself);

    // Tab reaches the rail places (Agents, then Editor) and Enter selects Editor.
    tab_times(&mut person, 2);
    person.activates("enter");
    person.sees(|this| this.destination == Destination::Editor);

    // From Phone again, Tab past the 9 places to the usage ring; Enter opens Usage.
    person.does(|this, _, cx| this.select_destination(Destination::Phone, cx));
    tab_times(&mut person, Destination::ALL.len() + 1);
    person.activates("enter");
    person.sees(|this| {
        this.prefs_open()
            && this.prefs.section() == Section::Usage
            && this.prefs.usage_provider == Some(UsageProvider::Claude)
    });
    closes_prefs(&mut person);

    // Shift+Tab from the window wraps to the Settings gear; Space opens Preferences.
    person.does(|this, _, cx| {
        this.prefs.section = Some(Section::Harnesses);
        this.select_destination(Destination::Phone, cx);
    });
    person.keys("shift-tab");
    person.activates("space");
    person.sees(|this| this.prefs_open() && this.prefs.section() == Section::Harnesses);
}

#[gpui::test]
fn preferences_sections_and_page_controls_are_keyboard_operable(cx: &mut TestAppContext) {
    let mut person = prefs_with_skill(cx);

    // Opening Preferences focuses the section in view (Harnesses), not the bare window.
    person.types_in(|this, cx| this.prefs.section_handle(Section::Harnesses, cx));

    // Up/Down move among sections; Enter and Space select the focused section.
    for (step, press, expected) in [
        ("down", "enter", Section::Usage),
        ("down", "space", Section::Skills),
        ("up", "enter", Section::Usage),
        ("down", "enter", Section::Skills),
    ] {
        person.keys(step);
        person.activates(press);
        person.sees(|this| this.prefs.section() == expected);
    }

    // Tab past Voice and Privacy to "New Skill" on the Skills page and open the form.
    tab_times(&mut person, 3);
    person.activates("enter");
    person.sees(|this| this.prefs.skill_form_shown());

    // Text fields take part in Tab order and keep Up, Down, Space, and Enter for themselves.
    let (name, desc) = person.does(|this, _, _| {
        let form = this.prefs.skill_form.as_ref().unwrap();
        (form.name.clone(), form.description.clone())
    });
    person.types_in(|_, cx| name.focus_handle(cx));
    person.keys("space up down");
    person.sees(|this| this.prefs.section() == Section::Skills && this.prefs.skill_form_shown());
    person.keys("tab");
    person.types_in(|_, cx| desc.focus_handle(cx));

    // Escape closes the form first, then Preferences.
    person.escapes();
    person.sees(|this| !this.prefs.skill_form_shown() && this.prefs_open());
    closes_prefs(&mut person);
}

#[gpui::test]
fn destructive_buttons_in_preferences_refuse_held_key_repeat(cx: &mut TestAppContext) {
    let mut person = prefs_with_skill(cx);
    person.does(|this, _, cx| this.select_section(Section::Skills, cx));
    person.does(|this, window, cx| {
        let handle = this.prefs.section_handle(Section::Skills, cx);
        window.focus(&handle, cx);
    });

    // Tab past Voice, Privacy, and New Skill to the Delete button on the skill row.
    tab_times(&mut person, 4);
    person.activates("enter");
    person.sees(|this| this.prefs.skill_to_delete.as_deref() == Some("review"));

    // Held repeat of Enter or Space (down, held down, up) must NOT confirm deletion.
    person.does(|this, _, _| this.sent.clear());
    for key in ["enter", "space"] {
        let stroke = Keystroke::parse(key).unwrap();
        person.holds_for_nothing(&stroke);
    }

    // A held key that began on another control must not press Delete on release either.
    let enter = Keystroke::parse("enter").unwrap();
    person.keys("shift-tab");
    person.presses_down(&enter, false);
    person.keys("tab");
    person.presses_down(&enter, true);
    person.lets_go_for_nothing(&enter);
    person.sees(|this| this.prefs.skill_to_delete.as_deref() == Some("review"));

    // A fresh non-held press confirms deletion.
    person.activates("enter");
    person.sees(|this| {
        this.prefs.skill_to_delete.is_none()
            && this
                .sent
                .iter()
                .any(|cmd| matches!(cmd, Command::DeleteSkill { name } if name == "review"))
    });
}

#[gpui::test]
fn closing_preferences_outside_or_via_gear_restores_pane_focus(cx: &mut TestAppContext) {
    let mut person = Person::agent("idle", cx);
    person.does(|_, window, _| window.resize(gpui::size(px(1280.0), px(800.0))));
    person.opens(Menu::Settings);
    // Move focus off the initial section handle onto another control inside Preferences.
    tab_times(&mut person, 2);
    // Click outside the Preferences sheet (top-left corner).
    let corner = point(px(4.0), px(4.0));
    mouse_press(&mut person, corner, corner);
    person.sees(|this| !this.prefs_open());
    person.types_in(composer);

    // Clicking the Settings gear while Preferences is open closes it and restores focus.
    let mut gear = Person::agent("idle", cx);
    gear.does(|_, window, _| window.resize(gpui::size(px(1280.0), px(800.0))));
    gear.opens(Menu::Settings);
    click_selector(&mut gear, "rail-settings");
    gear.sees(|this| !this.prefs_open());
    gear.types_in(composer);
}

#[gpui::test]
fn mouse_press_on_buttons_never_steals_focus_from_pane(cx: &mut TestAppContext) {
    let mut person = Person::agent("idle", cx);
    person.is_told(Event::Usage(vec![usage_reading()]));

    // Pressing and cancelling on rail places, usage ring, and settings gear leaves composer focused.
    for selector in ["rail-Agents", "usage-Claude", "rail-settings"] {
        press_and_cancel(&mut person, selector);
        person.types_in(composer);
    }

    // Clicking a read-only default-mode chip in Preferences leaves focus on the section handle.
    person.opens(Menu::Settings);
    tell_harnesses(&mut person, false);
    let initial = person.does(|this, _, cx| this.prefs.section_handle(Section::Harnesses, cx));
    click_selector(&mut person, "default-mode-claude");
    person.types_in(|_, _| initial);
    person.escapes();
    person.types_in(composer);

    // Opening Move sheet and clicking Cancel restores focus to the composer.
    let mut moving = Person::at(testing::named_remote_window(cx, "box"), cx);
    moving.does(|this, _, cx| {
        testing::name_engines(this);
        testing::tell(this, vec![Event::Connected(testing::snapshot("agent"))], cx);
        this.state.focus_pane("t");
        crate::move_ui::open(this, "t", cx);
        // The carrier asks from a thread of its own; nothing of this test waits for it.
        this.move_updates = None;
    });
    moving.sees(|this| this.moving.as_ref().is_some_and(|m| m.shown));
    click_selector(&mut moving, "move-cancel");
    moving.sees(|this| this.moving.as_ref().is_none_or(|m| !m.shown));
    moving.types_in(composer);
}

/// Preferences open on agents that offer permission modes, or offer none.
fn with_harnesses(cx: &mut TestAppContext, modes: bool) -> Person<'_> {
    let mut person = Person::agent("idle", cx);
    person.opens(Menu::Settings);
    tell_harnesses(&mut person, modes);
    person
}

#[gpui::test]
fn preferences_mode_menu_takes_tab_and_picking_does_not_reopen(cx: &mut TestAppContext) {
    let mut person = with_harnesses(cx, true);

    // Tab from Harnesses section past Usage, Skills, Voice, Privacy, Rescan, Status to default-mode.
    tab_times(&mut person, 7);
    person.activates("enter");
    person.sees(|this| this.prefs.mode_menu.as_deref() == Some("claude"));

    // Tab while mode menu is open must stay on the menu and not move focus behind it.
    let before = person.does(|_, window, cx| window.focused(cx));
    person.keys("tab");
    assert_eq!(person.does(|_, window, cx| window.focused(cx)), before);

    // A press on another section closes the menu and leaves the keyboard on that section.
    person.does(|this, _, cx| {
        this.dismiss_menu(cx);
        this.select_section(Section::Usage, cx);
    });
    let usage = person.does(|this, _, cx| this.prefs.section_handle(Section::Usage, cx));
    person.types_in(|_, _| usage);

    person.does(|this, _, cx| this.select_section(Section::Harnesses, cx));
    tab_times(&mut person, 7);
    person.activates("enter");

    // Down highlights a mode; Enter sets it and closes the menu without reopening.
    person.does(|this, _, _| this.sent.clear());
    person.keys("down");
    person.activates("enter");
    person.sees(|this| {
        this.prefs.mode_menu.is_none()
            && this.sent.iter().any(
                |cmd| matches!(cmd, Command::SetDefaultMode { harness, .. } if harness == "claude"),
            )
    });

    // A press outside Preferences closes both, and no control of Preferences takes the keyboard.
    person.activates("enter");
    person.sees(|this| this.prefs.mode_menu.is_some());
    // However the list closes, the next one starts with no row chosen.
    for by_key in [true, false] {
        person.keys("down");
        assert!(person.does(|_, _, cx| crate::views::menus::active_row(cx).is_some()));
        if by_key {
            person.escapes();
        } else {
            person.does(|this, _, cx| this.dismiss_menu(cx));
        }
        person.sees(|this| this.prefs.mode_menu.is_none() && this.prefs_open());
        person.activates("enter");
        assert!(person.does(|_, _, cx| crate::views::menus::active_row(cx).is_none()));
    }
    person.does(|this, _, cx| {
        this.dismiss_menu(cx);
        this.dismiss_menu(cx);
    });
    person.types_in(composer);
}

#[gpui::test]
fn tab_in_preferences_stays_inside_sheet_and_skips_disabled_buttons(cx: &mut TestAppContext) {
    let mut person = Person::agent("idle", cx);
    open_task_detail(&mut person);
    person.opens_skill_form();

    // Tabbing around Preferences must never leave the Preferences sheet or land on disabled buttons.
    person.does(|this, _, _| this.sent.clear());
    for _ in 0..20 {
        person.keys("tab");
        assert!(person.does(|this, window, cx| {
            this.prefs_open() && this.prefs.contains_focus(window, cx)
        }));
    }

    // With task_sheet behind Preferences, Tabbing in Harnesses and activating never dispatches
    // or unblocks the task behind Preferences.
    person.does(|this, _, cx| this.select_section(Section::Harnesses, cx));
    person.does(|this, window, cx| {
        let h = this.prefs.section_handle(Section::Harnesses, cx);
        window.focus(&h, cx);
        this.sent.clear();
    });
    for _ in 0..15 {
        person.keys("tab");
        if person.does(|this, window, _| !this.prefs.section_has_focus(window)) {
            person.activates("enter");
            assert!(!person.sent_any(|cmd| {
                matches!(
                    cmd,
                    Command::DispatchTask { .. } | Command::UnblockTask { .. }
                )
            }));
            if !person.does(|this, _, _| this.prefs_open()) {
                person.opens(Menu::Settings);
            }
        }
    }
}

#[gpui::test]
fn preferences_mode_menu_steps_to_and_selects_default_mode(cx: &mut TestAppContext) {
    let mut person = with_harnesses(cx, true);
    person.does(|this, _, cx| this.toggle_mode_menu("claude", cx));

    let mut row_after = |key| {
        person.keys(key);
        person.does(|_, _, cx| crate::views::menus::active_row(cx))
    };
    assert_eq!(row_after("down"), Some(0));
    assert_eq!(row_after("down"), Some(1));
    assert_eq!(row_after("down"), Some(2));
    assert_eq!(row_after("up"), Some(1));

    person.activates("enter");
    assert!(person.sent_any(|cmd| {
        matches!(cmd, Command::SetDefaultMode { mode, .. } if mode.as_deref() == Some("default"))
    }));
}

#[gpui::test]
fn preferences_mode_menu_clears_when_no_modes_or_saved_value_remain(cx: &mut TestAppContext) {
    let mut person = with_harnesses(cx, false);
    let mut saved = soyeht_client::preferences::Preferences::default();
    saved.default_modes.insert("claude".into(), "legacy".into());
    person.is_told(Event::Preferences(saved));
    person.does(|this, _, cx| this.toggle_mode_menu("claude", cx));
    person.sees(|this| this.prefs.mode_menu.as_deref() == Some("claude"));

    person.is_told(Event::Preferences(
        soyeht_client::preferences::Preferences::default(),
    ));
    person.sees(|this| this.prefs.mode_menu.is_none());
    closes_prefs(&mut person);
}
