//! Where a terminal that is not open yet will be drawn, so that its shell starts at the size of
//! the view it will have: a shell writes its first prompt for the size it is started at, and the
//! history keeps what it wrote.

use super::State;
use crate::layout;
use soyeht_protocol::{
    Pane, PaneMode, WorkspacePaneLayoutKind as Kind, WorkspacePaneLayoutLeaf as Leaf,
};

/// Stands for the new pane in the arrangement; the engine has not named it yet.
const NEW: &str = "new-terminal";

impl State {
    /// The room (width, height) the card of the terminal that request `ticket` opens will have on
    /// a stage of `viewport`: beside the pane a split was asked for, else where the arrangement
    /// puts a new pane. `terminals_only` is a stage that shows no other kind of pane. `None` for a
    /// request this replica does not wait for.
    pub fn new_terminal_room(
        &self,
        ticket: u64,
        viewport: (f64, f64),
        terminals_only: bool,
    ) -> Option<(f64, f64)> {
        let expected = self
            .expected
            .iter()
            .find(|expected| expected.ticket == ticket)?;
        let workspace_id = &expected.workspace_id;
        let sizing = self.sizing_of(workspace_id);
        let new = Leaf {
            pane_id: NEW.to_owned(),
            kind: Kind::Terminal,
        };
        let tree = if let Some((anchor, axis)) = &expected.split {
            let all = self.layout(workspace_id, |_| true)?;
            let mut tree = layout::split_with(&all, anchor, new, axis.clone())?;
            if terminals_only {
                for leaf in layout::panes_of(&tree.clone()) {
                    if leaf.kind != Kind::Terminal {
                        tree = layout::remove_pane(tree, &leaf.pane_id)?;
                    }
                }
            }
            tree
        } else {
            let shows = |pane: &Pane| !terminals_only || pane.mode == PaneMode::Terminal;
            let panes = self.drawn_panes(workspace_id, shows);
            let stored = &self.workspace(workspace_id)?.layout;
            layout::resolve_with(stored, &panes, Some(new), &sizing)?
        };
        layout::pane_size(&tree, NEW, viewport, &sizing)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        State,
        testing::{connected, event, pane_json, stored_layout},
    };
    use serde_json::json;
    use soyeht_protocol::{EventName, WorkspacePaneLayoutAxis as Axis};

    const STAGE: (f64, f64) = (1200.0, 800.0);

    /// What the new pane `new` is given once the engine has opened it for request `ticket`.
    fn drawn(state: &mut State, ticket: u64, terminals_only: bool) -> Option<(f64, f64)> {
        let mut effects = state.apply(crate::Event::Opened {
            ticket,
            pane_id: "new".into(),
        });
        effects.extend(state.apply(event(
            EventName::PaneCreated,
            json!({"pane": pane_json("new", "w", "terminal")}),
        )));
        let split = stored_layout(&effects);
        let tree = state.layout("w", |pane| {
            !terminals_only || pane.mode == soyeht_protocol::PaneMode::Terminal
        })?;
        assert!(split.is_none_or(|stored| terminals_only || stored == tree));
        crate::layout::pane_size(&tree, "new", STAGE, &state.sizing_of("w"))
    }

    #[test]
    fn a_new_terminal_is_expected_where_it_is_then_drawn() {
        for terminals_only in [false, true] {
            for panes in [
                &[][..],
                &[("a", "terminal")],
                &[("a", "agent"), ("b", "terminal")],
            ] {
                let mut state = connected(panes);
                state.expect_open(1, "w");
                let expected = state.new_terminal_room(1, STAGE, terminals_only);
                assert!(expected.is_some());
                assert_eq!(expected, drawn(&mut state, 1, terminals_only), "{panes:?}");
            }
        }
    }

    #[test]
    fn a_split_terminal_is_expected_in_its_half_of_the_pane() {
        for (axis, half) in [
            (Axis::Horizontal, (600.0, 800.0)),
            (Axis::Vertical, (1200.0, 400.0)),
        ] {
            let mut state = connected(&[("a", "terminal")]);
            state.expect_split(1, "a", axis).unwrap();
            let expected = state.new_terminal_room(1, STAGE, false);
            assert_eq!(expected, Some(half));
            assert_eq!(expected, drawn(&mut state, 1, false));
        }
    }

    #[test]
    fn a_split_on_a_stage_of_terminals_has_the_room_of_the_panes_it_does_not_show() {
        let mut state = connected(&[("a", "agent"), ("b", "terminal")]);
        state.expect_split(1, "b", Axis::Vertical).unwrap();
        let expected = state.new_terminal_room(1, STAGE, true);
        assert_eq!(expected, Some((1200.0, 400.0)));
        assert_eq!(expected, drawn(&mut state, 1, true));
        assert_eq!(state.new_terminal_room(9, STAGE, true), None);
    }
}
