//! The uninstall sheet laid out in GPUI's test window, with no display, and pressed with its
//! test pointer: what it shows with and without project folders, and what each control does.

use super::*;
use crate::theme::ThemeName;
use gpui::{Entity, Modifiers, Render, TestAppContext, VisualTestContext, Window};
use soyeht_client::uninstall::Way;

/// A view that holds the state and draws the sheet over itself, as the window does.
struct Harness {
    state: Uninstall,
    sessions: usize,
    pressed: Vec<Act>,
}

fn act(harness: &mut Harness, act: Act, cx: &mut Context<Harness>) {
    harness.pressed.push(act);
    match act {
        Act::Cancel => harness.state.cancel(),
        Act::ToggleProjects => harness.state.toggle_projects(),
        Act::Answer { .. } => {}
    }
    cx.notify();
}

impl Render for Harness {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = ThemeName::DEFAULT.palette();
        let keys = UninstallKeys::new(cx);
        div().size_full().children(question(
            palette,
            cx,
            &self.state,
            self.sessions,
            (900.0, 800.0),
            &keys,
            act,
        ))
    }
}

fn asked(projects: Option<Projects>) -> Uninstall {
    let mut state = Uninstall::of(Way::Ask { afterwards: None });
    state.ask();
    state.found(projects);
    state
}

/// The sheet drawn with `projects` to offer and `sessions` running.
fn drawn(
    cx: &mut TestAppContext,
    projects: Option<Projects>,
    sessions: usize,
) -> (Entity<Harness>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, _| Harness {
        state: asked(projects),
        sessions,
        pressed: Vec::new(),
    });
    cx.run_until_parked();
    (view, cx)
}

fn press(cx: &mut VisualTestContext, control: &'static str) {
    let bounds = cx.debug_bounds(control).expect("the control is drawn");
    cx.simulate_click(bounds.center(), Modifiers::default());
}

#[gpui::test]
fn the_sheet_offers_the_project_folders_unticked_and_carries_each_answer(cx: &mut TestAppContext) {
    let projects = Projects {
        path: "/home/a/.local/share/soyeht-next/projects".into(),
        folders: 2,
    };
    let (view, cx) = drawn(cx, Some(projects), 3);
    assert!(cx.debug_bounds("uninstall-sessions").is_some());
    assert!(!view.read_with(cx, |harness, _| harness.state.deletes_projects()));
    press(cx, "uninstall-projects");
    assert!(view.read_with(cx, |harness, _| harness.state.deletes_projects()));
    press(cx, "uninstall-keep");
    press(cx, "uninstall-delete");
    press(cx, "uninstall-cancel");
    let pressed = view.read_with(cx, |harness, _| harness.pressed.clone());
    assert_eq!(
        pressed,
        [
            Act::ToggleProjects,
            Act::Answer { delete_data: false },
            Act::Answer { delete_data: true },
            Act::Cancel,
        ]
    );
    assert!(cx.debug_bounds("uninstall-keep").is_none(), "it is closed");
}

#[gpui::test]
fn a_sheet_with_no_project_folders_offers_no_choice(cx: &mut TestAppContext) {
    let (_, cx) = drawn(cx, None, 0);
    assert!(cx.debug_bounds("uninstall-delete").is_some());
    assert!(cx.debug_bounds("uninstall-projects").is_none());
    assert!(cx.debug_bounds("uninstall-sessions").is_none());
}
