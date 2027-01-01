//! Terminal mouse reporting, alternate-screen wheel arrows, and Linux primary selection.
//! Pure encoding lives in `soyeht_client::screen::mouse`; this routes GPUI events to it and
//! sends every resulting byte sequence through `Workbench::send_input`.

use crate::workbench::Workbench;
#[cfg(target_os = "linux")]
use gpui::ClipboardItem;
use gpui::{
    Context, Div, InteractiveElement, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollWheelEvent, Stateful,
};
use soyeht_client::{Connection, keys, screen::mouse};
use soyeht_protocol::PaneState;

/// The window's context, short enough for the signatures below.
type Cx<'a> = Context<'a, Workbench>;

fn terminal_is_live(connection: &Connection, state: Option<&PaneState>) -> bool {
    *connection == Connection::Connected && state.is_some_and(|state| *state != PaneState::Dead)
}

fn key_modifiers(modifiers: &Modifiers) -> keys::Modifiers {
    keys::Modifiers {
        control: modifiers.control,
        alt: modifiers.alt,
        shift: modifiers.shift,
    }
}

fn mouse_button(button: MouseButton) -> Option<mouse::Button> {
    match button {
        MouseButton::Left => Some(mouse::Button::Left),
        MouseButton::Middle => Some(mouse::Button::Middle),
        MouseButton::Right => Some(mouse::Button::Right),
        _ => None,
    }
}

fn gpui_button(button: mouse::Button) -> Option<MouseButton> {
    match button {
        mouse::Button::Left => Some(MouseButton::Left),
        mouse::Button::Middle => Some(MouseButton::Middle),
        mouse::Button::Right => Some(MouseButton::Right),
        mouse::Button::WheelUp | mouse::Button::WheelDown => None,
    }
}

/// Attaches the terminal's mouse, wheel and hover handlers to its screen container.
pub(crate) fn attach_terminal_mouse(
    area: Stateful<Div>,
    pane_id: &str,
    cx: &mut Cx,
) -> Stateful<Div> {
    let id = pane_id.to_owned();
    let mut area =
        area.on_scroll_wheel(cx.listener(move |this, event, _, cx| wheel(this, &id, event, cx)));
    let id = pane_id.to_owned();
    area = area.on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
        this.terminal_hover(&id, (event.position, &event.modifiers), cx);
        hover_motion(this, &id, event);
    }));
    for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
        let [down, up, out] = [pane_id, pane_id, pane_id].map(str::to_owned);
        area = area
            .on_mouse_down(
                button,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if button == MouseButton::Left {
                        return this.terminal_mouse_down(&down, event, cx);
                    }
                    this.focus_pane(&down, window, cx);
                    other_down(this, &down, event, cx);
                }),
            )
            .on_mouse_up(
                button,
                cx.listener(move |this, event, _, cx| this.terminal_release(&up, event, cx)),
            )
            .on_mouse_up_out(
                button,
                cx.listener(move |this, event, _, cx| this.terminal_release(&out, event, cx)),
            );
    }
    area
}

pub(crate) fn accepts_input(wb: &Workbench, id: &str) -> bool {
    terminal_is_live(
        &wb.state.connection,
        wb.state.pane(id).map(|pane| &pane.state),
    )
}

/// What the program of the pane asked of the mouse, when its events go to it. A press that is
/// already on its way ends there even when the view has been scrolled back since.
pub(crate) fn protocol(
    wb: &Workbench,
    id: &str,
    pressed: bool,
) -> Option<(mouse::Mode, mouse::Encoding)> {
    if !accepts_input(wb, id) {
        return None;
    }
    let screen = wb.state.screen(id)?;
    let mode = if pressed {
        screen.raw_mouse_mode()
    } else {
        screen.mouse_mode()
    };
    mode.active().then(|| (mode, screen.mouse_encoding()))
}

/// Sends a mouse press to the program when it asked for the mouse and Shift is not held.
pub(crate) fn press(wb: &mut Workbench, id: &str, event: &MouseDownEvent, cx: &mut Cx) -> bool {
    if event.modifiers.shift {
        return false;
    }
    let (Some((mode, encoding)), Some(button), Some(at)) = (
        protocol(wb, id, false),
        mouse_button(event.button),
        wb.terminal_cell(id, event.position),
    ) else {
        return false;
    };
    let (cell, mods) = ((at.row, at.column), key_modifiers(&event.modifiers));
    let action = mouse::Action::Press;
    if let Some(bytes) = mouse::encode(mode, encoding, action, button, mods, cell) {
        if mode != mouse::Mode::Press {
            let drag = mouse::ActiveDrag::start(button, cell);
            let ui = &mut wb.panes.of(id).terminal;
            ui.mouse_drag = Some(drag);
            ui.hover_cell = Some(cell);
            // Paint once so `follow_drag` tracks motion and an outside-the-terminal release.
            cx.notify();
        }
        wb.send_input(id, bytes, cx);
    }
    true
}

/// Whether a press is under way that this one must not disturb. A second press of the button the
/// program was told of, or of the left button during a selection drag, says that its release was
/// lost (another window took it, the pane was hidden): the old drag ends now and the press goes on.
pub(crate) fn held(wb: &mut Workbench, id: &str, event: &MouseDownEvent, cx: &mut Cx) -> bool {
    if let Some(drag) = under_way(wb, id)
        && gpui_button(drag.button()) == Some(event.button)
    {
        end(wb, id, drag, (event.position, &event.modifiers), cx);
    }
    if event.button == MouseButton::Left && wb.panes.get(id).is_some_and(|ui| ui.terminal.dragging)
    {
        wb.end_terminal_selection(id, cx);
    }
    wb.terminal_dragging(id)
}

fn under_way(wb: &Workbench, id: &str) -> Option<mouse::ActiveDrag> {
    wb.panes.get(id)?.terminal.mouse_drag
}

/// Sends the motion of a press the program was told of, or its release when the button is no
/// longer held.
pub(crate) fn motion(wb: &mut Workbench, id: &str, event: &MouseMoveEvent, cx: &mut Cx) -> bool {
    let Some(mut drag) = under_way(wb, id) else {
        return false;
    };
    if event.pressed_button.is_none() {
        end(wb, id, drag, (event.position, &event.modifiers), cx);
        return true;
    }
    // The event names one button. Another one says nothing of the first, which may be held still.
    if event.pressed_button == gpui_button(drag.button())
        && let Some(at) = wb.terminal_cell(id, event.position)
        && let Some((mode, encoding)) = protocol(wb, id, false)
    {
        let mods = key_modifiers(&event.modifiers);
        let moved = drag.drag(mode, encoding, mods, (at.row, at.column));
        wb.panes.of(id).terminal.mouse_drag = Some(drag);
        if let Some(bytes) = moved {
            wb.send_input(id, bytes, cx);
        }
    }
    true
}

/// Reports pointer motion with no button held when the program asked for `?1003h` (`AnyMotion`),
/// once per cell while the pointer is over the terminal grid.
pub(crate) fn hover_motion(wb: &mut Workbench, id: &str, event: &MouseMoveEvent) {
    if wb.terminal_dragging(id) || event.pressed_button.is_some() {
        return;
    }
    let over = match protocol(wb, id, false) {
        Some((mouse::Mode::AnyMotion, encoding)) => {
            cell_under(wb, id, event.position).map(|cell| (cell, encoding))
        }
        _ => None,
    };
    let last = wb.panes.get(id).and_then(|ui| ui.terminal.hover_cell);
    let cell = over.map(|(cell, _)| cell);
    if cell == last {
        return;
    }
    wb.panes.of(id).terminal.hover_cell = cell;
    let mods = key_modifiers(&event.modifiers);
    if let Some((cell, encoding)) = over
        && let Some(bytes) = mouse::encode_motion(mouse::Mode::AnyMotion, encoding, mods, cell)
    {
        wb.send(soyeht_client::Command::Input {
            pane_id: id.to_owned(),
            bytes,
        });
    }
}

/// The `(row, column)` the pointer is over, or `None` when it is outside the terminal.
fn cell_under(wb: &Workbench, id: &str, position: Point<Pixels>) -> Option<(u16, u16)> {
    let (bounds, _) = wb.panes.get(id)?.terminal.geometry?;
    let at = wb.terminal_cell(id, position)?;
    (bounds.contains(&position) && !at.above && !at.below).then_some((at.row, at.column))
}

/// Ends the press the program was told of when this is the release of its button, even outside
/// the terminal or after scrolling back.
pub(crate) fn release(wb: &mut Workbench, id: &str, event: &MouseUpEvent, cx: &mut Cx) -> bool {
    let drag = under_way(wb, id).filter(|drag| gpui_button(drag.button()) == Some(event.button));
    if let Some(drag) = drag {
        end(wb, id, drag, (event.position, &event.modifiers), cx);
    }
    drag.is_some()
}

fn end(
    wb: &mut Workbench,
    id: &str,
    drag: mouse::ActiveDrag,
    (position, modifiers): (Point<Pixels>, &Modifiers),
    cx: &mut Cx,
) {
    wb.panes.of(id).terminal.mouse_drag = None;
    let asked = protocol(wb, id, true);
    let cell = wb.terminal_cell(id, position);
    let bytes = asked.zip(cell).and_then(|((mode, encoding), at)| {
        drag.release(
            mode,
            encoding,
            key_modifiers(modifiers),
            (at.row, at.column),
        )
    });
    if let Some(bytes) = bytes {
        wb.send_input(id, bytes, cx);
    }
    cx.notify();
}

/// A press of the right or the middle button: the program's when it asked for the mouse
/// (without Shift). Else the right one opens the menu, and on Linux the middle one pastes the
/// primary selection.
pub(crate) fn other_down(wb: &mut Workbench, id: &str, event: &MouseDownEvent, cx: &mut Cx) {
    if held(wb, id, event, cx) || press(wb, id, event, cx) {
        return;
    }
    if event.button == MouseButton::Right {
        wb.terminal_context_menu(id, event.position, cx);
    }
    #[cfg(target_os = "linux")]
    if event.button == MouseButton::Middle && accepts_input(wb, id) {
        paste_primary(wb, id, cx);
    }
}

/// Handles the scroll wheel: mouse reports, alternate-screen arrows, or scrollback.
pub(crate) fn wheel(wb: &mut Workbench, id: &str, event: &ScrollWheelEvent, cx: &mut Cx) {
    let line = crate::terminal_view::CellSize::measure(cx).height;
    let delta = event.delta.pixel_delta(line);
    let shift_sideways =
        event.modifiers.shift && f32::from(delta.y) == 0.0 && f32::from(delta.x) != 0.0;
    // Sideways turns without Shift belong to the stage, not the terminal.
    if !crate::views::is_turn_down(event) && !shift_sideways {
        return;
    }
    cx.stop_propagation();
    let lines = if shift_sideways {
        delta.x / line
    } else {
        delta.y / line
    };
    let live = !event.modifiers.shift && accepts_input(wb, id);
    let cell = wb
        .terminal_cell(id, event.position)
        .map(|at| (at.row, at.column));
    let outcome = wb
        .state
        .screen_mut(id)
        .map(|screen| mouse::wheel(screen, lines, live, key_modifiers(&event.modifiers), cell));
    match outcome {
        Some(mouse::WheelOutcome::Send(bytes)) => wb.send_input(id, bytes, cx),
        Some(mouse::WheelOutcome::Redraw) => cx.notify(),
        Some(mouse::WheelOutcome::None) | None => {}
    }
}

/// Copies the finished selection into the X11/Wayland primary selection.
#[cfg(target_os = "linux")]
pub(crate) fn copy_primary(wb: &mut Workbench, id: &str, cx: &mut Cx) {
    if let Some(text) = wb.terminal_selection(id) {
        cx.write_to_primary(ClipboardItem::new_string(text));
    }
}

/// Pastes the X11/Wayland primary selection as the clipboard is pasted.
#[cfg(target_os = "linux")]
fn paste_primary(wb: &mut Workbench, id: &str, cx: &mut Cx) {
    let item = cx.read_from_primary();
    wb.paste_terminal_item(id, item, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{open_menu::Menu, terminal_view::CellSize, workbench::machines::testing};
    use gpui::{Bounds, Entity, ScrollDelta, TestAppContext, point, px};
    use soyeht_client::{Event, streams::StreamOutput};

    const MOUSE_SGR: &str = "\x1b[?1000h\x1b[?1006hhello world";

    fn terminal(cx: &mut TestAppContext, output: &str) -> Entity<Workbench> {
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, cx| {
            let output = StreamOutput::Bytes {
                pane_id: "t".into(),
                bytes: output.as_bytes().to_vec(),
            };
            this.apply(vec![Event::Terminal(output)], cx);
            let bounds = Bounds::new(point(px(0.0), px(0.0)), gpui::size(px(800.0), px(480.0)));
            let cell = CellSize {
                width: px(10.0),
                height: px(20.0),
            };
            this.record_terminal_geometry("t", bounds, cell);
        });
        workbench
    }

    fn cell_pos(row: u16, col: u16) -> Point<Pixels> {
        point(
            px(f32::from(col) * 10.0 + 5.0),
            px(f32::from(row) * 20.0 + 10.0),
        )
    }

    fn down(button: MouseButton, cell: (u16, u16), modifiers: Modifiers) -> MouseDownEvent {
        MouseDownEvent {
            button,
            position: cell_pos(cell.0, cell.1),
            modifiers,
            click_count: 1,
            first_mouse: false,
        }
    }

    fn up(button: MouseButton, cell: (u16, u16), modifiers: Modifiers) -> MouseUpEvent {
        MouseUpEvent {
            button,
            position: cell_pos(cell.0, cell.1),
            modifiers,
            ..MouseUpEvent::default()
        }
    }

    fn drag_move(button: MouseButton, cell: (u16, u16), modifiers: Modifiers) -> MouseMoveEvent {
        MouseMoveEvent {
            position: cell_pos(cell.0, cell.1),
            pressed_button: Some(button),
            modifiers,
        }
    }

    fn wheel(x: f32, y: f32, modifiers: Modifiers) -> ScrollWheelEvent {
        ScrollWheelEvent {
            position: cell_pos(0, 0),
            delta: ScrollDelta::Lines(point(x, y)),
            modifiers,
            ..ScrollWheelEvent::default()
        }
    }

    /// Drags over the first five cells, and holds that they are selected here and not reported.
    fn drag_selects_hello(
        workbench: &Entity<Workbench>,
        cx: &mut TestAppContext,
        modifiers: Modifiers,
    ) {
        workbench.update(cx, |this, cx| {
            this.terminal_mouse_down("t", &down(MouseButton::Left, (0, 0), modifiers), cx);
            this.terminal_drag("t", &drag_move(MouseButton::Left, (0, 4), modifiers), cx);
            this.terminal_release("t", &up(MouseButton::Left, (0, 4), modifiers), cx);
            assert_eq!(this.panes.of("t").terminal.mouse_drag, None);
            assert_eq!(this.terminal_selection("t").as_deref(), Some("hello"));
        });
    }

    /// A terminal whose program asked for the mouse and was told of a press of the left button.
    fn pressed(cx: &mut TestAppContext) -> Entity<Workbench> {
        let workbench = terminal(cx, MOUSE_SGR);
        let press = down(MouseButton::Left, (0, 1), Modifiers::default());
        workbench.update(cx, |this, cx| this.terminal_mouse_down("t", &press, cx));
        workbench
    }

    #[gpui::test]
    fn press_and_release_reach_the_program_once(cx: &mut TestAppContext) {
        let history: String = (0..30).map(|n| format!("line {n}\r\n")).collect();
        let workbench = terminal(cx, &format!("{history}{MOUSE_SGR}"));
        workbench.update(cx, |this, cx| {
            let none = Modifiers::default();
            this.terminal_mouse_down("t", &down(MouseButton::Left, (0, 2), none), cx);
            let let_go = up(MouseButton::Left, (0, 2), none);
            assert_eq!(
                this.panes.of("t").terminal.mouse_drag,
                Some(mouse::ActiveDrag::start(mouse::Button::Left, (0, 2)))
            );
            assert!(!this.panes.of("t").terminal.dragging);
            // Scrolling back meanwhile still delivers the release once.
            this.state.screen_mut("t").unwrap().scroll(2);
            assert!(super::release(this, "t", &let_go, cx));
            assert_eq!(this.panes.of("t").terminal.mouse_drag, None);
            assert!(!super::release(this, "t", &let_go, cx));
        });
        // X10 mode sets no mouse_drag and does not start a selection.
        let x10 = terminal(cx, "\x1b[?9hhello");
        x10.update(cx, |this, cx| {
            let press = down(MouseButton::Left, (0, 0), Modifiers::default());
            this.terminal_mouse_down("t", &press, cx);
            assert_eq!(this.panes.of("t").terminal.mouse_drag, None);
            assert!(!this.panes.of("t").terminal.dragging);
        });
    }

    #[gpui::test]
    fn shift_selects_even_with_mouse_reporting_on(cx: &mut TestAppContext) {
        let workbench = terminal(cx, MOUSE_SGR);
        let shift = Modifiers::shift();
        workbench.update(cx, |this, _| {
            // Text selected before is left, and not grown to the new press.
            this.state.screen_mut("t").unwrap().begin_selection(0, 8, 1);
            this.state.screen_mut("t").unwrap().extend_selection(0, 10);
        });
        drag_selects_hello(&workbench, cx, shift);
    }

    #[gpui::test]
    fn a_second_button_is_swallowed_while_dragging(cx: &mut TestAppContext) {
        let (none, workbench) = (Modifiers::default(), pressed(cx));
        workbench.update(cx, |this, cx| {
            let drag = this.panes.of("t").terminal.mouse_drag;
            assert!(drag.is_some());
            other_down(this, "t", &down(MouseButton::Right, (0, 3), none), cx);
            other_down(this, "t", &down(MouseButton::Middle, (0, 3), none), cx);
            assert_eq!(this.panes.of("t").terminal.mouse_drag, drag);
            assert!(!this.menus.is_open(&Menu::Terminal("t".into())));
        });
        let plain = terminal(cx, "hello world");
        plain.update(cx, |this, cx| {
            this.terminal_mouse_down("t", &down(MouseButton::Left, (0, 0), none), cx);
            assert!(this.panes.of("t").terminal.dragging);
            other_down(this, "t", &down(MouseButton::Right, (0, 2), none), cx);
            assert!(this.panes.of("t").terminal.dragging);
            assert!(!this.menus.is_open(&Menu::Terminal("t".into())));
        });
    }

    #[gpui::test]
    fn a_lost_release_does_not_swallow_the_next_press(cx: &mut TestAppContext) {
        let (none, workbench) = (Modifiers::default(), pressed(cx));
        workbench.update(cx, |this, cx| {
            let first = this.panes.of("t").terminal.mouse_drag;
            // The move names the second button: the first is still under way.
            this.terminal_drag("t", &drag_move(MouseButton::Right, (0, 2), none), cx);
            assert_eq!(this.panes.of("t").terminal.mouse_drag, first);
            this.terminal_mouse_down("t", &down(MouseButton::Left, (0, 5), none), cx);
            assert_eq!(
                this.panes.of("t").terminal.mouse_drag,
                Some(mouse::ActiveDrag::start(mouse::Button::Left, (0, 5)))
            );
        });
    }

    #[gpui::test]
    fn a_dead_or_disconnected_terminal_selects_normally(cx: &mut TestAppContext) {
        assert!(!terminal_is_live(
            &Connection::Connected,
            Some(&PaneState::Dead)
        ));
        assert!(terminal_is_live(
            &Connection::Connected,
            Some(&PaneState::Idle)
        ));
        let workbench = terminal(cx, MOUSE_SGR);
        workbench.update(cx, |this, cx| {
            testing::tell(this, vec![Event::Disconnected("lost".into())], cx);
        });
        drag_selects_hello(&workbench, cx, Modifiers::default());
    }

    #[gpui::test]
    fn slow_trackpad_sends_one_arrow_per_whole_line(cx: &mut TestAppContext) {
        let workbench = terminal(cx, "\x1b[?1049hhello");
        let none = Modifiers::default();
        let select_hello = |this: &mut Workbench| {
            let screen = this.state.screen_mut("t").unwrap();
            screen.begin_selection(0, 0, 1);
            screen.extend_selection(0, 4);
            assert!(screen.has_selection());
        };
        workbench.update(cx, |this, cx| {
            // `send_input` clears any selection, so a kept selection means nothing was sent.
            select_hello(this);
            super::wheel(this, "t", &wheel(0.0, 0.4, none), cx);
            assert!(this.state.screen("t").unwrap().has_selection());
            super::wheel(this, "t", &wheel(0.0, 0.4, none), cx);
            assert!(this.state.screen("t").unwrap().has_selection());
            // 1.2 lines -> 1 arrow sent, 0.2 left.
            super::wheel(this, "t", &wheel(0.0, 0.4, none), cx);
            assert!(!this.state.screen("t").unwrap().has_selection());
            select_hello(this);
            super::wheel(this, "t", &wheel(0.0, 0.4, none), cx);
            assert!(this.state.screen("t").unwrap().has_selection());
            // 0.2 + 0.4 + 0.4 = 1.0 -> 1 arrow sent.
            super::wheel(this, "t", &wheel(0.0, 0.4, none), cx);
            assert!(!this.state.screen("t").unwrap().has_selection());
        });
    }

    #[gpui::test]
    fn sideways_wheel_and_shift_sideways_scrollback(cx: &mut TestAppContext) {
        let history: String = (0..30).map(|n| format!("line {n}\r\n")).collect();
        let workbench = terminal(cx, &history);
        let shift = Modifiers::shift();
        workbench.update(cx, |this, cx| {
            super::wheel(this, "t", &wheel(3.0, 1.5, Modifiers::default()), cx);
            assert!(!this.state.screen("t").unwrap().scrolled_back());
            super::wheel(this, "t", &wheel(3.0, 0.0, shift), cx);
            assert!(this.state.screen("t").unwrap().scrolled_back());
        });
    }

    #[gpui::test]
    fn any_motion_reports_hover_once_per_cell_inside_grid_without_breaking_links(
        cx: &mut TestAppContext,
    ) {
        let workbench = terminal(cx, "\x1b[?1003h\x1b[?1006hhttps://example.com");
        let moved = |pos: Point<Pixels>, modifiers: Modifiers| MouseMoveEvent {
            position: pos,
            pressed_button: None,
            modifiers,
        };
        let mac = cfg!(target_os = "macos");
        let link_mods = Modifiers {
            platform: mac,
            control: !mac,
            ..Modifiers::default()
        };
        workbench.update(cx, |this, cx| {
            this.sent.clear();
            let none = Modifiers::default();
            let ev1 = moved(cell_pos(0, 2), none);
            hover_motion(this, "t", &ev1);
            hover_motion(this, "t", &ev1);
            hover_motion(this, "t", &moved(cell_pos(0, 3), none));
            hover_motion(this, "t", &moved(point(px(-5.0), px(10.0)), none));
            assert_eq!(
                this.sent,
                [
                    soyeht_client::Command::Input {
                        pane_id: "t".into(),
                        bytes: b"\x1b[<35;3;1M".to_vec(),
                    },
                    soyeht_client::Command::Input {
                        pane_id: "t".into(),
                        bytes: b"\x1b[<35;4;1M".to_vec(),
                    },
                ]
            );
            this.terminal_hover("t", (cell_pos(0, 2), &link_mods), cx);
            assert!(this.hovered_link("t").is_some());
        });
    }

    #[gpui::test]
    fn a_lost_selection_release_ends_on_motion_or_new_left_press(cx: &mut TestAppContext) {
        let none = Modifiers::default();
        let workbench = terminal(cx, "hello world");
        workbench.update(cx, |this, cx| {
            this.terminal_mouse_down("t", &down(MouseButton::Left, (0, 0), none), cx);
            assert!(this.panes.of("t").terminal.dragging);
            let idle = MouseMoveEvent {
                position: cell_pos(0, 2),
                pressed_button: None,
                modifiers: none,
            };
            this.terminal_drag("t", &idle, cx);
            assert!(!this.panes.of("t").terminal.dragging);

            this.terminal_mouse_down("t", &down(MouseButton::Left, (0, 0), none), cx);
            assert!(this.panes.of("t").terminal.dragging);
            this.terminal_mouse_down("t", &down(MouseButton::Left, (0, 6), none), cx);
            this.terminal_drag("t", &drag_move(MouseButton::Left, (0, 10), none), cx);
            this.terminal_release("t", &up(MouseButton::Left, (0, 10), none), cx);
            assert_eq!(this.terminal_selection("t").as_deref(), Some("world"));
        });
    }

    #[gpui::test]
    fn hiding_the_pane_ends_a_selection_drag_and_stops_edge_scrolling(cx: &mut TestAppContext) {
        let history: String = (0..40).map(|n| format!("line {n}\r\n")).collect();
        let workbench = terminal(cx, &history);
        let none = Modifiers::default();
        let above = MouseMoveEvent {
            position: point(px(5.0), px(-30.0)),
            pressed_button: Some(MouseButton::Left),
            modifiers: none,
        };
        workbench.update(cx, |this, cx| {
            this.terminal_mouse_down("t", &down(MouseButton::Left, (10, 0), none), cx);
            this.terminal_drag("t", &above, cx);
        });
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        let before_hide = workbench.update(cx, |this, cx| {
            assert!(this.panes.of("t").terminal.dragging);
            let screen = this.state.screen("t").unwrap();
            assert!(screen.scrolled_back());
            let contents = screen.contents();
            this.select_destination(crate::destination::Destination::Tasks, cx);
            contents
        });
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        cx.read(|cx| {
            let this = workbench.read(cx);
            assert!(!this.panes.get("t").unwrap().terminal.dragging);
            assert_eq!(this.state.screen("t").unwrap().contents(), before_hide);
        });
    }
}
