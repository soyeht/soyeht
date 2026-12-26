//! Which popup menu is open. Only one is open at a time; the rules (a second click on the
//! button closes it, a click elsewhere closes it, Escape closes it, a harness picker's "More
//! harnesses" entry and the "+" menu's terminal harnesses start collapsed) are plain state, so
//! they are unit tests and not window behaviour.

use soyeht_client::new_terminal::Listed;
use std::time::{Duration, Instant};

/// A popup menu: the control that opens it and what it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Menu {
    /// "+" in the top bar: what to open in the workspace.
    NewPane,
    /// The machine button of the top bar: the machines and their workspaces.
    Machines,
    /// The tray in the top bar: the needs-you picker (contract 24).
    Inbox,
    /// "+N" in the top bar: the workspaces that did not fit.
    Overflow,
    /// The harness chip of an agent pane's composer.
    Harness(String),
    /// The send button of an agent pane's composer, right-clicked: race its prompt.
    Race(String),
    /// A model, effort or permission chip: the pane and the option.
    Config { pane_id: String, config_id: String },
    /// The permission mode chip of an agent pane's header: the pane and the option.
    PaneMode { pane_id: String, config_id: String },
    /// The loop button of an agent pane's header: the pane.
    Loop(String),
    /// The "..." button of a pane's header: the pane.
    More(String),
    /// The context menu of a terminal pane: the pane.
    Terminal(String),
    /// A `<select>` list of a web pane: the pane.
    WebOption(String),
    /// The folder chip of the "Start with an agent" form: the folders to start in.
    StartFolder,
    /// The agent chip of the "Start with an agent" form.
    StartAgent,
    /// The settings entry at the bottom of the rail: Preferences.
    Settings,
    /// The keep-awake button of the top bar: its switch and the battery floor.
    KeepAwake,
    /// A button of the toolbar over the selected part of a text that opens a menu of formats:
    /// the pane and the button.
    Format {
        pane_id: String,
        action: &'static str,
    },
    /// A header button the desktop client does not serve yet: the pane and the button.
    Notice {
        pane_id: String,
        button: &'static str,
    },
}

/// Whether `menu` is the list that opened `panel`, so both stand under the same "..." button.
fn opened_from(panel: &Menu, menu: &Menu) -> bool {
    matches!((panel, menu), (Menu::Loop(panel), Menu::More(list)) if panel == list)
}

/// A click that closes a menu from outside lands before the click on its button. Within this
/// time the button's click is the same click and must not open the menu again.
pub(crate) const SAME_CLICK: Duration = Duration::from_millis(350);

/// The folded entries of the open menu that the person opened.
#[derive(Debug, Default)]
struct Expanded {
    /// The "More agents" entry of the open harness picker.
    more_harnesses: bool,
    /// The harnesses a new terminal can run, in the "+" menu, as listed when the person opened
    /// the list; `None` while it is folded, when a terminal is a plain shell.
    terminal_harnesses: Option<Vec<Listed>>,
}

#[derive(Debug, Default)]
pub struct OpenMenu {
    open: Option<Menu>,
    expanded: Expanded,
    /// The button of the open menu that waits for its second press.
    armed: Option<String>,
    /// What a click elsewhere closed, and when.
    dismissed: Option<(Menu, Instant)>,
}

impl OpenMenu {
    pub fn is_open(&self, menu: &Menu) -> bool {
        self.open.as_ref() == Some(menu)
    }

    /// Whether any menu is open.
    pub fn any_open(&self) -> bool {
        self.open.is_some()
    }

    /// The open menu, if any.
    pub fn current(&self) -> Option<&Menu> {
        self.open.as_ref()
    }

    /// The pane the open menu belongs to, if any.
    pub fn pane_id(&self) -> Option<&str> {
        match self.open.as_ref()? {
            Menu::Harness(id)
            | Menu::Race(id)
            | Menu::Config { pane_id: id, .. }
            | Menu::PaneMode { pane_id: id, .. }
            | Menu::Loop(id)
            | Menu::More(id)
            | Menu::Terminal(id)
            | Menu::WebOption(id)
            | Menu::Format { pane_id: id, .. }
            | Menu::Notice { pane_id: id, .. } => Some(id),
            Menu::NewPane
            | Menu::Machines
            | Menu::Inbox
            | Menu::Overflow
            | Menu::StartFolder
            | Menu::StartAgent
            | Menu::Settings
            | Menu::KeepAwake => None,
        }
    }

    /// Whether "More agents" is expanded in the open menu.
    pub fn more_harnesses(&self) -> bool {
        self.open.is_some() && self.expanded.more_harnesses
    }

    /// What the open menu listed for a new terminal when the person opened that list; `None`
    /// while it is folded.
    pub fn terminal_harnesses(&self) -> Option<&[Listed]> {
        self.open.as_ref()?;
        self.expanded.terminal_harnesses.as_deref()
    }

    /// The press on the control of `menu` at `now`: opens it, or closes it when it is the open
    /// one. A press that is the second half of the click that dismissed it changes nothing.
    /// Returns whether anything changed.
    pub fn toggle(&mut self, menu: Menu, now: Instant) -> bool {
        if let Some((closed, at)) = self.dismissed.take()
            && (closed == menu || opened_from(&closed, &menu))
            && now.saturating_duration_since(at) < SAME_CLICK
        {
            return false;
        }
        self.start_over();
        self.open = if self.is_open(&menu) {
            None
        } else {
            Some(menu)
        };
        true
    }

    /// Opens `menu`, replacing any currently open menu.
    pub fn open(&mut self, menu: Menu) {
        self.start_over();
        self.dismissed = None;
        self.open = Some(menu);
    }

    /// Closes the open menu. Returns whether one was open.
    pub fn close(&mut self) -> bool {
        self.start_over();
        self.open.take().is_some()
    }

    /// A click outside the open menu closed it at `now`.
    pub fn dismiss(&mut self, now: Instant) -> bool {
        self.start_over();
        match self.open.take() {
            Some(menu) => {
                self.dismissed = Some((menu, now));
                true
            }
            None => false,
        }
    }

    /// What was open inside a menu, or armed there, goes with it.
    fn start_over(&mut self) {
        self.expanded = Expanded::default();
        self.armed = None;
    }

    /// The press on a button that asks for a second one, named by `key`: true at the second. The
    /// press of another such button, and the menu closing, begin again.
    pub fn confirm(&mut self, key: &str) -> bool {
        let confirmed = self.is_armed(key);
        self.armed = (!confirmed).then(|| key.to_owned());
        confirmed
    }

    /// Whether the button `key` had its first press and waits for the second.
    pub fn is_armed(&self, key: &str) -> bool {
        self.armed.as_deref() == Some(key)
    }

    /// Expands or collapses "More agents" in the open menu.
    pub fn toggle_more_harnesses(&mut self) {
        if self.open.is_some() {
            self.expanded.more_harnesses = !self.expanded.more_harnesses;
        }
    }

    /// Lists the harnesses a new terminal can run, `listed` now, or folds the list.
    pub fn toggle_terminal_harnesses(&mut self, listed: Vec<Listed>) {
        if self.open.is_some() {
            let folded = self.expanded.terminal_harnesses.is_none();
            self.expanded.terminal_harnesses = folded.then_some(listed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn harness() -> Menu {
        Menu::Harness("p1".into())
    }

    #[test]
    fn a_second_press_on_the_button_closes_the_menu() {
        let now = Instant::now();
        let mut menus = OpenMenu::default();
        assert!(!menus.any_open());
        assert!(menus.toggle(Menu::NewPane, now));
        assert!(menus.is_open(&Menu::NewPane) && menus.any_open());
        assert!(menus.toggle(Menu::NewPane, now));
        assert!(!menus.open.is_some() && !menus.any_open());
    }

    #[test]
    fn opening_another_menu_replaces_the_open_one() {
        let now = Instant::now();
        let mut menus = OpenMenu::default();
        menus.toggle(Menu::NewPane, now);
        menus.toggle(Menu::Settings, now);
        assert!(menus.is_open(&Menu::Settings) && !menus.is_open(&Menu::NewPane));
    }

    #[test]
    fn the_press_that_follows_a_dismissing_click_does_not_reopen_the_menu() {
        let start = Instant::now();
        let mut menus = OpenMenu::default();
        menus.toggle(Menu::NewPane, start);
        assert!(menus.dismiss(start));
        assert!(!menus.toggle(Menu::NewPane, start + Duration::from_millis(50)));
        assert!(!menus.open.is_some());
        // The next press is a fresh one.
        assert!(menus.toggle(Menu::NewPane, start + Duration::from_millis(60)));
        assert!(menus.open.is_some());
    }

    #[test]
    fn a_late_press_or_another_button_opens_normally_after_a_dismissal() {
        let start = Instant::now();
        let mut menus = OpenMenu::default();
        menus.toggle(Menu::NewPane, start);
        menus.dismiss(start);
        assert!(menus.toggle(Menu::NewPane, start + SAME_CLICK * 2));
        assert!(menus.is_open(&Menu::NewPane));
        menus.dismiss(start + SAME_CLICK * 2);
        assert!(menus.toggle(Menu::Settings, start + SAME_CLICK * 2));
        assert!(menus.is_open(&Menu::Settings));
    }

    #[test]
    fn closing_says_whether_a_menu_was_open() {
        let mut menus = OpenMenu::default();
        assert!(!menus.close());
        menus.toggle(harness(), Instant::now());
        assert!(menus.close());
        assert!(!menus.open.is_some());
        assert!(!menus.close());
    }

    #[test]
    fn more_harnesses_starts_collapsed_and_only_belongs_to_the_open_menu() {
        let now = Instant::now();
        let mut menus = OpenMenu::default();
        menus.toggle_more_harnesses();
        assert!(!menus.more_harnesses(), "nothing is open to expand");
        menus.toggle(harness(), now);
        assert!(!menus.more_harnesses());
        menus.toggle_more_harnesses();
        assert!(menus.more_harnesses());
        menus.toggle_more_harnesses();
        assert!(!menus.more_harnesses());
    }

    #[test]
    fn a_terminal_is_a_plain_shell_until_its_harnesses_are_listed_and_again_once_closed() {
        let now = Instant::now();
        let mut menus = OpenMenu::default();
        let listed = vec![Listed {
            id: "registry.some".to_owned(),
            name: "Some".to_owned(),
        }];
        menus.toggle_terminal_harnesses(listed.clone());
        assert_eq!(
            menus.terminal_harnesses(),
            None,
            "nothing is open to expand"
        );
        menus.toggle(Menu::NewPane, now);
        assert_eq!(menus.terminal_harnesses(), None);
        menus.toggle_terminal_harnesses(listed.clone());
        assert_eq!(menus.terminal_harnesses(), Some(&listed[..]));
        assert!(!menus.more_harnesses());
        menus.close();
        menus.toggle(Menu::NewPane, now);
        assert_eq!(menus.terminal_harnesses(), None);
    }

    #[test]
    fn closing_or_changing_the_menu_collapses_more_harnesses_again() {
        let now = Instant::now();
        let mut menus = OpenMenu::default();
        menus.toggle(harness(), now);
        menus.toggle_more_harnesses();
        menus.close();
        menus.toggle(harness(), now + SAME_CLICK * 2);
        assert!(!menus.more_harnesses());

        menus.toggle_more_harnesses();
        menus.toggle(Menu::NewPane, now);
        assert!(!menus.more_harnesses());

        menus.toggle_more_harnesses();
        menus.dismiss(now);
        menus.toggle(Menu::NewPane, now + SAME_CLICK * 2);
        assert!(!menus.more_harnesses());
    }

    #[test]
    fn a_button_that_asks_twice_is_confirmed_by_its_second_press_in_the_same_menu() {
        let now = Instant::now();
        let mut menus = OpenMenu::default();
        menus.toggle(Menu::Machines, now);
        assert!(!menus.confirm("a") && menus.is_armed("a"));
        assert!(!menus.confirm("b") && !menus.is_armed("a"), "another one");
        assert!(menus.confirm("b") && !menus.is_armed("b"));
        assert!(!menus.confirm("a"));
        menus.dismiss(now);
        assert!(!menus.is_armed("a"), "the menu closed");
    }

    #[test]
    fn clicking_more_while_the_loop_panel_is_open_leaves_both_closed() {
        let start = Instant::now();
        let mut menus = OpenMenu::default();
        menus.toggle(Menu::Loop("p1".into()), start);
        assert!(menus.dismiss(start));
        assert!(!menus.toggle(Menu::More("p1".into()), start + Duration::from_millis(50)));
        assert!(!menus.any_open());
        assert!(menus.toggle(Menu::More("p2".into()), start + Duration::from_millis(60)));
        assert!(menus.is_open(&Menu::More("p2".into())));
    }
}
