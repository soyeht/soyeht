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
    ui::{column, control_band, pane_card_shell, row},
};
use crate::{
    assets::Icon,
    theme::{Palette, ThemeName, composer},
};
use gpui::{
    AnyElement, AnyView, AppContext, Bounds, Context, IntoElement, ParentElement, Pixels, Render,
    ScrollHandle, Styled, TestAppContext, Window, canvas, div, point, px, size,
};
use soyeht_client::{
    pane_header::{Dock, avatar_place},
    transcript_rows::Rows,
};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

type Seen = Rc<RefCell<BTreeMap<&'static str, Bounds<Pixels>>>>;

/// Records where the parent was laid out, under `name`, when it is painted.
fn probe(name: &'static str, seen: &Seen) -> AnyElement {
    let seen = Rc::clone(seen);
    canvas(
        move |bounds, _, _| {
            seen.borrow_mut().insert(name, bounds);
        },
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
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

fn lies_in(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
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
