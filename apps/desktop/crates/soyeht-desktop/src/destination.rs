//! The places the rail leads to. On the Mac each one is a screen; the desktop client draws the
//! workspace's panes for the ones it has, and says plainly which ones it does not have yet.

use crate::assets::Icon;
use soyeht_client::InView;
use soyeht_protocol::{PaneMode, WritingSection};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Destination {
    /// Every pane of the workspace.
    #[default]
    Agents,
    Editor,
    Web,
    Tasks,
    Terminal,
    Phone,
    Texts,
    Presentations,
    Screenplays,
}

impl Destination {
    /// The rail's order.
    pub const ALL: [Self; 9] = [
        Self::Agents,
        Self::Editor,
        Self::Web,
        Self::Tasks,
        Self::Terminal,
        Self::Phone,
        Self::Texts,
        Self::Presentations,
        Self::Screenplays,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Agents => "Agents",
            Self::Editor => "Editor",
            Self::Web => "Web",
            Self::Tasks => "Tasks",
            Self::Terminal => "Terminal",
            Self::Phone => "iPhone",
            Self::Texts => "Texts",
            Self::Presentations => "Presentations",
            Self::Screenplays => "Screenplays",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Agents => Icon::Cpu,
            Self::Editor => Icon::FileText,
            Self::Web => Icon::Globe,
            Self::Tasks => Icon::ListChecks,
            Self::Terminal => Icon::Terminal,
            Self::Phone => Icon::Smartphone,
            Self::Texts => Icon::Feather,
            Self::Presentations => Icon::Copy,
            Self::Screenplays => Icon::Clapperboard,
        }
    }

    /// The section of documents this place lists, for the places that do.
    pub fn section(self) -> Option<WritingSection> {
        match self {
            Self::Texts => Some(WritingSection::Texts),
            Self::Presentations => Some(WritingSection::Presentations),
            Self::Screenplays => Some(WritingSection::Screenplays),
            _ => None,
        }
    }

    /// The place that lists the documents of a section.
    pub fn of_section(section: &WritingSection) -> Self {
        match section {
            WritingSection::Texts => Self::Texts,
            WritingSection::Presentations => Self::Presentations,
            WritingSection::Screenplays => Self::Screenplays,
        }
    }

    /// The panes this place is for: all of them, or those of one mode.
    fn panes(self) -> InView {
        match self {
            Self::Agents => InView::All,
            Self::Terminal => InView::Mode(PaneMode::Terminal),
            Self::Editor => InView::Mode(PaneMode::Editor),
            Self::Web => InView::Mode(PaneMode::Web),
            // The places that draw no panes (`is_pane_grid`) show none.
            _ => InView::Nothing,
        }
    }

    /// Whether this place shows the panes of a mode.
    pub fn shows(self, mode: &PaneMode) -> bool {
        match self.panes() {
            InView::All => true,
            InView::Mode(only) => only == *mode,
            InView::Nothing | InView::Only(_) => false,
        }
    }

    /// The panes the window draws in this place, for the state to tell what the person has seen
    /// (contract 24, section 2): none while the form that starts an agent covers the stage, and the
    /// `zoomed` pane alone while there is one.
    pub fn in_view(self, start_shown: bool, zoomed: Option<&str>) -> InView {
        if start_shown || !self.is_pane_grid() {
            return InView::Nothing;
        }
        zoomed.map_or_else(|| self.panes(), |pane_id| InView::Only(pane_id.to_owned()))
    }

    /// Whether this place draws panes at all. The three writing places list the documents of
    /// the workspace, as the Mac's sections do, and open each in a pane that the agents' place
    /// shows. The web place is one where the system has a web view to draw a page with
    /// (Linux today); elsewhere a web pane the workspace holds shows its notice in the agents'
    /// place and the place itself says so.
    pub fn is_pane_grid(self) -> bool {
        match self {
            Self::Web => soyeht_webview::supported(),
            Self::Tasks | Self::Phone | Self::Texts | Self::Presentations | Self::Screenplays => {
                false
            }
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_says_which_panes_it_draws() {
        let (agents, terminal) = (Destination::Agents, Destination::Terminal);
        assert_eq!(agents.in_view(false, None), InView::All);
        assert_eq!(
            terminal.in_view(false, None),
            InView::Mode(PaneMode::Terminal)
        );
        assert_eq!(
            agents.in_view(false, Some("p")),
            InView::Only("p".to_owned())
        );
        assert_eq!(
            Destination::Tasks.in_view(false, Some("p")),
            InView::Nothing
        );
        assert_eq!(
            agents.in_view(true, None),
            InView::Nothing,
            "a form covers them"
        );
    }

    #[test]
    fn the_rail_lists_every_place_once_in_the_mac_order() {
        assert_eq!(Destination::ALL.len(), 9);
        assert_eq!(Destination::ALL[0], Destination::default());
        assert_eq!(Destination::ALL[4], Destination::Terminal);
    }

    /// What each place draws: the panes of its kind, a list, or the one sentence that says the
    /// desktop client does not serve it. A place the client cannot serve has no button: the "+"
    /// menu has no row for its kind either (`views::top_bar`).
    #[test]
    fn a_place_the_desktop_cannot_draw_says_so_and_offers_nothing() {
        let unserved: Vec<Destination> = Destination::ALL
            .into_iter()
            .filter(|place| {
                !place.is_pane_grid()
                    && place.section().is_none()
                    && !matches!(*place, Destination::Tasks | Destination::Phone)
            })
            .collect();
        // Web is drawn where the system has a web view of its own to draw a page with.
        if soyeht_webview::supported() {
            assert!(unserved.is_empty());
            assert!(Destination::Web.is_pane_grid() && Destination::Web.shows(&PaneMode::Web));
        } else {
            assert_eq!(unserved, [Destination::Web]);
        }
        for place in &unserved {
            assert!(!place.shows(&PaneMode::Agent));
        }
        // The places that do draw panes still show their own kind.
        assert!(Destination::Editor.shows(&PaneMode::Editor));
        assert!(Destination::Terminal.is_pane_grid() && Destination::Agents.is_pane_grid());
    }

    #[test]
    fn terminal_shows_only_terminals_and_agents_shows_all() {
        assert!(Destination::Agents.shows(&PaneMode::Agent));
        assert!(Destination::Terminal.shows(&PaneMode::Terminal));
        assert!(!Destination::Terminal.shows(&PaneMode::Agent));
        assert!(!Destination::Tasks.is_pane_grid());
        assert_eq!(Destination::Texts.section(), Some(WritingSection::Texts));
        assert_eq!(
            Destination::Presentations.section(),
            Some(WritingSection::Presentations)
        );
        for section in [
            WritingSection::Texts,
            WritingSection::Presentations,
            WritingSection::Screenplays,
        ] {
            assert_eq!(
                Destination::of_section(&section).label(),
                soyeht_client::writing::rules::title(&section)
            );
        }
        for place in [
            Destination::Texts,
            Destination::Presentations,
            Destination::Screenplays,
        ] {
            assert!(!place.is_pane_grid() && !place.shows(&PaneMode::Writing));
        }
    }
}
