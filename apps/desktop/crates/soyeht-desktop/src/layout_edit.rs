//! Changing how the panes are arranged: splitting a pane, and dragging or double-clicking a
//! divider as the Mac does (`PaneDividerEditing`). The rules that decide the new weights are
//! `soyeht_client::layout`'s; this keeps the gesture and carries out what the replica asks for.

use crate::{
    destination::Destination,
    stage::{Room, Stage},
    terminal_view,
    workbench::Workbench,
};
use gpui::{Context, Pixels, Point};
use soyeht_client::state::problem::kind;
use soyeht_client::{Command, State, layout};
use soyeht_protocol::{WorkspacePaneLayoutAxis as Axis, WorkspacePaneLayoutNode as Node};

const NOT_RESIZED: &str = "Couldn't resize the panes. The layout was not changed.";
const NOT_EQUALIZED: &str = "Couldn't equalize the panes. The layout was not changed.";

/// The divider after child `divider` of the split at `path`: the same in every frame, so a
/// drag keeps its divider while the panes move under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DividerKey {
    pub(crate) path: Vec<usize>,
    pub(crate) divider: usize,
}

/// A divider being dragged: where the pointer went down and the arrangement the drag started
/// from, which every move of the pointer resizes by the whole distance (not by the last step).
struct Gesture {
    workspace_id: String,
    key: DividerKey,
    axis: Axis,
    start: Point<Pixels>,
    base: Node,
}

/// What the pointer is dragging in the arrangement of the panes: a divider or a pane.
#[derive(Default)]
pub(crate) struct Gestures {
    gesture: Option<Gesture>,
    pub(crate) redock: crate::redock::Redock,
}

impl Gestures {
    /// Whether a divider is being dragged.
    pub(crate) fn dragging_divider(&self) -> bool {
        self.gesture.is_some()
    }
}

impl Workbench {
    /// Splits a pane: the new pane opens beside it at once, of the same kind (in the Web place,
    /// always a web pane), in the same workspace, with no chooser (the Mac does the same:
    /// `PaneSplitPolicy`).
    pub(crate) fn split_pane(&mut self, pane_id: &str, axis: Axis, cx: &mut Context<Self>) {
        // A new pane is opened beside the others, which are shown again (ADR 0184).
        self.stage.zoom.leave();
        let ticket = self.next_ticket();
        if let Some(workspace_id) = self.state.expect_split(ticket, pane_id, axis) {
            let web_place = self.destination == Destination::Web;
            let command = self
                .state
                .split_request(pane_id, workspace_id, web_place, ticket);
            self.send_open(command, ticket, cx);
        }
    }

    /// Whether the panes can be rearranged, by their dividers or their headers: the arrangement
    /// stored for a workspace is of all its panes, which only the agents' place shows.
    pub(crate) fn arrangement_editable(&self) -> bool {
        self.destination == Destination::Agents
    }

    /// The pointer went down on a divider: remember the arrangement the drag starts from.
    pub(crate) fn divider_pressed(&mut self, key: DividerKey, axis: Axis, start: Point<Pixels>) {
        self.state.cancel_layout_draft();
        self.stage.gestures.gesture = self.arrangement().map(|(workspace_id, base)| {
            self.state.draft_layout(&workspace_id, base.clone());
            Gesture {
                workspace_id,
                key,
                axis,
                start,
                base,
            }
        });
    }

    /// The pointer moved with a divider held: show the arrangement that distance makes.
    pub(crate) fn divider_dragged(
        &mut self,
        key: &DividerKey,
        pointer: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self
            .stage
            .gestures
            .gesture
            .as_ref()
            .is_none_or(|gesture| &gesture.key != key)
        {
            return;
        }
        if !self.gesture_is_live() {
            self.end_gesture();
            cx.notify();
            return;
        }
        let Some(gesture) = &self.stage.gestures.gesture else {
            return;
        };
        let workspace_id = gesture.workspace_id.clone();
        let delta = match gesture.axis {
            Axis::Horizontal => pointer.x - gesture.start.x,
            Axis::Vertical => pointer.y - gesture.start.y,
        };
        let resized = layout::resize(
            &gesture.base,
            &key.path,
            key.divider,
            f64::from(f32::from(delta)),
            self.stage_size(),
            &self.state.sizing_of(&workspace_id),
        );
        if let Ok(tree) = resized {
            self.state.draft_layout(&workspace_id, tree);
        } else {
            // The person is told; the drag is over and the stored arrangement shows again.
            self.drop_gesture(kind::LAYOUT_NOT_RESIZED, NOT_RESIZED);
        }
        cx.notify();
    }

    /// The pointer let go: store the arrangement the drag made.
    pub(crate) fn divider_released(&mut self, cx: &mut Context<Self>) {
        if !self.stage.gestures.dragging_divider() {
            return;
        }
        if self.gesture_is_live() {
            self.stage.gestures.gesture = None;
            let effects = self.state.commit_layout_draft();
            self.run_effects(effects);
        } else {
            self.end_gesture();
        }
        cx.notify();
    }

    /// A double click: the panes of the split share the room equally.
    pub(crate) fn divider_equalized(&mut self, key: &DividerKey, cx: &mut Context<Self>) {
        self.end_gesture();
        let Some((workspace_id, tree)) = self.arrangement() else {
            return;
        };
        let sizing = self.state.sizing_of(&workspace_id);
        let equal = layout::equalize(&tree, &key.path, self.stage_size(), &sizing);
        if let Ok(equal) = equal {
            self.state.draft_layout(&workspace_id, equal);
            let effects = self.state.commit_layout_draft();
            self.run_effects(effects);
        } else {
            self.drop_gesture(kind::LAYOUT_NOT_EQUALIZED, NOT_EQUALIZED);
        }
        cx.notify();
    }

    /// Whether the held divider gesture still belongs to the selected workspace and its draft.
    fn gesture_is_live(&self) -> bool {
        self.stage.gestures.gesture.as_ref().is_some_and(|gesture| {
            self.workspace_id().as_deref() == Some(gesture.workspace_id.as_str())
                && self.state.has_layout_draft(&gesture.workspace_id)
        })
    }

    fn end_gesture(&mut self) {
        self.stage.gestures.gesture = None;
        self.state.cancel_layout_draft();
    }

    fn drop_gesture(&mut self, kind: &str, message: &str) {
        self.end_gesture();
        self.state.report(kind, message);
    }

    /// The selected workspace and the arrangement of all its panes on screen.
    pub(crate) fn arrangement(&self) -> Option<(String, Node)> {
        let workspace_id = self.workspace_id()?;
        let tree = self.state.layout(&workspace_id, |_| true)?;
        Some((workspace_id, tree))
    }

    fn workspace_id(&self) -> Option<String> {
        self.state
            .selected_workspace()
            .map(|workspace| workspace.workspace_id.clone())
    }

    /// The room the panes are drawn in (width, height): the stage without the halo around it.
    fn stage_size(&self) -> (f64, f64) {
        self.stage.room.map_or((0.0, 0.0), |room| room.size)
    }

    /// `command`, with the size of its view when it opens a terminal.
    pub(crate) fn sized(&self, command: Command) -> Command {
        let room = self.stage.room;
        TerminalPlace::new(room, &self.stage, self.destination).sized(&self.state, command)
    }
}

/// Where a machine's new terminals are drawn: the room the window measured, which it has whichever
/// machine is in view, and how that machine's panes are shown in it.
#[derive(Clone, Copy)]
pub(crate) struct TerminalPlace {
    room: Option<Room>,
    zoomed: bool,
    terminals_only: bool,
}

impl TerminalPlace {
    /// `stage` and `destination` are the machine's own; `room` is None until a frame was drawn.
    pub(crate) fn new(room: Option<Room>, stage: &Stage, destination: Destination) -> Self {
        Self {
            room,
            zoomed: stage.zoom.is_zoomed(),
            terminals_only: destination == Destination::Terminal,
        }
    }

    /// The size `(rows, columns)` the terminal that request `ticket` opens will have.
    fn size(self, state: &State, ticket: u64) -> Option<(u16, u16)> {
        let room = self.room?;
        // The new pane takes the focus, and the zoom follows it.
        let card = if self.zoomed {
            room.size
        } else {
            state.new_terminal_room(ticket, room.size, self.terminals_only)?
        };
        Some(terminal_view::grid_in_card(room.cell, card))
    }

    /// `command`, with the size of its view when it opens a terminal: the shell writes its first
    /// prompt for the size it starts at.
    pub(crate) fn sized(self, state: &State, mut command: Command) -> Command {
        if let Command::CreateTerminal { ticket, size, .. } = &mut command {
            *size = self.size(state, *ticket);
        }
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::machines::testing::{draw, tell, window};
    use gpui::{Entity, TestAppContext};
    use serde_json::json;
    use soyeht_client::Event;
    use soyeht_protocol::EventName;

    fn size_of(window: &Workbench, ticket: u64) -> Option<(u16, u16)> {
        TerminalPlace::new(window.stage.room, &window.stage, window.destination)
            .size(&window.state, ticket)
    }

    /// Opens pane `id` for the request `expect` makes. Answers the size it is asked for at, which
    /// is the size its screen has once the window has drawn it.
    fn opened(
        workbench: &Entity<Workbench>,
        cx: &mut TestAppContext,
        id: &str,
        expect: impl Fn(&mut State, u64),
    ) -> (u16, u16) {
        let asked = workbench.update(cx, |this, cx| {
            let ticket = this.next_ticket();
            expect(&mut this.state, ticket);
            let asked = size_of(this, ticket);
            // The room is the terminal's, whether it runs a shell or a harness.
            for harness in [None, Some("registry.some".to_owned())] {
                let command = this.sized(Command::CreateTerminal {
                    workspace_id: this.workspace_id().unwrap(),
                    harness,
                    cwd: None,
                    size: None,
                    ticket,
                });
                assert!(matches!(command, Command::CreateTerminal { size, .. } if size == asked));
            }
            let anchor = this.state.pane("t").unwrap();
            let mut pane = serde_json::to_value(anchor).unwrap();
            pane["paneId"] = json!(id);
            let events = vec![
                Event::Opened {
                    ticket,
                    pane_id: id.to_owned(),
                },
                Event::Notification {
                    name: EventName::PaneCreated,
                    params: json!({"eventId": id, "at": "now", "pane": pane}),
                },
            ];
            tell(this, events, cx);
            asked
        });
        draw(cx, workbench);
        let drawn = workbench.update(cx, |this, _| {
            let geometry = this.panes.of(id).terminal.geometry;
            geometry.map(|(bounds, cell)| cell.grid(bounds))
        });
        assert_eq!(asked, drawn, "{id}");
        asked.unwrap()
    }

    #[gpui::test]
    fn a_new_terminal_is_asked_for_at_the_size_it_is_then_drawn_at(cx: &mut TestAppContext) {
        let workbench = window(cx, false);
        let before = workbench.update(cx, |this, _| size_of(this, 1));
        assert_eq!(before, None, "no frame has measured the stage yet");
        draw(cx, &workbench);
        let split = |axis: Axis| {
            move |state: &mut State, ticket| {
                state.expect_split(ticket, "t", axis.clone()).unwrap();
            }
        };
        let beside = opened(&workbench, cx, "beside", split(Axis::Horizontal));
        let below = opened(&workbench, cx, "below", split(Axis::Vertical));
        assert!(below.0 < beside.0, "{below:?} is not lower than {beside:?}");
        let workspace = workbench.update(cx, |this, _| this.workspace_id().unwrap());
        opened(&workbench, cx, "placed", |state, ticket| {
            state.expect_open(ticket, &workspace);
        });
    }

    fn split_window(cx: &mut TestAppContext) -> (Entity<Workbench>, DividerKey, Node) {
        use crate::workbench::machines::testing::snapshot;
        let workbench = window(cx, false);
        let mut snap = snapshot("terminal");
        let mut second = snap.panes[0].clone();
        second.pane_id = "t2".into();
        snap.panes.push(second);
        let mut other = snap.workspaces[0].clone();
        other.workspace_id = "w2".into();
        let mut other_pane = snap.panes[0].clone();
        other_pane.pane_id = "t3".into();
        other_pane.workspace_id = "w2".into();
        snap.workspaces[0].layout = serde_json::from_value(json!({
            "version": 2,
            "mode": "custom",
            "tree": {
                "axis": "horizontal",
                "children": [
                    {"weight": 1.0, "node": {"paneId": "t", "kind": "terminal"}},
                    {"weight": 1.0, "node": {"paneId": "t2", "kind": "terminal"}}
                ]
            }
        }))
        .unwrap();
        snap.workspaces.push(other);
        snap.panes.push(other_pane);
        workbench.update(cx, |this, cx| tell(this, vec![Event::Connected(snap)], cx));
        draw(cx, &workbench);
        let confirmed = workbench.read_with(cx, |this, _| this.arrangement().unwrap().1);
        let key = DividerKey {
            path: Vec::new(),
            divider: 0,
        };
        (workbench, key, confirmed)
    }

    #[gpui::test]
    fn a_divider_drag_stops_when_the_confirmed_layout_is_restored(cx: &mut TestAppContext) {
        use gpui::{point, px};
        let (workbench, key, confirmed) = split_window(cx);
        let start = point(px(400.0), px(200.0));
        // Drag and release to create an unconfirmed optimistic layout.
        workbench.update(cx, |this, cx| {
            this.divider_pressed(key.clone(), Axis::Horizontal, start);
            this.divider_dragged(&key, point(px(460.0), px(200.0)), cx);
            this.divider_released(cx);
        });
        let optimistic = workbench.read_with(cx, |this, _| this.arrangement().unwrap().1);
        assert_ne!(optimistic, confirmed);
        // Start a second drag on the unconfirmed tree, then clear the draft as
        // restore_confirmed_layout does when the previous save fails.
        workbench.update(cx, |this, _| {
            this.divider_pressed(key.clone(), Axis::Horizontal, start);
            assert!(this.state.has_layout_draft("w"));
            this.state.cancel_layout_draft();
        });
        // Moving and releasing must not resize the stale base or install a new draft.
        workbench.update(cx, |this, cx| {
            this.divider_dragged(&key, point(px(470.0), px(200.0)), cx);
            this.divider_released(cx);
        });
        assert_eq!(
            workbench.read_with(cx, |this, _| this.arrangement().unwrap().1),
            optimistic
        );
        assert!(!workbench.read_with(cx, |this, _| this.state.has_layout_draft("w")));
        assert!(!workbench.read_with(cx, |this, _| this.stage.gestures.dragging_divider()));
    }

    #[gpui::test]
    fn switching_workspaces_mid_drag_cancels_the_divider_gesture(cx: &mut TestAppContext) {
        use gpui::{point, px};
        let (workbench, key, _) = split_window(cx);
        let other_before =
            workbench.read_with(cx, |this, _| this.state.layout("w2", |_| true).unwrap());
        workbench.update(cx, |this, cx| {
            this.divider_pressed(key.clone(), Axis::Horizontal, point(px(400.0), px(200.0)));
            this.state.select_workspace("w2");
            this.divider_dragged(&key, point(px(460.0), px(200.0)), cx);
        });
        assert_eq!(
            workbench.read_with(cx, |this, _| this.arrangement().unwrap()),
            ("w2".to_owned(), other_before)
        );
        assert!(!workbench.read_with(cx, |this, _| this.state.has_layout_draft("w2")));
        assert!(!workbench.read_with(cx, |this, _| this.stage.gestures.dragging_divider()));
    }
}
