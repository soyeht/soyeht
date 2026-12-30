//! The pointer and the clipboard in a terminal pane: selecting text, copying it, pasting, and
//! opening a web address. What a selection or an address is lives in `soyeht_client::screen`;
//! this turns the window's events into those calls.

use crate::{
    file_open::Files,
    open_menu::Menu,
    shortcuts, terminal_mouse,
    terminal_view::CellSize,
    workbench::{CopySelection, Workbench},
};
use std::time::Duration;

use gpui::{
    Bounds, ClipboardItem, Context, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Window,
};
use soyeht_client::{
    editor::keys::Action as EditorAction,
    keys,
    screen::{
        TerminalScreen,
        links::Link,
        mouse,
        selection::{Located, Span, locate},
        settle::Settle,
    },
};
use soyeht_protocol::PaneMode;

/// How often a drag held past an edge scrolls.
const DRAG_SCROLL_INTERVAL: Duration = Duration::from_millis(50);

/// The cell the pointer is over in a drag, and the lines a step of the timer scrolls (toward
/// older lines when positive, none while the pointer is over the screen).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DragPoint {
    row: u16,
    column: u16,
    lines: i32,
}

/// What the window keeps for a terminal pane besides its screen.
#[derive(Default)]
pub(crate) struct TerminalUi {
    /// Where the screen was last drawn, and the size of a cell there.
    pub geometry: Option<(Bounds<Pixels>, CellSize)>,
    /// A drag that selects text is under way.
    pub dragging: bool,
    /// Which drag it is, so that the timer of one that ended does not scroll the next.
    pub drag_epoch: u32,
    /// Where the pointer is in the drag, and how far it scrolls each step: what the timer acts on
    /// while the pointer rests past an edge.
    pub drag_point: Option<DragPoint>,
    /// A button press sent to the terminal program, followed until its release.
    pub mouse_drag: Option<mouse::ActiveDrag>,
    /// The last cell reported for any-motion (`?1003h`) pointer movement with no button held.
    pub hover_cell: Option<(u16, u16)>,
    /// The address under the pointer while the link key is down.
    pub hover: Option<Link>,
    /// Where the context menu was opened, and the address that was under the pointer there.
    pub menu_at: Point<Pixels>,
    pub menu_link: Option<Link>,
    /// The sizes the view has asked for, which the screen is fitted to once one holds.
    pub settle: Settle,
}

/// Whether a click with these keys held opens the address under it: Control on Linux and
/// Windows, Command on the Mac (as in its terminals).
fn opens_links(modifiers: &Modifiers) -> bool {
    shortcuts::command_held(modifiers)
}

impl Workbench {
    /// Called while painting a terminal: where its screen is.
    pub fn record_terminal_geometry(
        &mut self,
        pane_id: &str,
        bounds: Bounds<Pixels>,
        cell: CellSize,
    ) {
        self.panes.of(pane_id).terminal.geometry = Some((bounds, cell));
    }

    /// The address under the pointer while the link key is down, for the painter to underline.
    pub fn hovered_link(&self, pane_id: &str) -> Option<Span> {
        self.panes
            .get(pane_id)?
            .terminal
            .hover
            .as_ref()
            .map(|link| link.span)
    }

    pub fn terminal_dragging(&self, pane_id: &str) -> bool {
        self.panes
            .get(pane_id)
            .is_some_and(|ui| ui.terminal.dragging || ui.terminal.mouse_drag.is_some())
    }

    pub(crate) fn terminal_cell(&self, pane_id: &str, at: Point<Pixels>) -> Option<Located> {
        let (bounds, cell) = self.panes.get(pane_id)?.terminal.geometry?;
        // The screen can have more rows or columns than the view shows (see
        // `TerminalScreen::fitted`), and the pointer only reaches what the view draws.
        let (screen_rows, screen_columns) = self.state.screen(pane_id)?.size();
        let (view_rows, view_columns) = cell.grid(bounds);
        if view_rows == 0 || view_columns == 0 {
            return None;
        }
        let grid = (screen_rows.min(view_rows), screen_columns.min(view_columns));
        let pair = |x: Pixels, y: Pixels| (f32::from(x), f32::from(y));
        Some(locate(
            pair(at.x, at.y),
            pair(bounds.origin.x, bounds.origin.y),
            pair(cell.width, cell.height),
            grid,
        ))
    }

    pub(crate) fn terminal_mouse_down(
        &mut self,
        pane_id: &str,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        if terminal_mouse::held(self, pane_id, event, cx) {
            return;
        }
        let Some(at) = self.terminal_cell(pane_id, event.position) else {
            return;
        };
        if opens_links(&event.modifiers)
            && let Some(link) = self.link_at_cell(pane_id, &at)
            && self.open_link(pane_id, &link, cx)
        {
            return;
        }
        if terminal_mouse::press(self, pane_id, event, cx) {
            return;
        }
        // Where a program has the mouse, Shift only says that the press is not the program's.
        let grows =
            event.modifiers.shift && terminal_mouse::protocol(self, pane_id, false).is_none();
        let Some(screen) = self.state.screen_mut(pane_id) else {
            return;
        };
        if grows && screen.has_selection() {
            screen.extend_selection(at.row, at.column);
        } else {
            screen.begin_selection(at.row, at.column, event.click_count);
        }
        let ui = &mut self.panes.of(pane_id).terminal;
        let started = !ui.dragging;
        ui.dragging = true;
        ui.drag_point = None;
        if started {
            ui.drag_epoch = ui.drag_epoch.wrapping_add(1);
            let epoch = ui.drag_epoch;
            self.scroll_while_dragging(pane_id, epoch, cx);
        }
        cx.notify();
    }

    /// While the pointer rests past an edge no event comes, so a timer keeps scrolling the drag
    /// and growing the selection until it ends.
    fn scroll_while_dragging(&self, pane_id: &str, epoch: u32, cx: &mut Context<Self>) {
        let pane_id = pane_id.to_owned();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(DRAG_SCROLL_INTERVAL).await;
                let again = this.update(cx, |this, cx| this.step_drag_scroll(&pane_id, epoch, cx));
                if !matches!(again, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// One step of the timer. Whether the drag it belongs to is still under way.
    fn step_drag_scroll(&mut self, pane_id: &str, epoch: u32, cx: &mut Context<Self>) -> bool {
        let Some(ui) = self.panes.get(pane_id).map(|ui| &ui.terminal) else {
            return false;
        };
        if !ui.dragging || ui.drag_epoch != epoch {
            return false;
        }
        let point = ui.drag_point;
        // Off the stage the pane is not painted, and the release of the button never reaches it.
        let shown = self
            .stage_focused_pane()
            .is_some_and(|pane| pane.pane_id == pane_id);
        if !shown {
            self.end_terminal_selection(pane_id, cx);
            return false;
        }
        if let Some(point) = point.filter(|point| point.lines != 0)
            && let Some(screen) = self.state.screen_mut(pane_id)
        {
            screen.scroll(point.lines);
            screen.extend_selection(point.row, point.column);
            cx.notify();
        }
        true
    }

    /// The pointer moved anywhere in the window while a drag was under way.
    pub(crate) fn terminal_drag(
        &mut self,
        pane_id: &str,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        if terminal_mouse::motion(self, pane_id, event, cx) {
            return;
        }
        if !self
            .panes
            .get(pane_id)
            .is_some_and(|ui| ui.terminal.dragging)
        {
            return;
        }
        match event.pressed_button {
            Some(MouseButton::Left) => {}
            Some(_) => return,
            None => return self.end_terminal_selection(pane_id, cx),
        }
        let Some(at) = self.terminal_cell(pane_id, event.position) else {
            return;
        };
        self.panes.of(pane_id).terminal.drag_point = Some(DragPoint {
            row: at.row,
            column: at.column,
            lines: at.edge_scroll(),
        });
        if let Some(screen) = self.state.screen_mut(pane_id) {
            screen.extend_selection(at.row, at.column);
            cx.notify();
        }
    }

    pub(crate) fn terminal_release(
        &mut self,
        pane_id: &str,
        event: &MouseUpEvent,
        cx: &mut Context<Self>,
    ) {
        if terminal_mouse::release(self, pane_id, event, cx) {
            return;
        }
        if event.button == MouseButton::Left {
            self.end_terminal_selection(pane_id, cx);
        }
    }

    pub(crate) fn end_terminal_selection(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        if self
            .panes
            .get(pane_id)
            .is_some_and(|ui| ui.terminal.dragging)
        {
            let ui = &mut self.panes.of(pane_id).terminal;
            ui.dragging = false;
            ui.drag_point = None;
            #[cfg(target_os = "linux")]
            terminal_mouse::copy_primary(self, pane_id, cx);
            cx.notify();
        }
    }

    /// The pointer moved over the screen: with the link key down, the address under it is marked.
    pub(crate) fn terminal_hover(
        &mut self,
        pane_id: &str,
        (at, modifiers): (Point<Pixels>, &Modifiers),
        cx: &mut Context<Self>,
    ) {
        if self.terminal_dragging(pane_id) {
            return;
        }
        let hover = if opens_links(modifiers) {
            self.link_under((pane_id, at), cx)
        } else {
            None
        };
        let ui = &mut self.panes.of(pane_id).terminal;
        if ui.hover != hover {
            ui.hover = hover;
            cx.notify();
        }
    }

    /// The address under the pointer, or the reference whose file the window knows to be in the
    /// pane's workspace: the link to underline. A reference it has not asked about yet is not
    /// one until the disk answers, off the UI thread, and the window is drawn again.
    fn link_under(
        &mut self,
        (pane_id, at): (&str, Point<Pixels>),
        cx: &mut Context<Self>,
    ) -> Option<Link> {
        let link = self.link_at_point(pane_id, at)?;
        match &link.file {
            Some(reference) => {
                let files = self.terminal_files(pane_id, cx)?;
                files.resolve(reference).map(|_| link)
            }
            None => Some(link),
        }
    }

    /// The address or the file reference under the pointer, whether or not the file is there.
    fn link_at_point(&mut self, pane_id: &str, at: Point<Pixels>) -> Option<Link> {
        let cell = self.terminal_cell(pane_id, at)?;
        self.link_at_cell(pane_id, &cell)
    }

    /// The files of the workspace a terminal belongs to.
    fn terminal_files(&self, pane_id: &str, cx: &mut Context<Self>) -> Option<Files> {
        self.files_of(pane_id, self.markdown.probes.clone(), cx)
    }

    /// The address or the file reference at a cell, whether or not the file is there.
    fn link_at_cell(&mut self, pane_id: &str, at: &Located) -> Option<Link> {
        let dialect = self.machines.in_view_dialect();
        let screen = self.state.screen_mut(pane_id)?;
        screen.link_at(at.row, at.column, dialect)
    }

    /// Opens a link: an address in the system browser (`open_pane_address` says when another
    /// machine's is not), a file in the editor at its line once the disk says it is in the
    /// workspace. False when the link is a file the window knows is not
    /// there, so that the click is an ordinary one.
    fn open_link(&mut self, pane_id: &str, link: &Link, cx: &mut Context<Self>) -> bool {
        let Some(reference) = &link.file else {
            let machine = self.machines.in_view().clone();
            self.open_pane_address(&machine, &link.url, cx);
            return true;
        };
        let Some(files) = self.terminal_files(pane_id, cx) else {
            return false;
        };
        if files.known_missing(reference) {
            return false;
        }
        files.open(reference);
        true
    }

    /// The secondary button: the menu of what can be done here.
    pub(crate) fn terminal_context_menu(
        &mut self,
        pane_id: &str,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let link = self.link_at_point(pane_id, at);
        let ui = &mut self.panes.of(pane_id).terminal;
        ui.menu_at = at;
        ui.menu_link = None;
        let menu = Menu::Terminal(pane_id.to_owned());
        let reference = link.as_ref().and_then(|link| link.file.clone());
        // A web address is a link at once; a reference is one once the disk says its file is there.
        if reference.is_none() {
            self.panes.of(pane_id).terminal.menu_link = link.clone();
        }
        self.toggle_menu(menu.clone(), cx);
        let (Some(link), Some(reference)) = (link, reference) else {
            return;
        };
        let Some(files) = self.terminal_files(pane_id, cx) else {
            return;
        };
        let pane_id = pane_id.to_owned();
        files.check(&reference, move |this, probed, cx| {
            // The menu was closed, or opened again somewhere else, while the disk answered.
            let open = this.menus.is_open(&menu);
            let ui = &mut this.panes.of(&pane_id).terminal;
            if probed.opening.is_some() && open && ui.menu_at == at {
                ui.menu_link = Some(link);
                cx.notify();
            }
        });
    }

    /// Copy: the selection of a terminal, or what an editor has selected.
    pub(crate) fn copy_selection(
        &mut self,
        _: &CopySelection,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.stage_focused_pane() else {
            cx.propagate();
            return;
        };
        let (mode, pane_id) = (pane.mode.clone(), pane.pane_id.clone());
        match mode {
            PaneMode::Editor => self.editor_action(&pane_id, EditorAction::Copy, cx),
            PaneMode::Agent if self.copy_transcript(cx) => {}
            PaneMode::Terminal => self.copy_terminal(&pane_id, cx),
            // Another kind of pane keeps the key for its own copy.
            _ => cx.propagate(),
        }
    }

    pub(crate) fn terminal_selection(&mut self, pane_id: &str) -> Option<String> {
        self.state.screen_mut(pane_id)?.selected_text()
    }

    /// Puts the selected text of a terminal on the clipboard. With nothing selected the clipboard
    /// keeps what it has.
    pub(crate) fn copy_terminal(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        if let Some(text) = self.terminal_selection(pane_id) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Pastes `text` into a terminal, bracketed when the program asked for it.
    pub(crate) fn paste_terminal_text(
        &mut self,
        pane_id: &str,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty() {
            return;
        }
        let bracketed = self
            .state
            .screen(pane_id)
            .is_some_and(TerminalScreen::bracketed_paste);
        self.send_input(pane_id, keys::paste(text, bracketed), cx);
    }

    /// Pastes the clipboard's text into a terminal.
    pub(crate) fn paste_terminal(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let item = cx.read_from_clipboard();
        self.paste_terminal_item(pane_id, item, cx);
    }

    /// Pastes the text of what was copied, when it has any.
    pub(crate) fn paste_terminal_item(
        &mut self,
        pane_id: &str,
        item: Option<ClipboardItem>,
        cx: &mut Context<Self>,
    ) {
        if let Some(text) = item.and_then(|item| item.text()) {
            self.paste_terminal_text(pane_id, &text, cx);
        }
    }

    /// Opens the link the context menu was opened on.
    pub(crate) fn open_menu_link(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        if let Some(link) = self.panes.of(pane_id).terminal.menu_link.take() {
            self.open_link(pane_id, &link, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{destination::Destination, workbench::machines::testing};
    use gpui::{Entity, TestAppContext, point, px};
    use soyeht_client::{Event, streams::StreamOutput};
    use soyeht_protocol::client_policy::MACHINE_LOCAL_ADDRESS;

    const ADDRESS: &str = "http://localhost:3000/";

    /// A terminal that printed `output`, drawn at the window's corner in cells of 10 by 20.
    fn terminal(cx: &mut TestAppContext, remote: bool, output: &str) -> Entity<Workbench> {
        let workbench = testing::window(cx, remote);
        workbench.update(cx, |this, cx| {
            let bytes = output.as_bytes().to_vec();
            let pane_id = "t".to_owned();
            this.apply(
                vec![Event::Terminal(StreamOutput::Bytes { pane_id, bytes })],
                cx,
            );
            let cell = CellSize {
                width: px(10.0),
                height: px(20.0),
            };
            let bounds = Bounds {
                origin: point(px(0.0), px(0.0)),
                size: gpui::size(px(800.0), px(480.0)),
            };
            this.record_terminal_geometry("t", bounds, cell);
        });
        workbench
    }

    /// Clicks with the link key on the first line of the terminal.
    fn link_click(workbench: &Entity<Workbench>, cx: &mut TestAppContext) {
        let mac = cfg!(target_os = "macos");
        let click = MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(25.0), px(10.0)),
            modifiers: Modifiers {
                platform: mac,
                control: !mac,
                ..Modifiers::default()
            },
            click_count: 1,
            first_mouse: false,
        };
        workbench.update(cx, |this, cx| this.terminal_mouse_down("t", &click, cx));
        cx.run_until_parked();
    }

    /// What was opened in the browser, and what the window says.
    fn outcome(
        workbench: &Entity<Workbench>,
        cx: &TestAppContext,
    ) -> (Option<String>, Option<String>) {
        let said = cx.read(|cx| workbench.read(cx).state.problem().map(str::to_owned));
        (cx.opened_url(), said)
    }

    fn refused() -> (Option<String>, Option<String>) {
        (None, Some(MACHINE_LOCAL_ADDRESS.to_owned()))
    }

    #[gpui::test]
    fn a_click_on_a_remote_terminals_own_address_opens_nothing_and_says_why(
        cx: &mut TestAppContext,
    ) {
        let workbench = terminal(cx, true, ADDRESS);
        link_click(&workbench, cx);
        assert_eq!(outcome(&workbench, cx), refused());
    }

    #[gpui::test]
    fn the_menu_of_a_remote_terminal_does_not_open_its_own_address(cx: &mut TestAppContext) {
        let workbench = terminal(cx, true, ADDRESS);
        workbench.update(cx, |this, cx| {
            this.terminal_context_menu("t", point(px(25.0), px(10.0)), cx);
            this.open_menu_link("t", cx);
        });
        assert_eq!(outcome(&workbench, cx), refused());
    }

    #[gpui::test]
    fn a_terminal_of_this_computer_opens_its_address_and_a_remote_one_another_machines(
        cx: &mut TestAppContext,
    ) {
        for (remote, address) in [(false, ADDRESS), (true, "https://example.com/x")] {
            let workbench = terminal(cx, remote, address);
            link_click(&workbench, cx);
            assert_eq!(outcome(&workbench, cx), (Some(address.to_owned()), None));
        }
    }

    #[gpui::test]
    fn a_file_of_a_remote_terminal_is_opened_by_its_engine_and_not_looked_for_here(
        cx: &mut TestAppContext,
    ) {
        for remote in [false, true] {
            let workbench = terminal(cx, remote, "src/main.rs:12");
            link_click(&workbench, cx);
            let opened = cx.read(|cx| workbench.read(cx).destination == Destination::Editor);
            // The workspace's folder is not on this computer: only its own engine has the file.
            assert_eq!(opened, remote);
        }
    }

    #[gpui::test]
    fn a_remote_terminals_references_are_read_as_its_machine_writes_paths(cx: &mut TestAppContext) {
        for (system, path) in [
            ("windows", Some("src/main.rs")),
            ("linux", Some("main.rs")),
            ("a system this build does not know", None),
        ] {
            let workbench = terminal(cx, true, r"src\main.rs:12");
            let read = workbench.update(cx, |this, cx| {
                testing::tell(this, vec![testing::runs(system)], cx);
                let link = this.link_at_point("t", point(px(45.0), px(10.0)))?;
                link.file.map(|file| file.path)
            });
            assert_eq!(read.as_deref(), path, "{system}");
        }
    }

    #[test]
    fn the_link_key_is_control_off_the_mac_and_command_on_it() {
        let control = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        let command = Modifiers {
            platform: true,
            ..Modifiers::default()
        };
        assert!(!opens_links(&Modifiers::default()));
        assert_eq!(opens_links(&control), !cfg!(target_os = "macos"));
        assert_eq!(opens_links(&command), cfg!(target_os = "macos"));
    }
}
