//! The zoom of a window's panes (`contracts/vectors/pane-zoom.json`, ADR 0184; the Mac's is
//! `PaneZoom`): while it is on, the pane that has the focus is drawn alone at the size of the
//! stage, and the others keep running undrawn. It follows the focus, and ends when nothing has
//! the focus, when a pane is opened, when the workspace changes and on Escape unless the keyboard
//! needs Escape.

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PaneZoom {
    zoomed: bool,
}

impl PaneZoom {
    pub fn is_zoomed(&self) -> bool {
        self.zoomed
    }

    /// The zoom key: turns it on for the focused pane, or off. Nothing is zoomed without a pane.
    pub fn toggle(&mut self, focused: Option<&str>) {
        self.zoomed = !self.zoomed && focused.is_some();
    }

    /// Escape ends the zoom unless a terminal, a text field or a page has the keyboard and needs
    /// it. Returns whether the key ended the zoom, so that it goes no further.
    pub fn escape(&mut self, keyboard_owns_it: bool) -> bool {
        if !self.zoomed || keyboard_owns_it {
            return false;
        }
        self.zoomed = false;
        true
    }

    /// The focus moved. The zoom follows it, and ends when there is none.
    pub fn focus_changed(&mut self, focused: Option<&str>) {
        if focused.is_none() {
            self.zoomed = false;
        }
    }

    /// A pane was opened, or the workspace or the place changed.
    pub fn leave(&mut self) {
        self.zoomed = false;
    }

    /// The pane drawn alone, if any.
    pub fn shown<'a>(&self, focused: Option<&'a str>) -> Option<&'a str> {
        focused.filter(|_| self.zoomed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cases, text};

    #[test]
    fn the_zoom_follows_the_rules_the_mac_follows() {
        for sequence in cases("pane-zoom", "sequences") {
            let mut zoom = PaneZoom::default();
            let mut focused = sequence["focused"].as_str().map(str::to_owned);
            for step in sequence["steps"].as_array().unwrap() {
                match text(&step["do"]) {
                    "toggle" => zoom.toggle(focused.as_deref()),
                    "escape" => {
                        zoom.escape(step["owned"].as_bool().unwrap_or(false));
                    }
                    "focus" => {
                        focused = step["pane"].as_str().map(str::to_owned);
                        zoom.focus_changed(focused.as_deref());
                    }
                    "leave" => zoom.leave(),
                    other => panic!("the vector has a step this test does not know: {other}"),
                }
                assert_eq!(
                    zoom.shown(focused.as_deref()),
                    step["shown"].as_str(),
                    "{}: {}",
                    text(&sequence["name"]),
                    text(&step["do"])
                );
            }
        }
    }

    #[test]
    fn escape_says_whether_it_ended_the_zoom() {
        let mut zoom = PaneZoom::default();
        assert!(!zoom.escape(false), "nothing to leave");
        zoom.toggle(Some("a"));
        assert!(!zoom.escape(true), "a terminal keeps its Escape");
        assert!(zoom.is_zoomed());
        assert!(zoom.escape(false));
        assert!(!zoom.is_zoomed());
    }
}
