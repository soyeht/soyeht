use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// How long consecutive letters stay part of one `<select>` typeahead query.
const TYPEAHEAD_TIMEOUT: Duration = Duration::from_millis(800);

/// What a new view is made with.
#[derive(Debug, Clone)]
pub struct ViewOptions {
    /// Where the profile's cookies, local storage and cache live. `None` makes a private view
    /// that keeps nothing when it closes (an incognito pane).
    pub profile: Option<PathBuf>,
    /// Where a private view keeps what its page needs while it runs, in a folder of its own that
    /// the next start removes. It matters where the page cannot be kept in memory (Windows).
    pub scratch: Option<PathBuf>,
    /// The color of the page's face until it has drawn, as 0xRRGGBB.
    pub background: u32,
    /// The size the page lays out for, in logical pixels, until the pane's size is known.
    pub width: u32,
    pub height: u32,
}

/// The page's own facts, which change as it loads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageState {
    pub url: String,
    /// The main-frame address currently being loaded, while a navigation is in flight.
    pub loading_url: Option<String>,
    pub title: String,
    pub loading: bool,
    /// 0.0 to 1.0.
    pub progress: f64,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

/// One picture of the page, as the pane shows it: blue, green, red and alpha bytes, rows of
/// `stride` bytes, with no transparency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// The size of the picture in device pixels.
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub bytes: Vec<u8>,
    /// Device pixels in one logical pixel (1, or 2 on a high-density screen).
    pub scale: u32,
}

/// What a view tells the window, from the thread that serves it. Never carries pixels: the
/// window asks for the latest picture, so a window slower than the page skips pictures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewUpdate {
    /// A new picture is ready (`WebView::take_frame`).
    Frame,
    /// The page's state changed (`WebView::state`).
    State,
    /// A navigation began. `count` is the number of navigations this view has begun.
    Navigating { count: u64 },
    /// The person worked in the page itself: a page that is a window of its own takes their
    /// pointer and keys, which the program's window does not see.
    Person,
    /// The web process of the page ended unexpectedly.
    Crashed,
    /// The page's `<select>` list opened or closed (`WebView::option_menu`).
    OptionMenu,
}

/// Where a view reports. It runs on the thread of the web view and must not block.
pub type ViewSink = Arc<dyn Fn(ViewUpdate) + Send + Sync>;

/// What to load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Navigation<'a> {
    Url(&'a str),
    Back,
    Forward,
    Reload,
    ReloadIgnoringCache,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Primary,
    Middle,
    Secondary,
}

/// Modifier keys held, as the window system names them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub logo: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pointer {
    Move { x: f64, y: f64 },
    Down { x: f64, y: f64, button: Button },
    Up { x: f64, y: f64, button: Button },
}

/// A scroll in lines, where positive `dy` moves the page up (the content scrolls down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollInput {
    pub x: f64,
    pub y: f64,
    pub dx: f64,
    pub dy: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyInput {
    pub keysym: crate::Keysym,
    pub pressed: bool,
    pub modifiers: Modifiers,
}

/// A window of the system, as the integer its handle is (an `HWND` on Windows). Zero is the
/// desktop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowHandle(pub isize);

/// A rectangle of the window's client area, in logical pixels from its top left.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// One item of a page's `<select>` list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionMenuItem {
    pub label: String,
    pub enabled: bool,
    pub selected: bool,
    pub group_label: bool,
    pub group_child: bool,
}

/// A `<select>` list the page asked the window to show, at `rect` in logical pixels of the page.
#[derive(Debug, Clone, PartialEq)]
pub struct OptionMenu {
    pub id: u64,
    pub rect: Rect,
    pub items: Vec<OptionMenuItem>,
}

impl OptionMenuItem {
    pub fn selectable(&self) -> bool {
        self.enabled && !self.group_label
    }
}

impl OptionMenu {
    pub fn initial_selection(&self) -> Option<usize> {
        self.items
            .iter()
            .position(|item| item.selectable() && item.selected)
            .or_else(|| self.edge_selectable(false))
    }

    pub fn edge_selectable(&self, last: bool) -> Option<usize> {
        if last {
            self.items.iter().rposition(OptionMenuItem::selectable)
        } else {
            self.items.iter().position(OptionMenuItem::selectable)
        }
    }

    pub fn next_selectable(&self, current: Option<usize>, step: isize) -> Option<usize> {
        let len = self.items.len();
        if len == 0 {
            return None;
        }
        let mut index = match current {
            Some(index) => index,
            None => return self.edge_selectable(step < 0),
        };
        for _ in 0..len {
            index = if step >= 0 {
                (index + 1) % len
            } else {
                (index + len - 1) % len
            };
            if self.items[index].selectable() {
                return Some(index);
            }
        }
        None
    }

    /// Next selectable item whose trimmed label starts with `prefix` (case-insensitive),
    /// wrapping around the list. Starts at `start` when `include_start`, else the item after it.
    pub fn find_by_prefix(
        &self,
        prefix: &str,
        start: Option<usize>,
        include_start: bool,
    ) -> Option<usize> {
        let len = self.items.len();
        if len == 0 || prefix.is_empty() {
            return None;
        }
        let first = match start {
            Some(index) if include_start => index % len,
            Some(index) => (index + 1) % len,
            None => 0,
        };
        for offset in 0..len {
            let index = (first + offset) % len;
            let item = &self.items[index];
            if item.selectable() && item.label.trim_start().to_lowercase().starts_with(prefix) {
                return Some(index);
            }
        }
        None
    }
}

/// Incremental prefix search inside an open `<select>` list, matching browser behaviour.
#[derive(Debug, Default)]
pub struct OptionTypeahead {
    query: String,
    last_at: Option<Instant>,
}

impl OptionTypeahead {
    pub fn clear(&mut self) {
        self.query.clear();
        self.last_at = None;
    }

    pub fn is_empty(&self) -> bool {
        self.query.is_empty()
    }

    /// Appends `ch` typed at `now` and returns the next matching option index, if any.
    pub fn push(
        &mut self,
        ch: char,
        now: Instant,
        menu: &OptionMenu,
        current: Option<usize>,
    ) -> Option<usize> {
        if self
            .last_at
            .is_some_and(|at| now.saturating_duration_since(at) > TYPEAHEAD_TIMEOUT)
        {
            self.query.clear();
        }
        if ch.is_control() || (self.query.is_empty() && ch.is_whitespace()) {
            return None;
        }
        self.last_at = Some(now);
        for lower in ch.to_lowercase() {
            self.query.push(lower);
        }
        let single = self.query.chars().count() == 1;
        if let Some(found) = menu.find_by_prefix(&self.query, current, !single) {
            return Some(found);
        }
        // Pressing the same letter repeatedly cycles through options beginning with it.
        let mut chars = self.query.chars();
        if let Some(first) = chars.next()
            && chars.all(|c| c == first)
        {
            let one = first.to_string();
            return menu.find_by_prefix(&one, current, false);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str, enabled: bool, selected: bool, group_label: bool) -> OptionMenuItem {
        OptionMenuItem {
            label: label.into(),
            enabled,
            selected,
            group_label,
            group_child: false,
        }
    }

    #[test]
    fn web_option_menu_navigation_skips_disabled_and_group_labels() {
        let menu = OptionMenu {
            id: 1,
            rect: Rect::default(),
            items: vec![
                item("Group", true, false, true),
                item("First", true, false, false),
                item("Disabled", false, false, false),
                item("Selected", true, true, false),
            ],
        };
        assert_eq!(menu.initial_selection(), Some(3));
        assert_eq!(menu.next_selectable(Some(3), 1), Some(1));
        assert_eq!(menu.next_selectable(Some(1), 1), Some(3));
        assert_eq!(menu.next_selectable(Some(1), -1), Some(3));
        assert_eq!(menu.edge_selectable(false), Some(1));
        assert_eq!(menu.edge_selectable(true), Some(3));
    }

    #[test]
    fn web_option_menu_prefix_search_wraps_and_skips_non_selectable() {
        let menu = OptionMenu {
            id: 1,
            rect: Rect::default(),
            items: vec![
                item("Apple", true, false, true),
                item("Apricot", true, false, false),
                item("Avocado", false, false, false),
                item("  Banana", true, false, false),
                item("Blueberry", true, false, false),
            ],
        };
        assert_eq!(menu.find_by_prefix("a", None, true), Some(1));
        assert_eq!(menu.find_by_prefix("b", Some(1), false), Some(3));
        assert_eq!(menu.find_by_prefix("b", Some(3), false), Some(4));
        assert_eq!(menu.find_by_prefix("bl", Some(3), true), Some(4));
        assert_eq!(menu.find_by_prefix("bl", Some(4), true), Some(4));
        assert_eq!(menu.find_by_prefix("a", Some(4), false), Some(1));
        assert_eq!(menu.find_by_prefix("z", Some(1), false), None);
    }

    #[test]
    fn web_option_menu_typeahead_matches_prefix_and_cycles_repeated_letters() {
        let menu = OptionMenu {
            id: 1,
            rect: Rect::default(),
            items: vec![
                item("Apple", true, false, false),
                item("Apricot", true, false, false),
                item("Banana", true, false, false),
                item("Blueberry", true, false, false),
            ],
        };
        let mut search = OptionTypeahead::default();
        let t0 = Instant::now();
        // First 'a' from Apple moves to next 'a' option (Apricot).
        assert_eq!(search.push('a', t0, &menu, Some(0)), Some(1));
        // Repeated 'a' quickly cycles back to Apple.
        let t1 = t0 + Duration::from_millis(100);
        assert_eq!(search.push('a', t1, &menu, Some(1)), Some(0));
        // After the timeout, typing "bl" moves to Banana then Blueberry.
        let t2 = t1 + TYPEAHEAD_TIMEOUT + Duration::from_millis(50);
        assert_eq!(search.push('b', t2, &menu, Some(0)), Some(2));
        assert_eq!(
            search.push('l', t2 + Duration::from_millis(100), &menu, Some(2)),
            Some(3)
        );
        assert_eq!(
            search.push('u', t2 + Duration::from_millis(200), &menu, Some(3)),
            Some(3)
        );
        // Pressing Space after the timeout expires the query without poisoning the next letter.
        let t3 = t2 + Duration::from_millis(200) + TYPEAHEAD_TIMEOUT + Duration::from_millis(50);
        assert_eq!(search.push(' ', t3, &menu, Some(3)), None);
        assert!(search.is_empty());
        assert_eq!(
            search.push('b', t3 + Duration::from_millis(100), &menu, Some(0)),
            Some(2)
        );
    }
}

/// Where a page that is a window of the system's own sits over the window of the program, and
/// whether it shows. `page` is the pane's whole area, which the page lays out for; `clip` is the
/// part of it that is on screen (a pane scrolled half out of its stage shows half), so the page
/// never draws outside what the program shows of it. `scale` is the device pixels in one logical
/// pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub window: WindowHandle,
    pub page: Rect,
    pub clip: Rect,
    pub scale: f64,
    pub visible: bool,
}
