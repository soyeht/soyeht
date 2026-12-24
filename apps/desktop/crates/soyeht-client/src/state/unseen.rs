//! What the person has not seen of each pane's last turn (contract 24, sections 1.1 and 2), and which
//! panes a view shows: what the window says it draws. The rules are `needs_you`'s, and the cases the
//! Mac passes too are `marks`, `terminalMarks` and `inView` of `contracts/vectors/needs-you.json`.

use super::State;
use crate::needs_you;
use soyeht_protocol::{Pane, PaneMode, PaneState, TurnStopReason};
use std::borrow::Cow;

/// The panes of the selected workspace that the window draws.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum InView<'a> {
    /// None: the place in view draws no panes, or another machine is in view.
    #[default]
    Nothing,
    All,
    /// Those of one mode: the place of the terminals, of the editors or of the web pages.
    Mode(PaneMode),
    /// One, drawn alone: the panes are zoomed.
    Only(Cow<'a, str>),
}

impl InView<'_> {
    fn into_owned(self) -> InView<'static> {
        match self {
            InView::Nothing => InView::Nothing,
            InView::All => InView::All,
            InView::Mode(mode) => InView::Mode(mode),
            InView::Only(pane_id) => InView::Only(Cow::Owned(pane_id.into_owned())),
        }
    }
}

impl State {
    /// The window says what it draws. It says so every frame, and only a change does anything.
    pub fn show(&mut self, in_view: InView<'_>) {
        if self.in_view != in_view {
            self.in_view = in_view.into_owned();
            self.settle_unseen();
        }
    }

    /// Whether a view shows the pane. An agent an avatar reads aloud is followed as if on screen.
    /// A window that is minimised or behind another one still shows its panes.
    fn is_seen(&self, pane: &Pane) -> bool {
        let drawn = self.selected_workspace.as_deref() == Some(pane.workspace_id.as_str())
            && match &self.in_view {
                InView::Nothing => false,
                InView::All => true,
                InView::Mode(mode) => pane.mode == *mode,
                InView::Only(pane_id) => pane.pane_id == *pane_id,
            };
        drawn
            || self
                .agents
                .get(&pane.pane_id)
                .is_some_and(|view| view.is_followed())
    }

    /// A turn of an agent ended: the person has not seen it unless a view shows the pane.
    pub(crate) fn note_turn_ended(&mut self, pane_id: &str, reason: &TurnStopReason) {
        if self.agents.contains_key(pane_id) {
            self.mark(pane_id, needs_you::unseen_after(reason));
        }
    }

    /// The pane is told again; `before` is the state it had, none in a snapshot.
    pub(super) fn note_state_change(&mut self, pane_id: &str, before: Option<&PaneState>) {
        let Some(pane) = self.pane(pane_id) else {
            return;
        };
        let held = self.unseen.get(pane_id).copied();
        let next = needs_you::unseen_after_change(pane, before, held);
        if next != held {
            self.mark(pane_id, next);
        }
    }

    /// The panes of a snapshot are existing state: they leave no new mark, and end some.
    pub(super) fn adopt_unseen(&mut self) {
        let marked: Vec<String> = self.unseen.keys().cloned().collect();
        for pane_id in marked {
            self.note_state_change(&pane_id, None);
        }
    }

    fn mark(&mut self, pane_id: &str, unseen: Option<needs_you::Unseen>) {
        let seen = self.pane(pane_id).is_none_or(|pane| self.is_seen(pane));
        match unseen.filter(|_| !seen) {
            Some(unseen) => self.unseen.insert(pane_id.to_owned(), unseen),
            None => self.unseen.remove(pane_id),
        };
    }

    /// Drops the marks of the panes a view shows and of those that are gone.
    pub(super) fn settle_unseen(&mut self) {
        let settled: Vec<String> = self
            .unseen
            .keys()
            .filter(|pane_id| self.pane(pane_id).is_none_or(|pane| self.is_seen(pane)))
            .cloned()
            .collect();
        for pane_id in settled {
            self.unseen.remove(&pane_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::connected;

    #[test]
    fn a_view_shows_the_panes_the_window_draws_of_the_selected_workspace() {
        let mut state = connected(&[("t", "terminal"), ("a", "agent")]);
        let seen = |state: &State| ["t", "a"].map(|id| state.is_seen(state.pane(id).unwrap()));
        assert_eq!(
            seen(&state),
            [false, false],
            "nothing before the first frame"
        );
        for (in_view, expected) in [
            (InView::All, [true, true]),
            (InView::Mode(PaneMode::Terminal), [true, false]),
            (InView::Only("a".into()), [false, true]),
            (InView::Nothing, [false, false]),
        ] {
            state.show(in_view.clone());
            assert_eq!(seen(&state), expected, "{in_view:?}");
        }
        state.follow_agent("a", true);
        assert_eq!(seen(&state), [false, true], "an avatar reads it aloud");
        state.show(InView::All);
        state.selected_workspace = None;
        assert_eq!(seen(&state), [false, true], "in no workspace");
    }
}
