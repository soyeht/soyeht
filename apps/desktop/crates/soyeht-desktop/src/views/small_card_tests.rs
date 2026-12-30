//! What a permission request and the "/" list draw in a small window: the answers, the chosen row
//! and the composer stay in sight, and the wheel goes where it should.

use super::{
    composer::card_frame,
    layout_tests::{assert_in_window, assert_inside, lies_in, tasks_of, told},
    ui::{column, control_band, pane_card_shell},
};
use crate::{
    theme::ThemeName,
    workbench::{Workbench, machines::testing},
};
use gpui::{
    AnyElement, Bounds, Context, Entity, InteractiveElement, IntoElement, Modifiers, ParentElement,
    Render, ScrollDelta, ScrollWheelEvent, Styled, TestAppContext, TouchPhase, VisualTestContext,
    Window, canvas, div, point, px, size,
};
use serde_json::{Value, json};
use soyeht_client::{
    Event,
    slash::{Source, Suggestion},
};
use soyeht_protocol::{EventName, PermissionRequest};
use std::{cell::Cell, rc::Rc};

type DrawFn = Box<dyn FnMut(&mut Window, &mut Context<Draw>) -> AnyElement>;

/// A test view that draws whatever its closure returns.
struct Draw(DrawFn);

impl Render for Draw {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        (self.0)(window, cx)
    }
}

/// Resizes `window` to `width` by `height` points and settles pending work.
fn resize(window: &mut VisualTestContext, width: f32, height: f32) {
    let handle = window.update(|w, _| w.window_handle());
    window.simulate_window_resize(handle, size(px(width), px(height)));
    window.run_until_parked();
}

/// Opens a test window drawing `build`, sized to `width` by `height` points.
fn draw_view(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    build: impl FnMut(&mut Window, &mut Context<Draw>) -> AnyElement + 'static,
) -> &mut VisualTestContext {
    let (_, window) = cx.add_window_view(move |_, _| Draw(Box::new(build)));
    resize(window, width, height);
    window
}

/// Draws `workbench` in a window resized to `width` by `height` points.
fn draw_at<'a>(
    cx: &'a mut TestAppContext,
    workbench: &Entity<Workbench>,
    width: f32,
    height: f32,
) -> &'a mut VisualTestContext {
    let window = testing::draw(cx, workbench);
    resize(window, width, height);
    window
}

/// Turns the scroll wheel by `delta` at `position` and settles pending work.
fn wheel_at(
    window: &mut VisualTestContext,
    position: gpui::Point<gpui::Pixels>,
    delta: (f32, f32),
) {
    window.simulate_event(ScrollWheelEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(delta.0), px(delta.1))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
    });
    window.run_until_parked();
}

/// Turns the scroll wheel by `delta` over the center of the element tagged `selector`.
fn wheel_over(window: &mut VisualTestContext, selector: &'static str, delta: (f32, f32)) {
    let target = window.debug_bounds(selector).expect(selector);
    wheel_at(window, target.center(), delta);
}

/// Builds a `PanePermissionRequested` payload with default envelope fields.
fn permission_params(
    request_id: &str,
    title: &str,
    detail: &str,
    options: Value,
    presentation: Value,
) -> Value {
    let params = json!({
        "eventId": request_id, "at": "now", "paneId": "t", "generation": 1, "promptId": "p1",
        "requestId": request_id, "createdAt": "2026-12-30T00:00:00Z",
        "expiresAt": "2099-01-01T00:00:00Z", "title": title, "detail": detail,
        "options": options, "presentation": presentation,
    });
    let _: PermissionRequest = testing::typed(params.clone());
    params
}

/// A tall permission request: a multi-line command, several arguments, a file diff and four
/// answer buttons whose row needs to wrap in a narrow pane.
fn heavy_permission_params() -> Value {
    let command = (0..18)
        .map(|i| format!("echo step_{i} --with-long-flag-value-{i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let diff = (0..18)
        .map(|i| format!("line {i} of the changed file"))
        .collect::<Vec<_>>()
        .join("\n");
    let args: Vec<_> = (1..=3)
        .map(|n| json!({ "name": format!("arg_{n}"), "value": command }))
        .collect();
    permission_params(
        "req-heavy",
        "Run shell command and edit file",
        "The agent wants to run a long build script and update a source file.",
        json!([
            { "optionId": "allow_once", "name": "Allow once", "kind": "allowOnce" },
            { "optionId": "allow_always", "name": "Allow always", "kind": "allowAlways" },
            { "optionId": "reject_once", "name": "Reject once", "kind": "rejectOnce" },
            { "optionId": "reject_always", "name": "Reject always", "kind": "rejectAlways" },
        ]),
        json!({
            "command": command,
            "executionDetails": ["cwd: /work/project", "timeout: 60s"],
            "toolArguments": args,
            "fileChanges": [{ "path": "src/main.rs", "oldText": "", "newText": diff }],
            "previewOmitted": false,
        }),
    )
}

/// An engine snapshot with one agent pane `t` whose composer controls are drawn.
fn agent_with_controls_snapshot(silent: bool) -> soyeht_client::Snapshot {
    let mut snapshot = testing::snapshot("agent");
    let mut agent = json!({
        "harness": "h", "version": "1", "fingerprint": "f",
        "options": [], "authMethods": [], "queue": [], "draft": false, "role": "worker"
    });
    if silent {
        agent["silentSince"] = json!("2026-12-30T00:00:00Z");
    }
    snapshot.panes[0].agent = Some(testing::typed(agent));
    snapshot
}

/// The four answers of `heavy_permission_params`.
const ANSWERS: [&str; 4] = [
    "permission-option-allow_once",
    "permission-option-allow_always",
    "permission-option-reject_once",
    "permission-option-reject_always",
];

#[gpui::test]
fn a_tall_permission_card_keeps_its_answers_and_the_composer_inside_the_pane(
    cx: &mut TestAppContext,
) {
    for (width, height, draft, silent) in [
        (640.0, 440.0, "", false),
        (640.0, 440.0, "1\n2\n3\n4\n5\n6", false),
        (640.0, 440.0, "", true),
        (683.0, 384.0, "", false),
    ] {
        let connected = Event::Connected(agent_with_controls_snapshot(silent));
        let asked = Event::Notification {
            name: EventName::PanePermissionRequested,
            params: heavy_permission_params(),
        };
        let workbench = told(cx, vec![connected, asked]);
        workbench.update(cx, |this, cx| {
            if !draft.is_empty() {
                let field = this.composer_field("t", cx);
                field.update(cx, |field, cx| field.replace(draft, cx));
            }
        });
        let window = draw_at(cx, &workbench, width, height);
        assert_inside(window, "pane-t", &["composer-send"]);
        assert_inside(window, "pane-t", &ANSWERS);
        if draft.is_empty() && !silent && width == 640.0 {
            let before = window
                .debug_bounds("permission-title")
                .expect("permission-title");
            for _ in 0..2 {
                wheel_over(window, "permission-body", (0.0, -400.0));
            }
            let after = window
                .debug_bounds("permission-title")
                .expect("permission-title");
            assert!(
                after.top() < before.top(),
                "wheel over well did not scroll permission-body ({before:?} -> {after:?})"
            );
            // The next request starts at its top, wherever the last one was left.
            let mut params = heavy_permission_params();
            params["requestId"] = json!("req-next");
            params["eventId"] = json!("req-next");
            let next = Event::Notification {
                name: EventName::PanePermissionRequested,
                params,
            };
            workbench.update(window, |this, cx| testing::tell(this, vec![next], cx));
            window.run_until_parked();
            let title = window.debug_bounds("permission-title");
            assert_eq!(title.map(|title| title.top()), Some(before.top()));
        }
    }
    // Narrow and low pane: the answer row must wrap and stay inside without clipping.
    let wb = testing::window(cx, false);
    let req: PermissionRequest = testing::typed(heavy_permission_params());
    let window = draw_view(cx, 320.0, 240.0, move |_, cx| {
        let palette = ThemeName::DEFAULT.palette();
        let card = wb.update(cx, |this, cx| super::permission::card(this, &req, cx));
        pane_card_shell(palette)
            .size_full()
            .debug_selector(|| "narrow-pane".to_owned())
            .child(control_band(palette))
            .child(card)
            .child(div().flex_1().min_h_0())
            .into_any_element()
    });
    assert_inside(window, "narrow-pane", &ANSWERS);
}

#[gpui::test]
fn a_long_slash_list_stays_inside_the_window_and_keeps_the_chosen_row_in_view(
    cx: &mut TestAppContext,
) {
    let rows: Vec<Suggestion> = (0..25)
        .map(|i| Suggestion {
            name: format!("cmd-{i:02}"),
            hint: None,
            detail: format!("Command number {i}"),
            source: Source::Command,
        })
        .collect();
    for (width, height) in [(640.0, 440.0), (683.0, 384.0)] {
        let workbench = testing::agent_window(cx);
        let wb = workbench.clone();
        let list_rows = rows.clone();
        let (_, window) = cx.add_window_view(move |_, cx| {
            cx.observe(&wb, |_, _, cx| cx.notify()).detach();
            Draw(Box::new(move |window, cx| {
                let palette = ThemeName::DEFAULT.palette();
                let h = f32::from(window.viewport_size().height);
                let list = wb.update(cx, |this, cx| {
                    this.window.height = h;
                    this.slash_list(&list_rows, palette, "t", cx)
                });
                column()
                    .size_full()
                    .justify_end()
                    .child(
                        card_frame(palette)
                            .relative()
                            .h(px(67.0))
                            .child(super::slash::composer_top_probe(wb.clone(), "t".into()))
                            .children(list),
                    )
                    .into_any_element()
            }))
        });
        resize(window, width, height);
        let assert_in_window = |window: &mut VisualTestContext, h: f32| {
            let win = Bounds::new(point(px(0.0), px(0.0)), size(px(width), px(h)));
            let list = window.debug_bounds("slash-list").expect("slash-list");
            assert!(
                lies_in(list, win),
                "{width}x{h}: slash-list {list:?} leaves window {win:?}"
            );
        };
        assert_in_window(window, height);
        for delta in [1, -1] {
            workbench.update(window, |this, cx| {
                for _ in 0..18 {
                    this.panes.of("t").slash.step(delta, rows.len());
                }
                cx.notify();
            });
            window.run_until_parked();
            assert_inside(window, "slash-list", &["slash-chosen"]);
            if delta == 1 && width == 640.0 {
                resize(window, width, 260.0);
                assert_in_window(window, 260.0);
                assert_inside(window, "slash-list", &["slash-chosen"]);
                resize(window, width, height);
            }
        }
    }
    // Resizing while the "/" list is closed still updates `composer_top` on the composer.
    let workbench = told(
        cx,
        vec![Event::Connected(agent_with_controls_snapshot(false))],
    );
    let window = draw_at(cx, &workbench, 640.0, 560.0);
    let read_top = |w: &VisualTestContext| {
        w.read(|cx| {
            workbench
                .read(cx)
                .panes
                .get("t")
                .and_then(|ui| ui.composer_top)
        })
    };
    let top_tall = read_top(window).expect("composer_top recorded while closed");
    resize(window, 640.0, 320.0);
    let top_short = read_top(window).expect("composer_top updated while closed");
    assert!(
        top_short < top_tall - 100.0,
        "composer_top did not track resize while closed ({top_tall} -> {top_short})"
    );
}

#[gpui::test]
fn permission_card_wheel_keeps_sideways_in_wells_and_passes_unscrolled_vertical_to_stage(
    cx: &mut TestAppContext,
) {
    let send_wheel = |cx: &mut TestAppContext,
                      wb: Entity<Workbench>,
                      req: PermissionRequest,
                      selector: &'static str,
                      delta: (f32, f32)|
     -> bool {
        let reached = Rc::new(Cell::new(false));
        let flag = Rc::clone(&reached);
        let window = draw_view(cx, 640.0, 440.0, move |_, cx| {
            let card = wb.update(cx, |this, cx| super::permission::card(this, &req, cx));
            let flag = Rc::clone(&flag);
            div()
                .size_full()
                .on_scroll_wheel(move |_, _, _| flag.set(true))
                .child(column().w(px(500.0)).child(card))
                .into_any_element()
        });
        wheel_over(window, selector, delta);
        reached.get()
    };
    let one_option = json!([
        { "optionId": "allow_once", "name": "Allow once", "kind": "allowOnce" }
    ]);
    let short_cmd = format!("echo {}", "x".repeat(160));
    let short: PermissionRequest = testing::typed(permission_params(
        "req-short",
        "Allow action?",
        "",
        one_option.clone(),
        json!({ "command": short_cmd, "fileChanges": [], "previewOmitted": false }),
    ));
    let workbench = testing::agent_window(cx);
    assert!(
        !send_wheel(
            cx,
            workbench.clone(),
            short.clone(),
            "permission-well",
            (-100.0, 0.0)
        ),
        "sideways wheel over well reached the stage"
    );
    assert!(
        send_wheel(
            cx,
            workbench.clone(),
            short,
            "permission-body",
            (0.0, -100.0)
        ),
        "vertical wheel over short permission card did not reach the stage"
    );
    let tall: PermissionRequest = testing::typed(permission_params(
        "req-tall",
        "Allow script?",
        "",
        one_option,
        json!({ "command": numbered_lines(24), "fileChanges": [], "previewOmitted": false }),
    ));
    assert!(
        !send_wheel(cx, workbench, tall, "permission-well", (0.0, -60.0)),
        "vertical wheel over overflowing well reached the stage"
    );
}

fn numbered_lines(count: usize) -> String {
    (0..count)
        .map(|i| format!("echo line_{i}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[gpui::test]
fn vertical_wheel_over_a_tall_well_moves_the_well_until_its_end_then_the_body(
    cx: &mut TestAppContext,
) {
    let details: Vec<_> = (0..20).map(|i| format!("detail line {i}")).collect();
    let one_option = json!([
        { "optionId": "allow_once", "name": "Allow once", "kind": "allowOnce" }
    ]);
    let tall_body = permission_params(
        "req-tall-body",
        "Allow script?",
        "",
        one_option,
        json!({
            "command": numbered_lines(24),
            "executionDetails": details,
            "fileChanges": [],
            "previewOmitted": false,
        }),
    );
    let connected = Event::Connected(agent_with_controls_snapshot(false));
    let asked = Event::Notification {
        name: EventName::PanePermissionRequested,
        params: tall_body,
    };
    let wb = told(cx, vec![connected, asked]);
    let window = draw_at(cx, &wb, 640.0, 440.0);
    let (body_scroll, well_scroll, stage_scroll) = window.read(|cx| {
        let wb = wb.read(cx);
        let ui = wb.panes.get("t").expect("pane ui");
        (
            ui.permission_scroll.clone(),
            ui.permission_wells
                .1
                .get("permission-text-Command")
                .expect("well scroll")
                .clone(),
            wb.stage.scroll.clone(),
        )
    });
    let visible_well = window
        .debug_bounds("permission-well")
        .expect("well")
        .intersect(&window.debug_bounds("permission-body").expect("body"))
        .center();
    wheel_at(window, visible_well, (0.0, -60.0));
    assert!(
        well_scroll.offset().y < px(0.0),
        "vertical wheel did not scroll well ({:?})",
        well_scroll.offset().y
    );
    assert_eq!(
        body_scroll.offset().y,
        px(0.0),
        "vertical wheel over scrollable well also scrolled permission-body"
    );
    assert_eq!(
        stage_scroll.offset().y,
        px(0.0),
        "vertical wheel over scrollable well also scrolled the stage"
    );
    // Reach the bottom of the well, then one more turn must pass on to permission-body.
    wheel_at(window, visible_well, (0.0, -1000.0));
    assert_eq!(
        body_scroll.offset().y,
        px(0.0),
        "turn that finished scrolling the well also scrolled permission-body"
    );
    wheel_at(window, visible_well, (0.0, -120.0));
    assert!(
        body_scroll.offset().y < px(0.0),
        "vertical wheel at end of well did not pass on to permission-body"
    );
}

#[gpui::test]
fn a_closed_pane_is_not_resurrected_by_a_deferred_bounds_probe(cx: &mut TestAppContext) {
    let workbench = told(
        cx,
        vec![Event::Connected(agent_with_controls_snapshot(false))],
    );
    let closed = Rc::new(Cell::new(false));
    let (wb, flag) = (workbench.clone(), Rc::clone(&closed));
    let window = draw_view(cx, 640.0, 440.0, move |_, _| {
        let (wb_close, flag) = (wb.clone(), Rc::clone(&flag));
        div()
            .size_full()
            .child(
                canvas(
                    move |_, _, cx| {
                        if !flag.replace(true) {
                            let wb = wb_close.clone();
                            cx.defer(move |cx| {
                                let empty = vec![Event::Connected(Default::default())];
                                wb.update(cx, |this, cx| testing::tell(this, empty, cx));
                            });
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(wb.clone())
            .into_any_element()
    });
    window.run_until_parked();
    assert!(closed.get());
    assert!(
        cx.read(|cx| workbench.read(cx).panes.get("t").is_none()),
        "deferred bounds probe resurrected PaneUi for closed pane"
    );
}

#[gpui::test]
fn revoke_question_answers_scroll_into_a_683x384_window(cx: &mut TestAppContext) {
    use soyeht_client::pairing::Event as Pairing;

    let workbench = testing::window(cx, false);
    workbench.update(cx, |this, cx| {
        this.destination = crate::destination::Destination::Phone;
        testing::tell_of_devices(this, cx);
        crate::pairing_ui::ask_to_revoke(this, "d", cx);
        let panes = (1..=3)
            .map(|n| {
                let mut pane = testing::snapshot("terminal").panes.remove(0);
                pane.pane_id = format!("p{n}");
                pane.name = format!("Agent session {n}");
                pane.cwd = format!("/work/project-{n}");
                pane
            })
            .collect();
        let listed = Event::Pairing(Pairing::PanesListed {
            device_id: "d".into(),
            panes,
        });
        testing::tell(this, vec![listed], cx);
    });
    let window = draw_at(cx, &workbench, 683.0, 384.0);
    for _ in 0..4 {
        wheel_over(window, "place-scroll", (0.0, -400.0));
    }
    let answers = ["revoke-cancel", "revoke-keep", "revoke-confirm"];
    assert_in_window(window, (683.0, 384.0), &answers);
}

#[gpui::test]
fn tasks_popovers_fit_and_scroll_their_last_row_into_a_683x384_window(cx: &mut TestAppContext) {
    let mut snapshot = testing::snapshot("terminal");
    snapshot.tasks = (0..15)
        .map(|i| {
            let value = json!({
                "taskId": format!("T-{i:02}"),
                "workspaceId": "w",
                "title": format!("Task number {i}"),
                "description": "desc",
                "mustNotChange": "none",
                "state": "todo",
                "priority": "medium",
                "dependencies": [],
                "prContract": false,
                "createdBy": "user",
                "version": 1,
                "phrase": "",
                "currentAttempt": 0,
                "createdAt": "2026-12-30T00:00:00Z",
                "updatedAt": "2026-12-30T00:00:00Z"
            });
            let _: soyeht_protocol::Task = testing::typed(value.clone());
            value
        })
        .collect();
    snapshot.attention = (0..10)
        .map(|i| {
            testing::typed(json!({
                "attentionId": format!("a{i}"),
                "workspaceId": "w",
                "paneId": "t",
                "message": format!("Agent {i} needs your input on a step"),
                "createdAt": "2026-12-30T00:00:00Z"
            }))
        })
        .collect();
    let workbench = tasks_of(cx, snapshot);
    workbench.update(cx, |this, _| this.crash_notice.push("report".into()));
    let window = draw_at(cx, &workbench, 683.0, 384.0);
    workbench.update(window, |this, cx| this.toggle_attention(cx));
    last_row_scrolls_into_the_window(window, "attention-popover", "attention-row-a9");
    workbench.update(window, |this, cx| {
        this.toggle_attention(cx);
        this.toggle_dispatch_menu(cx);
    });
    last_row_scrolls_into_the_window(window, "dispatch-popover", "dispatch-row-T-14");
}

/// The open `list` lies in a 683 x 384 window, and so does its last `row` once it is scrolled to.
fn last_row_scrolls_into_the_window(
    window: &mut VisualTestContext,
    list: &'static str,
    row: &'static str,
) {
    window.run_until_parked();
    for _ in 0..6 {
        wheel_over(window, list, (0.0, -400.0));
    }
    assert_inside(window, list, &[row]);
    assert_in_window(window, (683.0, 384.0), &[list]);
}
