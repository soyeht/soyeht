//! The project panel's tree as a value (`EditorProjectTree` on the Mac; its key rules are in
//! `contracts/vectors/editor.json`, which both clients pass): the folders the engine has listed,
//! which of them are open, and the selected entry. It holds no I/O.

use soyeht_protocol::{ProjectEntryKind, ProjectTreeListResult, limits::PROJECT_TREE_WATCHES};
use std::{
    cell::OnceCell,
    collections::{BTreeSet, HashMap, HashSet},
};

/// The empty path names the workspace root.
pub const ROOT: &str = "";
pub const TRUNCATED_MESSAGE: &str = "Only the first entries are shown.";

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub name: String,
    pub path: String,
    pub is_directory: bool,
    pub ignored: bool,
}

/// An entry as the panel draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub node: Node,
    pub depth: usize,
    pub expanded: bool,
}

/// A row as the panel draws it: an entry, or a trailing note that a folder was cut.
#[derive(Debug, Clone, PartialEq)]
pub enum DisplayRow {
    Entry(Row),
    Truncated { directory: String, depth: usize },
}

/// Keys the tree answers the way Zed's project panel does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    First,
    Last,
}

#[derive(Debug, Clone)]
pub struct ProjectTree {
    children: HashMap<String, Vec<Node>>,
    expanded: BTreeSet<String>,
    /// When each open non-root folder was last opened; larger is more recent.
    opened: HashMap<String, u64>,
    next_open: u64,
    truncated: BTreeSet<String>,
    pub selection: Option<String>,
    show_ignored: bool,
    /// The rows as last drawn, empty once what they are made of changed.
    rows: OnceCell<Vec<Row>>,
    display_rows: OnceCell<Vec<DisplayRow>>,
}

impl Default for ProjectTree {
    fn default() -> Self {
        Self {
            children: HashMap::new(),
            expanded: BTreeSet::from([ROOT.to_owned()]),
            opened: HashMap::new(),
            next_open: 0,
            truncated: BTreeSet::new(),
            selection: None,
            show_ignored: false,
            rows: OnceCell::new(),
            display_rows: OnceCell::new(),
        }
    }
}

pub fn parent_of(path: &str) -> &str {
    path.rsplit_once('/').map_or(ROOT, |(parent, _)| parent)
}

impl ProjectTree {
    pub fn show_ignored(&self) -> bool {
        self.show_ignored
    }

    fn invalidate_rows(&mut self) {
        self.rows.take();
        self.display_rows.take();
    }

    /// The rows in display order, with a trailing marker after each truncated folder.
    pub fn display_rows(&self) -> &[DisplayRow] {
        self.display_rows.get_or_init(|| {
            let mut rows = Vec::new();
            self.visit(ROOT, 0, &mut rows);
            rows
        })
    }

    /// The entry rows in display order: each open, listed folder's entries follow it, one level
    /// deeper.
    pub fn rows(&self) -> &[Row] {
        self.rows.get_or_init(|| {
            self.display_rows()
                .iter()
                .filter_map(|row| match row {
                    DisplayRow::Entry(row) => Some(row.clone()),
                    DisplayRow::Truncated { .. } => None,
                })
                .collect()
        })
    }

    fn visit(&self, directory: &str, depth: usize, rows: &mut Vec<DisplayRow>) {
        for node in self.children.get(directory).into_iter().flatten() {
            let open = node.is_directory && self.expanded.contains(&node.path);
            rows.push(DisplayRow::Entry(Row {
                node: node.clone(),
                depth,
                expanded: open,
            }));
            if open {
                self.visit(&node.path, depth + 1, rows);
            }
        }
        if self.truncated.contains(directory) {
            rows.push(DisplayRow::Truncated {
                directory: directory.to_owned(),
                depth,
            });
        }
    }

    /// A folder is reachable when it is the root or every folder above it is open.
    fn is_reachable(&self, directory: &str) -> bool {
        let mut current = directory;
        while current != ROOT {
            if !self.expanded.contains(current) {
                return false;
            }
            current = parent_of(current);
        }
        true
    }

    /// Whether the listing of `directory` is of use: it is the root or a folder that is open on
    /// screen.
    pub fn wants(&self, directory: &str) -> bool {
        directory == ROOT || (self.expanded.contains(directory) && self.is_reachable(directory))
    }

    fn reachable_listed(&self) -> impl Iterator<Item = &String> {
        self.expanded.iter().filter(|directory| {
            self.children.contains_key(*directory) && self.is_reachable(directory)
        })
    }

    /// Whether more open folders are on screen than the engine watches at once.
    pub fn watches_capped(&self) -> bool {
        self.reachable_listed().count() > PROJECT_TREE_WATCHES
    }

    /// Folders whose listing is on screen, capped to the engine's watch limit: the root, then the
    /// folders opened last.
    pub fn watched_directories(&self) -> Vec<String> {
        let mut listed: Vec<&String> = self.reachable_listed().collect();
        if listed.len() > PROJECT_TREE_WATCHES {
            listed.sort_by(|a, b| {
                let root_a = a.as_str() == ROOT;
                let root_b = b.as_str() == ROOT;
                let order_a = self.opened.get(*a).copied().unwrap_or(0);
                let order_b = self.opened.get(*b).copied().unwrap_or(0);
                root_b
                    .cmp(&root_a)
                    .then_with(|| order_b.cmp(&order_a))
                    .then_with(|| a.cmp(b))
            });
            listed.truncate(PROJECT_TREE_WATCHES);
            listed.sort();
        }
        listed.into_iter().cloned().collect()
    }

    /// Folders on screen that `watched_directories` leaves out.
    pub(super) fn unwatched_directories(&self) -> HashSet<String> {
        let watched = self.watched_directories();
        self.reachable_listed()
            .filter(|directory| !watched.contains(directory))
            .cloned()
            .collect()
    }

    /// Open folders on screen that still need a listing; a nested folder waits until its parent's
    /// listing shows it.
    pub fn directories_to_load(&self) -> Vec<String> {
        self.expanded
            .iter()
            .filter(|directory| {
                !self.children.contains_key(*directory)
                    && self.is_reachable(directory)
                    && (directory.as_str() == ROOT
                        || self
                            .node_at(directory)
                            .is_some_and(|node| node.is_directory))
            })
            .cloned()
            .collect()
    }

    pub fn node_at(&self, path: &str) -> Option<&Node> {
        self.children
            .get(parent_of(path))?
            .iter()
            .find(|node| node.path == path)
    }

    /// Stores one folder listing. Entries that disappeared take their open descendants and the
    /// selection with them.
    pub fn apply(&mut self, listing: &ProjectTreeListResult) {
        let nodes: Vec<Node> = listing
            .entries
            .iter()
            .map(|entry| Node {
                name: entry.name.clone(),
                path: entry.path.clone(),
                is_directory: entry.kind == ProjectEntryKind::Directory,
                ignored: entry.ignored,
            })
            .collect();
        let gone: Vec<String> = match self.children.get(&listing.path) {
            Some(previous) => {
                let present: HashMap<&str, bool> = nodes
                    .iter()
                    .map(|node| (node.path.as_str(), node.is_directory))
                    .collect();
                previous
                    .iter()
                    .filter(|old| {
                        !present
                            .get(old.path.as_str())
                            .is_some_and(|&is_directory| !old.is_directory || is_directory)
                    })
                    .map(|old| old.path.clone())
                    .collect()
            }
            None => Vec::new(),
        };
        for path in gone {
            self.forget(&path);
        }
        self.children.insert(listing.path.clone(), nodes);
        if listing.truncated {
            self.truncated.insert(listing.path.clone());
        } else {
            self.truncated.remove(&listing.path);
        }
        self.invalidate_rows();
    }

    fn open(&mut self, directory: &str) -> bool {
        if !self.expanded.insert(directory.to_owned()) {
            return false;
        }
        if directory != ROOT {
            self.next_open += 1;
            self.opened.insert(directory.to_owned(), self.next_open);
        }
        true
    }

    /// Opens a folder and says whether it still has to be listed.
    pub fn expand(&mut self, directory: &str) -> bool {
        if self.open(directory) {
            self.invalidate_rows();
        }
        !self.children.contains_key(directory)
    }

    /// Closes a folder. Nested folders stay open for when it opens again, but their listings go:
    /// nothing watches a hidden folder, so they would be stale.
    pub fn collapse(&mut self, directory: &str) {
        if directory == ROOT {
            return;
        }
        self.expanded.remove(directory);
        self.opened.remove(directory);
        let prefix = format!("{directory}/");
        self.children
            .retain(|path, _| path != directory && !path.starts_with(&prefix));
        self.truncated
            .retain(|path| path != directory && !path.starts_with(&prefix));
        self.invalidate_rows();
    }

    /// Opens a closed folder (and says whether it needs a listing), closes an open one.
    pub fn toggle(&mut self, directory: &str) -> bool {
        if directory != ROOT && self.expanded.contains(directory) {
            self.collapse(directory);
            return false;
        }
        self.expand(directory)
    }

    /// Switching ignored files forgets every listing; the open folders are listed again.
    pub fn set_show_ignored(&mut self, show: bool) {
        if show != self.show_ignored {
            self.show_ignored = show;
            self.forget_listings();
        }
    }

    /// Forgets every listing, as after a new connection: the open folders are listed again.
    pub fn forget_listings(&mut self) {
        self.children.clear();
        self.truncated.clear();
        self.invalidate_rows();
    }

    /// Opens every folder above `path` and selects it.
    pub fn reveal(&mut self, path: &str) {
        let mut ancestors = Vec::new();
        let mut directory = parent_of(path);
        while directory != ROOT {
            ancestors.push(directory);
            directory = parent_of(directory);
        }
        let mut changed = false;
        for directory in ancestors.into_iter().rev() {
            changed |= self.open(directory);
        }
        if changed {
            self.invalidate_rows();
        }
        self.selection = Some(path.to_owned());
    }

    /// Moves the selection or opens and closes folders. Returns a folder that must be listed
    /// before the move can show its entries.
    pub fn handle(&mut self, key: Key) -> Option<String> {
        let rows = self.rows();
        if rows.is_empty() {
            return None;
        }
        let index = self
            .selection
            .as_ref()
            .and_then(|path| rows.iter().position(|row| &row.node.path == path));
        match key {
            Key::First => {
                self.selection = rows.first().map(|row| row.node.path.clone());
            }
            Key::Last => {
                self.selection = rows.last().map(|row| row.node.path.clone());
            }
            Key::Up => {
                let at = index.unwrap_or(rows.len()).saturating_sub(1);
                self.selection = rows.get(at).map(|row| row.node.path.clone());
            }
            Key::Down => {
                let at = index.map_or(0, |at| (at + 1).min(rows.len() - 1));
                self.selection = rows.get(at).map(|row| row.node.path.clone());
            }
            Key::Right => {
                let row = rows.get(index?)?;
                if !row.node.is_directory {
                    return None;
                }
                if !row.expanded {
                    let path = row.node.path.clone();
                    return self.expand(&path).then_some(path);
                }
                if let Some(next) = rows.get(index? + 1).filter(|next| next.depth > row.depth) {
                    self.selection = Some(next.node.path.clone());
                }
            }
            Key::Left => {
                let row = rows.get(index?)?;
                if row.expanded {
                    let path = row.node.path.clone();
                    self.collapse(&path);
                } else {
                    let parent = parent_of(&row.node.path);
                    if parent != ROOT {
                        self.selection = Some(parent.to_owned());
                    }
                }
            }
        }
        None
    }

    fn forget(&mut self, path: &str) {
        let prefix = format!("{path}/");
        self.expanded
            .retain(|open| open != path && !open.starts_with(&prefix));
        self.opened
            .retain(|open, _| open != path && !open.starts_with(&prefix));
        self.children
            .retain(|listed, _| listed != path && !listed.starts_with(&prefix));
        self.truncated
            .retain(|listed| listed != path && !listed.starts_with(&prefix));
        if self
            .selection
            .as_ref()
            .is_some_and(|selected| selected == path || selected.starts_with(&prefix))
        {
            self.selection = None;
        }
        self.invalidate_rows();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{listing, vector};
    use serde_json::Value;

    fn paths(tree: &ProjectTree) -> Vec<String> {
        tree.rows()
            .iter()
            .map(|row| row.node.path.clone())
            .collect()
    }

    fn loaded() -> ProjectTree {
        let mut tree = ProjectTree::default();
        tree.apply(&listing("", &[("src", true), ("README.md", false)]));
        tree.expand("src");
        tree.apply(&listing("src", &[("ui", true), ("lib.rs", false)]));
        tree
    }

    #[test]
    fn the_tree_lists_only_open_folders_and_asks_for_missing_listings() {
        let mut tree = ProjectTree::default();
        assert_eq!(tree.directories_to_load(), [ROOT]);
        tree = loaded();
        assert_eq!(paths(&tree), ["src", "src/ui", "src/lib.rs", "README.md"]);
        assert_eq!(
            tree.rows().iter().map(|row| row.depth).collect::<Vec<_>>(),
            [0, 1, 1, 0]
        );
        assert!(tree.directories_to_load().is_empty());
        assert_eq!(tree.watched_directories(), [ROOT, "src"]);

        assert!(tree.toggle("src/ui"));
        assert_eq!(tree.directories_to_load(), ["src/ui"]);
        tree.apply(&listing("src/ui", &[("view.rs", false)]));
        assert_eq!(
            paths(&tree),
            ["src", "src/ui", "src/ui/view.rs", "src/lib.rs", "README.md"]
        );

        tree.collapse("src");
        assert_eq!(paths(&tree), ["src", "README.md"]);
        // A closed folder is no longer watched, so opening it lists it again and restores the
        // nested folder that was open.
        assert_eq!(tree.watched_directories(), [ROOT]);
        assert!(tree.expand("src"));
        tree.apply(&listing("src", &[("ui", true), ("lib.rs", false)]));
        assert_eq!(tree.directories_to_load(), ["src/ui"]);
        tree.collapse(ROOT);
        assert!(!tree.rows().is_empty());
    }

    #[test]
    fn a_new_listing_drops_vanished_entries_with_their_state() {
        let mut tree = loaded();
        tree.expand("src/ui");
        tree.apply(&listing("src/ui", &[("view.rs", false)]));
        tree.selection = Some("src/ui/view.rs".into());
        tree.apply(&listing("src", &[("lib.rs", false), ("main.rs", false)]));
        assert_eq!(
            paths(&tree),
            ["src", "src/lib.rs", "src/main.rs", "README.md"]
        );
        assert_eq!(tree.selection, None);
        assert_eq!(tree.directories_to_load(), Vec::<String>::new());
        assert!(!tree.watched_directories().contains(&"src/ui".to_owned()));
    }

    #[test]
    fn a_folder_replaced_by_a_file_is_forgotten() {
        let mut tree = loaded();
        tree.selection = Some("src/lib.rs".into());
        tree.apply(&listing("", &[("src", false), ("README.md", false)]));
        assert_eq!(paths(&tree), ["src", "README.md"]);
        assert_eq!(tree.selection, None);
        assert_eq!(tree.watched_directories(), [ROOT]);
    }

    #[test]
    fn revealing_a_file_opens_every_folder_above_it_and_selects_it() {
        let mut tree = ProjectTree::default();
        tree.apply(&listing("", &[("src", true)]));
        tree.reveal("src/ui/view.rs");
        assert_eq!(tree.selection.as_deref(), Some("src/ui/view.rs"));
        assert_eq!(tree.directories_to_load(), ["src"]);
        assert_eq!(parent_of("src/ui/view.rs"), "src/ui");
        assert_eq!(parent_of("README.md"), ROOT);
    }

    #[test]
    fn showing_ignored_files_forgets_every_listing() {
        let mut tree = loaded();
        tree.set_show_ignored(true);
        assert!(tree.show_ignored());
        assert!(tree.rows().is_empty());
        assert_eq!(tree.directories_to_load(), [ROOT]);
        tree.forget_listings();
    }

    #[test]
    fn the_keys_move_the_selection_as_the_vector_says() {
        let vector = &vector("editor")["projectTree"];
        let mut tree = ProjectTree::default();
        let list = |tree: &mut ProjectTree, directory: &str| {
            let entries: Vec<(String, bool)> = vector["listings"][directory]
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| {
                    (
                        entry[0].as_str().unwrap().to_owned(),
                        entry[1].as_bool().unwrap(),
                    )
                })
                .collect();
            let refs: Vec<(&str, bool)> = entries
                .iter()
                .map(|(name, folder)| (name.as_str(), *folder))
                .collect();
            tree.apply(&listing(directory, &refs));
        };
        list(&mut tree, "");
        for directory in vector["expanded"].as_array().unwrap() {
            let directory = directory.as_str().unwrap();
            tree.expand(directory);
            list(&mut tree, directory);
        }
        let wanted = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|path| path.as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(paths(&tree), wanted(&vector["rows"]));
        for step in vector["steps"].as_array().unwrap() {
            let key = match step["key"].as_str().unwrap() {
                "up" => Key::Up,
                "down" => Key::Down,
                "left" => Key::Left,
                "right" => Key::Right,
                "first" => Key::First,
                _ => Key::Last,
            };
            let loads = tree.handle(key);
            assert_eq!(loads.as_deref(), step["loads"].as_str(), "{step}");
            assert_eq!(
                tree.selection.as_deref(),
                step["selection"].as_str(),
                "{step}"
            );
            if step.get("rows").is_some() {
                assert_eq!(paths(&tree), wanted(&step["rows"]), "{step}");
            }
        }
    }

    #[test]
    fn replacing_a_large_folder_listing_forgets_only_vanished_and_retyped_entries() {
        let mut tree = ProjectTree::default();
        let names: Vec<String> = (0..1_000).map(|i| format!("entry-{i}")).collect();
        let initial: Vec<(&str, bool)> = names
            .iter()
            .enumerate()
            .map(|(i, name)| (name.as_str(), i < 3))
            .collect();
        tree.apply(&listing("", &initial));
        tree.expand("entry-0");
        tree.apply(&listing("entry-0", &[("kept.rs", false)]));
        tree.expand("entry-1");
        tree.apply(&listing("entry-1", &[("retyped.rs", false)]));
        tree.expand("entry-2");
        tree.apply(&listing("entry-2", &[("gone.rs", false)]));
        tree.selection = Some("entry-1/retyped.rs".into());

        // entry-0 stays a folder, entry-1 becomes a file, entry-2 vanishes, entry-3 becomes a dir.
        let updated: Vec<(&str, bool)> = names
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != 2)
            .map(|(i, name)| (name.as_str(), i == 0 || i == 3))
            .collect();
        tree.apply(&listing("", &updated));

        assert_eq!(tree.watched_directories(), [ROOT, "entry-0"]);
        assert_eq!(tree.selection, None);
        assert_eq!(tree.rows().len(), 1_000);
        assert_eq!(tree.rows()[1].node.path, "entry-0/kept.rs");
    }

    #[test]
    fn rows_are_reused_until_the_tree_changes_and_updated_after_each_change() {
        let mut tree = loaded();
        let first = tree.rows();
        let second = tree.rows();
        assert!(std::ptr::eq(first, second));
        let ptr = first.as_ptr();

        // Moving the selection does not rebuild the cached rows.
        tree.handle(Key::Down);
        assert_eq!(tree.rows().as_ptr(), ptr);

        // apply
        tree.apply(&listing(
            "src",
            &[("ui", true), ("lib.rs", false), ("a.rs", false)],
        ));
        assert_eq!(
            paths(&tree),
            ["src", "src/ui", "src/lib.rs", "src/a.rs", "README.md"]
        );

        // expand
        tree.expand("src/ui");
        assert!(tree.rows()[1].expanded);
        tree.apply(&listing("src/ui", &[("view.rs", false)]));
        assert_eq!(
            paths(&tree),
            [
                "src",
                "src/ui",
                "src/ui/view.rs",
                "src/lib.rs",
                "src/a.rs",
                "README.md"
            ]
        );

        // collapse
        tree.collapse("src/ui");
        assert_eq!(
            paths(&tree),
            ["src", "src/ui", "src/lib.rs", "src/a.rs", "README.md"]
        );

        // toggle
        tree.toggle("src");
        assert_eq!(paths(&tree), ["src", "README.md"]);
        tree.toggle("src");
        assert!(tree.rows()[0].expanded);

        // reveal
        tree.collapse("src");
        tree.reveal("src/ui/view.rs");
        assert!(tree.rows()[0].expanded);

        // set_show_ignored
        tree.set_show_ignored(true);
        assert!(tree.rows().is_empty());

        // forget_listings
        tree.apply(&listing("", &[("README.md", false)]));
        assert_eq!(paths(&tree), ["README.md"]);
        tree.forget_listings();
        assert!(tree.rows().is_empty());
    }

    #[test]
    fn watched_directories_cap_at_limit_keeping_root_and_most_recently_opened() {
        let mut tree = ProjectTree::default();
        let total = PROJECT_TREE_WATCHES + 2;
        let names: Vec<String> = (0..total).map(|i| format!("d{i:04}")).collect();
        let root_entries: Vec<(&str, bool)> = names.iter().map(|n| (n.as_str(), true)).collect();
        tree.apply(&listing(ROOT, &root_entries));
        for name in &names {
            tree.expand(name);
            tree.apply(&listing(name, &[("f.rs", false)]));
        }
        let watched = tree.watched_directories();
        assert!(tree.watches_capped());
        assert_eq!(watched.len(), PROJECT_TREE_WATCHES);
        assert!(watched.iter().any(|p| p == ROOT));
        assert!(!watched.contains(&names[0]));
        assert!(!watched.contains(&names[1]));
        assert!(!watched.contains(&names[2]));
        assert!(watched.contains(&names[3]));
        assert!(watched.contains(&names[total - 1]));

        // Collapsing three folders brings the count under the cap and restores the oldest ones.
        for name in &names[total - 3..] {
            tree.collapse(name);
        }
        assert!(!tree.watches_capped());
        assert!(tree.watched_directories().contains(&names[0]));
    }

    #[test]
    fn truncated_folder_emits_marker_row_and_clears_when_gone_or_reset() {
        let mut tree = loaded();
        let mut cut = listing("src", &[("lib.rs", false)]);
        cut.truncated = true;
        tree.apply(&cut);
        let marker = DisplayRow::Truncated {
            directory: "src".into(),
            depth: 1,
        };
        assert_eq!(tree.display_rows()[2], marker);
        assert_eq!(paths(&tree), ["src", "src/lib.rs", "README.md"]);
        tree.handle(Key::Last);
        assert_eq!(tree.selection.as_deref(), Some("README.md"));

        tree.collapse("src");
        assert!(!tree.display_rows().contains(&marker));

        tree.expand("src");
        tree.apply(&cut);
        assert!(tree.display_rows().contains(&marker));
        tree.apply(&listing("", &[("README.md", false)]));
        assert!(!tree.display_rows().contains(&marker));

        let mut cut_root = listing("", &[("README.md", false)]);
        cut_root.truncated = true;
        tree.apply(&cut_root);
        assert!(tree.display_rows().contains(&DisplayRow::Truncated {
            directory: ROOT.into(),
            depth: 0,
        }));
        tree.forget_listings();
        assert!(tree.display_rows().is_empty());
    }
}
