//! Layout tests: views laid out in GPUI's test window, with no display, and their bounds read
//! back. What a pane draws stays inside the pane, and a tab's name has room.
//!
//! These read the bounds of the views a layout builds, which is what the overflow of a docked
//! avatar changes. `layout_audit` (the headless audit of the whole window, on its own branch) reads
//! the finished frame instead; the scene of the first test, an agent with its avatar at the left of
//! a long transcript under a shell pane, is the one to add there when the two meet.

use super::{
    agent::{avatar_needs, conversation_column, transcript_view, with_avatar},
    avatar::{caption_block, remedy_pill, under_column, voice_row},
    composer::round_frame,
    editor_find::find_status,
    top_bar::{name_label, tab_titles},
    ui::{bounds_probe, column, control_band, pane_card_shell, row},
};
use crate::{
    assets::Icon,
    theme::{Palette, ThemeName, composer},
    workbench::{Workbench, machines::testing},
};
use gpui::{
    AnyElement, AnyView, AppContext, Bounds, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, ScrollHandle, Styled, TestAppContext, VisualTestContext, Window,
    div, point, px, size,
};
use serde_json::json;
use soyeht_client::{
    Event, Snapshot,
    pane_header::{Dock, avatar_place},
    transcript_rows::Rows,
};
use soyeht_protocol::{Pane, PaneState, Workspace};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

type Seen = Rc<RefCell<BTreeMap<&'static str, Bounds<Pixels>>>>;

/// Records where the parent was laid out, under `name`, when it is painted.
fn probe(name: &'static str, seen: &Seen) -> AnyElement {
    let seen = Rc::clone(seen);
    bounds_probe(move |bounds, _| {
        seen.borrow_mut().insert(name, bounds);
    })
    .into_any_element()
}

/// A view that draws what `build` makes, so that what it holds is drawn inside a view of a window
/// as the app's own views are.
struct Harness {
    build: Box<dyn Fn() -> AnyElement>,
}

impl Render for Harness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        (self.build)()
    }
}

/// Lays `build` out in a window of `width` by `height` points.
fn lay_out(width: f32, height: f32, build: impl Fn() -> AnyElement + 'static) {
    let mut app = TestAppContext::single();
    let view = app.new(|_| Harness {
        build: Box::new(build),
    });
    let cx = app.add_empty_window();
    cx.draw(
        point(px(0.0), px(0.0)),
        size(px(width), px(height)),
        move |_, _| AnyView::from(view),
    );
}

pub(super) fn lies_in(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    let slack = px(0.5);
    inner.left() >= outer.left() - slack
        && inner.top() >= outer.top() - slack
        && inner.right() <= outer.right() + slack
        && inner.bottom() <= outer.bottom() + slack
}

/// A window of `width` by `height` points holding two panes, one above the other: a shell, and
/// an agent with an avatar at the left of a transcript that is much taller than the pane.
fn stacked_panes(width: f32, height: f32, palette: &'static Palette) -> Seen {
    let seen: Seen = Rc::default();
    let recorded = Rc::clone(&seen);
    lay_out(width, height, move || {
        let rows = (0..60)
            .map(|row| {
                div()
                    .h(px(40.0))
                    .child(format!("message {row}"))
                    .into_any_element()
            })
            .collect();
        let scroll = ScrollHandle::new();
        let transcript = transcript_view(
            "agent",
            (&scroll, Rc::new(RefCell::new(Rows::default()))),
            (None, None),
            rows,
        )
        .child(probe("transcript", &recorded));
        let composer = div()
            .relative()
            .flex_none()
            .h(px(67.0))
            .child(probe("composer", &recorded));
        let conversation = conversation_column(transcript, Vec::new(), composer)
            .relative()
            .child(probe("conversation", &recorded));
        let avatar = div()
            .size(px(120.0))
            .flex_none()
            .child(probe("avatar", &recorded))
            .into_any_element();
        let body = with_avatar(Dock::Left, Some(avatar), conversation)
            .relative()
            .child(probe("body", &recorded));
        let pane = |title: &'static str, name: &'static str| {
            let header = div().h(px(36.0)).flex_none().child(title);
            pane_card_shell(palette)
                .relative()
                .child(header)
                .child(probe(name, &recorded))
        };
        column()
            .size_full()
            .child(pane("Shell", "shell"))
            .child(pane("Agent", "agent").child(body))
            .into_any_element()
    });
    seen
}

#[test]
fn an_agent_with_an_avatar_beside_a_long_transcript_stays_inside_its_pane() {
    let palette = ThemeName::DEFAULT.palette();
    for (width, height) in [(1440.0, 848.0), (640.0, 440.0), (900.0, 600.0)] {
        let seen = stacked_panes(width, height, palette);
        let seen = seen.borrow();
        let (shell, agent) = (seen["shell"], seen["agent"]);
        let place = format!("{width}x{height}");
        assert!(
            agent.top() >= shell.bottom() - px(0.5),
            "{place}: panes overlap"
        );
        for name in ["body", "conversation", "transcript", "composer", "avatar"] {
            assert!(
                lies_in(seen[name], agent),
                "{place}: {name} {:?} leaves the pane {:?}",
                seen[name],
                agent
            );
        }
        let (body, composer) = (seen["body"], seen["composer"]);
        assert!(
            composer.bottom() <= body.bottom() + px(0.5),
            "{place}: the composer is cut"
        );
        assert!(
            composer.size.height >= px(66.0),
            "{place}: the composer lost height"
        );
        assert!(
            seen["conversation"].size.height >= body.size.height - px(0.5),
            "{place}: the conversation is as tall as the body"
        );
    }
}

/// What stands under an avatar of `side` points, as the pane lays it out, with the line of what
/// it is doing and the button that fixes it when `with_remedy`: the bounds of the column, of the
/// line, of the button and of each voice button.
fn under_the_avatar(side: f32, with_remedy: bool) -> Seen {
    const NAMES: [&str; 3] = ["mic", "speak", "settings"];
    let seen: Seen = Rc::default();
    let palette = ThemeName::DEFAULT.palette();
    let recorded = Rc::clone(&seen);
    lay_out(900.0, 900.0, move || {
        let buttons = NAMES
            .iter()
            .map(|name| {
                round_frame(name, Icon::Mic, false, palette)
                    .relative()
                    .child(probe(name, &recorded))
                    .into_any_element()
            })
            .collect();
        let remedy = with_remedy.then(|| {
            remedy_pill(&"remedy".into(), "Open microphone settings", palette)
                .relative()
                .child(probe("remedy", &recorded))
                .into_any_element()
        });
        let caption = with_remedy.then(|| {
            let line = "The microphone is blocked".to_owned();
            caption_block(Some(line), true, remedy, palette)
                .relative()
                .child(probe("caption", &recorded))
        });
        let stage = div().size(px(side)).flex_none();
        under_column(side, stage, caption, voice_row(buttons))
            .relative()
            .child(probe("column", &recorded))
            .into_any_element()
    });
    seen
}

#[test]
fn the_voice_buttons_under_an_avatar_the_rule_places_stay_round_and_inside_it() {
    let mut placed = [false; 2];
    for with_remedy in [false, true] {
        let needs = avatar_needs(with_remedy);
        for width in (300..=1000).step_by(20) {
            for height in [150, 200, 300, 450, 700, 900] {
                let place = avatar_place(width as f32, height as f32, &needs);
                if place.compact {
                    continue;
                }
                placed[usize::from(place.dock == Dock::Top)] = true;
                let at = format!("{width}x{height} {:?} side {}", place.dock, place.side);
                let seen = under_the_avatar(place.side, with_remedy);
                let seen = seen.borrow();
                let column = seen["column"];
                for name in ["mic", "speak", "settings"] {
                    let button = seen[name];
                    let round = px(composer::CONTROL_HEIGHT);
                    assert_eq!(
                        (button.size.width, button.size.height),
                        (round, round),
                        "{at}"
                    );
                    assert!(lies_in(button, column), "{at}: a button leaves the avatar");
                }
                // What the rule keeps under the square is the room the column takes.
                let kept = px(place.side + needs.under);
                assert!(
                    column.size.height <= kept + px(0.5),
                    "{at}: {:?} over {kept:?}",
                    column
                );
                if with_remedy {
                    assert!(
                        seen["caption"].size.width > px(0.0),
                        "{at}: the line has no width"
                    );
                    assert!(
                        lies_in(seen["remedy"], column),
                        "{at}: the button leaves the avatar"
                    );
                }
            }
        }
    }
    assert!(
        placed.iter().all(|seen| *seen),
        "both docks are tried: {placed:?}"
    );
}

/// A tab as it is built: the face, the two lines of text and the close mark, in a row that is as
/// wide as its content up to the widest tab.
fn tab_name_width(name: &str, name_width: f32) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let seen: Seen = Rc::default();
    let palette = ThemeName::DEFAULT.palette();
    let recorded = Rc::clone(&seen);
    let name = name.to_owned();
    lay_out(900.0, 60.0, move || {
        let label = name_label(div().relative(), &name, name_width, palette)
            .child(probe("label", &recorded));
        let titles = tab_titles(label, (0, false), Some(("calc-project", 70.0)), palette);
        row()
            .relative()
            .max_w(px(240.0))
            .flex_none()
            .gap(px(8.0))
            .child(div().size(px(28.0)).flex_none())
            .child(titles)
            .child(div().size(px(14.0)).flex_none())
            .child(probe("tab", &recorded))
            .into_any_element()
    });
    let seen = seen.borrow();
    (seen["label"], seen["tab"])
}

#[test]
fn the_name_of_a_tab_with_room_has_its_width_and_is_not_cut() {
    let (label, tab) = tab_name_width("Sabia", 40.0);
    assert!(
        label.size.width >= px(40.0),
        "the name has {:?} of room",
        label.size.width
    );
    assert!(
        lies_in(label, tab),
        "the name {label:?} leaves its tab {tab:?}"
    );
}

#[test]
fn a_long_reason_in_the_find_bar_is_cut_and_leaves_its_neighbours_in_the_pane() {
    const WIDTH: f32 = 360.0;
    let seen: Seen = Rc::default();
    let palette = ThemeName::DEFAULT.palette();
    let recorded = Rc::clone(&seen);
    lay_out(WIDTH, 80.0, move || {
        let reason = "regex parse error: unclosed group ".repeat(6);
        control_band(palette)
            .w(px(WIDTH))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .relative()
                    .child(probe("field", &recorded))
                    .child("Find"),
            )
            .child(find_status(
                "e1",
                String::new(),
                Some(&reason),
                false,
                palette,
            ))
            .child(
                div()
                    .flex_none()
                    .size(px(24.0))
                    .relative()
                    .child(probe("close", &recorded)),
            )
            .into_any_element()
    });
    let seen = seen.borrow();
    assert!(seen["close"].right() <= px(WIDTH), "{:?}", seen["close"]);
    assert!(seen["field"].size.width >= px(80.0), "{:?}", seen["field"]);
}

/// Draws `view` in a test window of `width` by `height` points and returns the window context so
/// callers can inspect `debug_bounds`.
fn draw_at(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    view: AnyView,
) -> &mut VisualTestContext {
    let window = cx.add_empty_window();
    window.draw(
        point(px(0.0), px(0.0)),
        size(px(width), px(height)),
        move |_, _| view,
    );
    window
}

/// A window whose engine said `events`.
pub(super) fn told(cx: &mut TestAppContext, events: Vec<Event>) -> Entity<Workbench> {
    let workbench = testing::window(cx, false);
    workbench.update(cx, |this, cx| testing::tell(this, events, cx));
    workbench
}

/// The window of an engine that answered with `snapshot`, with its tasks shown.
pub(super) fn tasks_of(cx: &mut TestAppContext, snapshot: Snapshot) -> Entity<Workbench> {
    let workbench = told(cx, vec![Event::Connected(snapshot)]);
    workbench.update(cx, |this, _| {
        this.destination = crate::destination::Destination::Tasks;
    });
    workbench
}

/// Fails unless everything `names` tags is drawn, and inside what `frame` tags.
pub(super) fn assert_inside(
    window: &mut VisualTestContext,
    frame: &'static str,
    names: &[&'static str],
) {
    let mut drawn = |name| window.debug_bounds(name).expect(name);
    let around = drawn(frame);
    for name in names {
        let bounds = drawn(name);
        assert!(
            lies_in(bounds, around),
            "{name} {bounds:?} leaves {frame} {around:?}"
        );
    }
}

/// Asserts that each of `names` was drawn whole in a window of `width` by `height` points.
pub(super) fn assert_in_window(
    window: &mut VisualTestContext,
    (width, height): (f32, f32),
    names: &[&'static str],
) {
    let all = Bounds::new(point(px(0.0), px(0.0)), size(px(width), px(height)));
    for name in names {
        let bounds = window.debug_bounds(name).expect(name);
        assert!(lies_in(bounds, all), "{name} {bounds:?} leaves {all:?}");
    }
}

#[gpui::test]
fn a_narrow_pane_header_keeps_split_more_and_close_inside_the_pane(cx: &mut TestAppContext) {
    use super::{chip_menu::header_mode_chip, pane::Action, ui::header_bar};
    use crate::theme::pane_layout;
    use soyeht_client::safe_defaults::PermissionChip;

    let mut snapshot = testing::snapshot("agent");
    snapshot.panes[0].name = "Very Long Agent Pane Title That Crowds The Header".into();
    snapshot.panes[0].state = PaneState::WaitingForYou;
    let pane = snapshot.panes[0].clone();
    let workbench = told(cx, vec![Event::Connected(snapshot)]);

    struct NarrowPane(Entity<Workbench>, Pane, bool, f32);
    impl Render for NarrowPane {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = ThemeName::DEFAULT.palette();
            self.0.update(cx, |wb, cx| {
                let header = if self.2 {
                    let chip = PermissionChip {
                        config_id: "mode".into(),
                        title: "Bypass permissions".into(),
                        help: "Bypass permissions".into(),
                        full_access: true,
                        applying: false,
                        current: Some("bypass".into()),
                        modes: Vec::new(),
                    };
                    header_bar(pane_layout::HEADER_HEIGHT)
                        .child(div().flex_1().min_w_0())
                        .child(
                            div()
                                .debug_selector(|| "mode-chip".to_owned())
                                .flex()
                                .min_w_0()
                                .child(header_mode_chip(wb, &self.1, &chip, palette, cx)),
                        )
                        .child(wb.header_button(&self.1, Action::SplitColumns, palette, cx))
                        .child(wb.header_button(&self.1, Action::More, palette, cx))
                        .child(wb.header_button(&self.1, Action::Close, palette, cx))
                } else {
                    wb.pane_header(&self.1, palette, cx)
                };
                pane_card_shell(palette)
                    .debug_selector(|| "narrow-pane".to_owned())
                    .w(px(self.3))
                    .child(header)
            })
        }
    }

    for with_chip in [false, true] {
        let view = cx.new(|_| NarrowPane(workbench.clone(), pane.clone(), with_chip, 220.0));
        let window = draw_at(cx, 220.0, 200.0, AnyView::from(view));
        assert_inside(
            window,
            "narrow-pane",
            &["split-columns-t", "more-t", "close-t"],
        );
    }

    // With room, a header chip keeps its width next to the flexible ticker.
    let wide = cx.new(|_| NarrowPane(workbench, pane, true, 600.0));
    let window = draw_at(cx, 600.0, 200.0, AnyView::from(wide));
    let chip = window.debug_bounds("mode-chip").expect("mode-chip");
    assert!(
        chip.size.width >= px(80.0),
        "mode-chip collapsed with room: {chip:?}"
    );
}

#[gpui::test]
fn the_top_bar_keeps_window_controls_inside_a_640_window(cx: &mut TestAppContext) {
    use super::window_controls::Control;
    use crate::theme::space;
    use soyeht_client::machines::{Reason, RouteEnd};

    struct Bar(Entity<Workbench>);
    impl Render for Bar {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = ThemeName::DEFAULT.palette();
            self.0.update(cx, |wb, cx| {
                let shown = [Control::Minimize, Control::Maximize, Control::Close];
                let bar = wb.top_bar_with(palette, window, space::X12, &shown, cx);
                div()
                    .size_full()
                    .debug_selector(|| "window".to_owned())
                    .child(bar)
            })
        }
    }

    let workbench =
        testing::named_remote_window(cx, "production-build-server-eu-west-very-long-hostname");
    let mut with_tabs = |tabs: usize, width: f32| {
        let mut snapshot = testing::snapshot("terminal");
        let tab = snapshot.workspaces[0].clone();
        snapshot.workspaces.extend((1..tabs).map(|n| Workspace {
            workspace_id: format!("w{n}"),
            ..tab.clone()
        }));
        let ended = Event::RouteEnded(RouteEnd {
            reason: Reason::NeedsLogin,
            kind: None,
        });
        let lost = Event::Disconnected("lost".into());
        let events = vec![Event::Connected(snapshot), ended, lost];
        workbench.update(cx, |this, cx| testing::tell(this, events, cx));
        let bar = cx.new(|_| Bar(workbench.clone()));
        let window = draw_at(cx, width, 440.0, AnyView::from(bar));
        let controls = ["window-minimize", "window-maximize", "window-close"];
        assert_inside(window, "window", &controls);
        window.debug_bounds("machines").expect("machines").size
    };
    with_tabs(1, 640.0);
    with_tabs(40, 640.0);
    // With room, the tabs scroll and the machine keeps its whole name.
    assert_eq!(with_tabs(40, 1600.0), with_tabs(1, 1600.0));
}

#[gpui::test]
fn the_start_form_keeps_start_and_cancel_reachable_in_small_windows(cx: &mut TestAppContext) {
    const FOLDER: &str = "/work/extremely-long-project-folder-name-for-layout-testing";
    let mut snapshot = testing::snapshot("terminal");
    snapshot.workspaces[0].path = FOLDER.into();
    let harnesses = testing::typed(json!([{
        "id": "long-agent", "name": "Extremely Long Agent Display Name For Layout Testing",
        "installed": true, "available": true, "capabilities": [], "options": [], "authMethods": []
    }]));
    let harnesses = Event::Harnesses(harnesses, None);
    let workbench = told(cx, vec![Event::Connected(snapshot), harnesses]);
    workbench.update(cx, |this, cx| {
        this.open_start(cx);
        this.set_start_folder(FOLDER, cx);
        this.set_start_harness("long-agent", cx);
        let field = this.start.as_ref().unwrap().field.clone();
        field.update(cx, |field, cx| field.insert("build a tiny app", cx));
    });

    // Long folder and agent names must not push Start out of the card.
    let window = draw_at(cx, 640.0, 440.0, AnyView::from(workbench.clone()));
    assert_inside(window, "start-card", &["start-agent"]);

    // In a low window the heading is in the pane, and the end of the scroll shows the buttons.
    let buttons = ["start-agent", "start-cancel"];
    let scroll = workbench.read_with(cx, |this, _| this.start.as_ref().unwrap().scroll.clone());
    let window = draw_at(cx, 683.0, 384.0, AnyView::from(workbench.clone()));
    assert_inside(window, "start-pane", &["question-heading"]);
    scroll.set_offset(point(px(0.0), -scroll.max_offset().y));
    let window = draw_at(cx, 683.0, 384.0, AnyView::from(workbench.clone()));
    assert_inside(window, "start-pane", &buttons);

    // A long message scrolls in its own field, so everything stays in the pane.
    scroll.set_offset(point(px(0.0), px(0.0)));
    workbench.update(cx, |this, cx| {
        let field = this.start.as_ref().unwrap().field.clone();
        field.update(cx, |field, cx| {
            field.insert(&"\nline of text".repeat(12), cx)
        });
    });
    let window = draw_at(cx, 640.0, 440.0, AnyView::from(workbench));
    assert_inside(window, "start-pane", &["question-heading"]);
    assert_inside(window, "start-pane", &buttons);
}

#[gpui::test]
fn close_question_strip_answers_lie_inside_a_280_pane(cx: &mut TestAppContext) {
    use super::pane_questions::close_question_strip;
    use soyeht_client::pane_close::Closing;

    let workbench = testing::window(cx, false);
    struct StripPane(Entity<Workbench>);
    impl Render for StripPane {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = ThemeName::DEFAULT.palette();
            self.0.update(cx, |_, cx| {
                let closing = Closing::Confirm {
                    title: "Close this running pane?".into(),
                    message: "Unsaved work and running commands will stop right away.".into(),
                    confirm_title: "Close and discard its changes".into(),
                };
                let keyed = [
                    (cx.focus_handle(), "strip-cancel"),
                    (cx.focus_handle(), "strip-confirm"),
                ];
                let strip =
                    close_question_strip("p", &closing, Some(keyed), palette, cx, |_, _, _| {});
                pane_card_shell(palette)
                    .debug_selector(|| "narrow-pane".to_owned())
                    .w(px(280.0))
                    .child(strip)
            })
        }
    }
    let view = cx.new(|_| StripPane(workbench));
    let window = draw_at(cx, 640.0, 440.0, AnyView::from(view));
    assert_inside(window, "narrow-pane", &["strip-cancel", "strip-confirm"]);
}

#[gpui::test]
fn tasks_header_keeps_close_in_window_with_a_60_char_workspace_name(cx: &mut TestAppContext) {
    let mut snapshot = testing::snapshot("terminal");
    snapshot.workspaces[0].name = "workspace-".repeat(6);
    assert_eq!(snapshot.workspaces[0].name.len(), 60);
    let workbench = tasks_of(cx, snapshot);
    let window = draw_at(cx, 640.0, 440.0, AnyView::from(workbench));
    let buttons = ["tasks-view-board", "tasks-view-list", "tasks-view-close"];
    assert_in_window(window, (640.0, 440.0), &buttons);
}

#[gpui::test]
fn a_narrow_panel_scrolls_the_task_list_inside_itself(cx: &mut TestAppContext) {
    let mut snapshot = testing::snapshot("terminal");
    snapshot.tasks = vec![testing::typed(json!({
        "title": "Sum", "state": "todo", "taskId": "T-1", "priority": "medium", "phrase": "",
        "createdBy": "user", "workspaceId": "w", "dependencies": [], "description": "",
        "createdAt": "2026-12-30T00:00:00Z", "mustNotChange": "", "currentAttempt": 0,
        "version": 1, "updatedAt": "2026-12-30T00:00:00Z", "prContract": false
    }))];
    let workbench = tasks_of(cx, snapshot);
    workbench.update(cx, |this, _| {
        this.tasks_ui.view = crate::tasks_ui::TaskView::List;
    });
    let window = draw_at(cx, 960.0, 640.0, AnyView::from(workbench));
    assert_in_window(window, (960.0, 640.0), &["task-list"]);
}

#[gpui::test]
fn unfinished_move_banner_wraps_when_its_text_is_long(cx: &mut TestAppContext) {
    let banner_height = |cx: &mut TestAppContext, peer: &str| {
        let mut snapshot = testing::snapshot("terminal");
        snapshot.moves = vec![testing::typed(json!({
            "moveId": "m1",
            "side": "source",
            "state": "prepared",
            "paneId": "t",
            "peer": { "name": peer, "engineId": "e-peer" }
        }))];
        let workbench = told(cx, vec![Event::Connected(snapshot)]);
        let window = draw_at(cx, 640.0, 440.0, AnyView::from(workbench));
        window
            .debug_bounds("move-unfinished")
            .expect("move-unfinished")
            .size
            .height
    };
    let short = banner_height(cx, "box");
    let long = banner_height(cx, &"very-long-build-machine-name-".repeat(4));
    assert!(
        long > short,
        "long move banner did not wrap: short {short:?}, long {long:?}"
    );
}
