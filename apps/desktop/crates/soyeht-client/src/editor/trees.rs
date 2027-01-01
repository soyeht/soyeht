//! The project trees of the workspaces: what each lists, what it asks the engine for, and the
//! folders the engine is told to watch. The tree itself (`tree`) holds no I/O; this is where its
//! needs become requests.

use super::{
    commands::EditorCommand,
    tree::{DisplayRow, Key, ProjectTree, ROOT, Row},
};
use crate::{Command, Effect};
use soyeht_protocol::ProjectTreeListResult;
use std::collections::{HashMap, HashSet};

struct Tree {
    tree: ProjectTree,
    /// The folders asked for in `view` and not answered yet.
    loading: HashSet<String>,
    /// Folders that changed while their listing was on its way and need one more listing.
    stale: HashSet<String>,
    view: u64,
    /// Numbers each watch request sent for this tree, so a late failure of an older one is
    /// ignored.
    watch_seq: u64,
    /// The folders the engine was last told to watch on this connection.
    watched: Option<Vec<String>>,
    /// The root could not be listed. The panel syncs at every draw, so it is not asked for again
    /// before something changed or the person did something.
    root_failed: bool,
    /// The engine refused the folders to watch: told again after the next listing, or as above.
    watch_failed: bool,
    /// The open folders when the root could not be read. Nothing tells what changed in them until
    /// they are watched again, so they are listed again first.
    unread: Vec<String>,
    /// The listed folders the last watch left out: one that is watched again is listed first.
    unwatched: HashSet<String>,
}

#[derive(Default)]
pub struct ProjectTrees {
    trees: HashMap<String, Tree>,
}

fn send(command: EditorCommand) -> Effect {
    Effect::Send(Command::Editor(command))
}

impl Tree {
    fn new() -> Self {
        Self {
            tree: ProjectTree::default(),
            loading: HashSet::new(),
            stale: HashSet::new(),
            view: 0,
            watch_seq: 0,
            watched: None,
            root_failed: false,
            watch_failed: false,
            unread: Vec::new(),
            unwatched: HashSet::new(),
        }
    }

    fn reset(&mut self) {
        self.view += 1;
        self.watch_seq += 1;
        self.loading.clear();
        self.stale.clear();
        self.unread.clear();
        self.unwatched.clear();
        self.watched = None;
        self.retry();
    }

    /// What failed is asked for again by the next `sync`.
    fn retry(&mut self) {
        self.root_failed = false;
        self.watch_failed = false;
    }

    /// Asks for each of `paths` that is not on its way already.
    fn ask(&mut self, workspace_id: &str, paths: Vec<String>) -> Vec<Effect> {
        let (show_ignored, view) = (self.tree.show_ignored(), self.view);
        paths
            .into_iter()
            .filter(|path| self.loading.insert(path.clone()))
            .map(|path| {
                send(EditorCommand::List {
                    workspace_id: workspace_id.to_owned(),
                    path,
                    show_ignored,
                    view,
                })
            })
            .collect()
    }

    /// Asks for every open folder that has no listing, and when none is on its way, tells the
    /// engine which folders to watch.
    fn sync(&mut self, workspace_id: &str) -> Vec<Effect> {
        let mut to_load = self.tree.directories_to_load();
        if self.root_failed {
            to_load.retain(|path| path != ROOT);
        } else {
            let mut unread = std::mem::take(&mut self.unread);
            unread.retain(|path| self.tree.wants(path));
            to_load.extend(unread);
        }
        let returning = self.tree.watched_directories();
        to_load.extend(
            returning
                .into_iter()
                .filter(|path| self.unwatched.remove(path)),
        );
        let mut effects = self.ask(workspace_id, to_load);
        if self.watch_failed || (self.root_failed && self.watched.is_none()) {
            return effects;
        }
        let watched = self.tree.watched_directories();
        if self.loading.is_empty() && self.watched.as_ref() != Some(&watched) {
            self.watched = Some(watched.clone());
            self.unwatched = self.tree.unwatched_directories();
            self.watch_seq += 1;
            effects.push(send(EditorCommand::Watch {
                workspace_id: workspace_id.to_owned(),
                paths: watched,
                seq: self.watch_seq,
            }));
        }
        effects
    }
}

impl ProjectTrees {
    fn tree(&mut self, workspace_id: &str) -> &mut Tree {
        self.trees
            .entry(workspace_id.to_owned())
            .or_insert_with(Tree::new)
    }

    /// The entry rows of the panel.
    pub fn rows(&self, workspace_id: &str) -> &[Row] {
        self.trees
            .get(workspace_id)
            .map_or(&[], |known| known.tree.rows())
    }

    /// The rows the panel draws, including a trailing note after each truncated folder.
    pub fn display_rows(&self, workspace_id: &str) -> &[DisplayRow] {
        self.trees
            .get(workspace_id)
            .map_or(&[], |known| known.tree.display_rows())
    }

    /// Whether more open folders are on screen than the engine watches at once.
    pub fn watches_capped(&self, workspace_id: &str) -> bool {
        self.trees
            .get(workspace_id)
            .is_some_and(|known| known.tree.watches_capped())
    }

    pub fn selection(&self, workspace_id: &str) -> Option<&str> {
        self.trees.get(workspace_id)?.tree.selection.as_deref()
    }

    pub fn show_ignored(&self, workspace_id: &str) -> bool {
        self.trees
            .get(workspace_id)
            .is_some_and(|known| known.tree.show_ignored())
    }

    /// Asks for what the tree on screen still lacks.
    pub fn sync(&mut self, workspace_id: &str) -> Vec<Effect> {
        self.tree(workspace_id).sync(workspace_id)
    }

    pub fn select(&mut self, workspace_id: &str, path: &str) {
        let known = self.tree(workspace_id);
        known.retry();
        known.tree.selection = Some(path.to_owned());
    }

    /// Opens or closes a folder, and selects it.
    pub fn toggle(&mut self, workspace_id: &str, path: &str) -> Vec<Effect> {
        let known = self.tree(workspace_id);
        known.retry();
        known.tree.selection = Some(path.to_owned());
        known.tree.toggle(path);
        known.sync(workspace_id)
    }

    pub fn key(&mut self, workspace_id: &str, key: Key) -> Vec<Effect> {
        let known = self.tree(workspace_id);
        known.retry();
        known.tree.handle(key);
        known.sync(workspace_id)
    }

    pub fn toggle_ignored(&mut self, workspace_id: &str) -> Vec<Effect> {
        let known = self.tree(workspace_id);
        let show = !known.tree.show_ignored();
        known.tree.set_show_ignored(show);
        known.reset();
        known.sync(workspace_id)
    }

    /// Opens the folders above `path` and selects it.
    pub fn reveal(&mut self, workspace_id: &str, path: &str) -> Vec<Effect> {
        let known = self.tree(workspace_id);
        known.retry();
        known.tree.reveal(path);
        known.sync(workspace_id)
    }

    /// The engine listed a folder.
    pub fn listed(&mut self, listing: &ProjectTreeListResult, view: Option<u64>) -> Vec<Effect> {
        // An answer of another view, or for a folder or a workspace that is not open any more, is
        // not used.
        let known = match view {
            None => self.tree(&listing.workspace_id),
            Some(asked) => match self.trees.get_mut(&listing.workspace_id) {
                Some(known) if known.view == asked => known,
                _ => return Vec::new(),
            },
        };
        known.loading.remove(&listing.path);
        known.watch_failed = false;
        if listing.path == ROOT {
            known.root_failed = false;
            known.unread.retain(|path| path != ROOT);
        }
        let wanted = known.tree.wants(&listing.path);
        if wanted {
            known.tree.apply(listing);
        }
        let mut effects = if known.stale.remove(&listing.path) && wanted {
            known.ask(&listing.workspace_id, vec![listing.path.clone()])
        } else {
            Vec::new()
        };
        effects.extend(known.sync(&listing.workspace_id));
        effects
    }

    /// A folder could not be listed. One that vanished before it was listed simply closes; a root
    /// that could not be read waits instead of retrying at once.
    pub fn list_failed(&mut self, workspace_id: &str, path: &str, view: u64) -> Vec<Effect> {
        let Some(known) = self.trees.get_mut(workspace_id) else {
            return Vec::new();
        };
        if view != known.view {
            return Vec::new();
        }
        known.loading.remove(path);
        known.stale.remove(path);
        if path == ROOT {
            known.root_failed = true;
            known.watched = None;
            known.unread = known.tree.watched_directories();
            return Vec::new();
        }
        known.tree.collapse(path);
        known.sync(workspace_id)
    }

    /// The engine refused the folders to watch, so it watches none of the new ones.
    pub fn watch_failed(&mut self, workspace_id: &str, seq: u64) {
        if let Some(known) = self.trees.get_mut(workspace_id)
            && known.watch_seq == seq
        {
            known.watched = None;
            known.watch_failed = true;
        }
    }

    /// The engine reported folders changed on disk: the ones on screen are listed again.
    pub fn changed(&mut self, workspace_id: &str, paths: &[String]) -> Vec<Effect> {
        let Some(known) = self.trees.get_mut(workspace_id) else {
            return Vec::new();
        };
        for path in paths {
            if known.loading.contains(path) {
                known.stale.insert(path.clone());
            }
        }
        let mut watched = known.tree.watched_directories();
        watched.retain(|path| paths.contains(path));
        if known.root_failed && paths.iter().any(|path| path == ROOT) {
            known.root_failed = false;
            if !watched.iter().any(|path| path == ROOT) {
                watched.push(ROOT.to_owned());
            }
        }
        known.ask(workspace_id, watched)
    }

    /// A new connection: the engine's watches are gone, so every tree is listed again.
    pub fn reconnect(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        for (workspace_id, known) in &mut self.trees {
            known.reset();
            known.tree.forget_listings();
            effects.extend(known.sync(workspace_id));
        }
        effects
    }

    pub fn forget(&mut self, workspace_id: &str) {
        self.trees.remove(workspace_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::listing;

    fn commands(effects: Vec<Effect>) -> Vec<EditorCommand> {
        effects
            .into_iter()
            .filter_map(|effect| match effect {
                Effect::Send(Command::Editor(command)) => Some(command),
                _ => None,
            })
            .collect()
    }

    fn list(path: &str, show_ignored: bool, view: u64) -> EditorCommand {
        EditorCommand::List {
            workspace_id: "w".into(),
            path: path.into(),
            show_ignored,
            view,
        }
    }

    fn watch(paths: &[&str], seq: u64) -> EditorCommand {
        EditorCommand::Watch {
            workspace_id: "w".into(),
            paths: paths.iter().map(|path| (*path).to_owned()).collect(),
            seq,
        }
    }

    #[test]
    fn a_tree_asks_for_the_root_once_and_then_watches_what_it_lists() {
        let mut trees = ProjectTrees::default();
        assert_eq!(commands(trees.sync("w")), [list("", false, 0)]);
        assert!(commands(trees.sync("w")).is_empty());
        let after =
            commands(trees.listed(&listing("", &[("src", true), ("a.rs", false)]), Some(0)));
        assert_eq!(after, [watch(&[""], 1)]);
        assert_eq!(trees.rows("w").len(), 2);
    }

    #[test]
    fn opening_a_folder_lists_it_and_the_watch_follows_the_listing() {
        let mut trees = ProjectTrees::default();
        trees.sync("w");
        trees.listed(&listing("", &[("src", true)]), Some(0));
        assert_eq!(commands(trees.toggle("w", "src")), [list("src", false, 0)]);
        assert_eq!(trees.selection("w"), Some("src"));
        let after = commands(trees.listed(&listing("src", &[("lib.rs", false)]), Some(0)));
        assert_eq!(after, [watch(&["", "src"], 2)]);
        // Closing it again leaves one folder to watch.
        let closed = commands(trees.toggle("w", "src"));
        assert_eq!(closed, [watch(&[""], 3)]);
    }

    #[test]
    fn a_change_on_disk_lists_only_the_folders_on_screen() {
        let mut trees = ProjectTrees::default();
        trees.sync("w");
        trees.listed(&listing("", &[("src", true)]), Some(0));
        let paths = ["".to_owned(), "elsewhere".to_owned()];
        assert_eq!(commands(trees.changed("w", &paths)), [list("", false, 0)]);
        // Not again while that listing is on its way.
        assert!(commands(trees.changed("w", &paths)).is_empty());
    }

    #[test]
    fn showing_ignored_files_lists_the_tree_again() {
        let mut trees = ProjectTrees::default();
        trees.sync("w");
        // The toggle forgets what was asked; the new view asks again.
        assert_eq!(commands(trees.toggle_ignored("w")), [list("", true, 1)]);
        assert!(trees.show_ignored("w"));
    }

    #[test]
    fn a_new_connection_lists_every_tree_again() {
        let mut trees = ProjectTrees::default();
        trees.sync("w");
        trees.listed(&listing("", &[("a.rs", false)]), Some(0));
        assert_eq!(commands(trees.reconnect()), [list("", false, 1)]);
    }

    #[test]
    fn a_listing_of_a_folder_that_closed_is_not_used() {
        let mut trees = ProjectTrees::default();
        trees.sync("w");
        trees.listed(&listing("", &[("src", true), ("a.rs", false)]), Some(0));
        trees.toggle("w", "src");
        trees.toggle("w", "src");
        trees.listed(&listing("src", &[("lib.rs", false)]), Some(0));
        assert_eq!(trees.rows("w").len(), 2);
    }

    #[test]
    fn a_listing_asked_for_before_ignored_files_were_shown_is_not_used() {
        let mut trees = ProjectTrees::default();
        trees.sync("w");
        trees.listed(&listing("", &[("src", true)]), Some(0));
        // `src` is asked for in the old view; then the view changes and the root is asked again.
        assert_eq!(commands(trees.toggle("w", "src")), [list("src", false, 0)]);
        assert_eq!(commands(trees.toggle_ignored("w")), [list("", true, 1)]);
        // The answer for `src` is of the old view and is dropped.
        trees.listed(&listing("src", &[("old.rs", false)]), Some(0));
        // When the root is listed, `src` is asked for again: nothing of the old answer is held.
        let after = commands(trees.listed(&listing("", &[("src", true)]), Some(1)));
        assert_eq!(after, [list("src", true, 1)]);
        assert!(trees.rows("w").iter().all(|row| row.node.name != "old.rs"));
    }

    #[test]
    fn a_late_root_listing_of_an_earlier_view_does_not_replace_the_new_one() {
        let mut trees = ProjectTrees::default();
        assert_eq!(commands(trees.sync("w")), [list("", false, 0)]);
        assert_eq!(commands(trees.toggle_ignored("w")), [list("", true, 1)]);
        // A late answer for view 0 arriving before view 1 is dropped.
        assert!(commands(trees.listed(&listing("", &[("old.rs", false)]), Some(0))).is_empty());
        assert!(trees.rows("w").is_empty());
        // View 1 arrives, then a second late answer for view 0 arrives and is also dropped.
        trees.listed(&listing("", &[("new.rs", false)]), Some(1));
        assert!(commands(trees.listed(&listing("", &[("old.rs", false)]), Some(0))).is_empty());
        assert_eq!(
            trees
                .rows("w")
                .iter()
                .map(|row| row.node.name.as_str())
                .collect::<Vec<_>>(),
            ["new.rs"]
        );
    }

    #[test]
    fn answers_and_changes_for_a_closed_workspace_do_not_recreate_its_tree() {
        let mut trees = ProjectTrees::default();
        trees.sync("w");
        trees.forget("w");
        assert!(commands(trees.listed(&listing("", &[("a.rs", false)]), Some(0))).is_empty());
        assert!(commands(trees.list_failed("w", "", 0)).is_empty());
        assert!(commands(trees.changed("w", &[String::new()])).is_empty());
        assert!(trees.rows("w").is_empty());
        assert!(commands(trees.reconnect()).is_empty());
    }

    #[test]
    fn a_folder_that_cannot_be_listed_closes() {
        let mut trees = ProjectTrees::default();
        trees.sync("w");
        trees.listed(&listing("", &[("gone", true)]), Some(0));
        trees.toggle("w", "gone");
        trees.list_failed("w", "gone", 0);
        assert!(trees.rows("w").iter().all(|row| !row.expanded));
    }

    #[test]
    fn a_failed_root_listing_does_not_retry_until_prompted() {
        let mut trees = ProjectTrees::default();
        assert_eq!(commands(trees.sync("w")), [list("", false, 0)]);
        assert!(commands(trees.list_failed("w", "", 0)).is_empty());
        assert!(commands(trees.sync("w")).is_empty());
        assert_eq!(
            commands(trees.changed("w", &[String::new()])),
            [list("", false, 0)]
        );
        assert!(commands(trees.list_failed("w", "", 0)).is_empty());
        assert_eq!(commands(trees.toggle_ignored("w")), [list("", true, 1)]);
        assert!(commands(trees.list_failed("w", "", 1)).is_empty());
        assert_eq!(commands(trees.reconnect()), [list("", true, 2)]);
        assert!(commands(trees.list_failed("w", "", 2)).is_empty());
        assert_eq!(commands(trees.reveal("w", "a.rs")), [list("", true, 2)]);
    }

    #[test]
    fn a_change_while_listing_relists_once_when_it_arrives() {
        let mut trees = ProjectTrees::default();
        trees.sync("w");
        trees.listed(&listing("", &[("a.rs", false)]), Some(0));
        let root = [String::new()];
        assert_eq!(commands(trees.changed("w", &root)), [list("", false, 0)]);
        assert!(commands(trees.changed("w", &root)).is_empty());
        assert!(commands(trees.changed("w", &root)).is_empty());
        assert_eq!(
            commands(trees.listed(&listing("", &[("b.rs", false)]), Some(0))),
            [list("", false, 0)]
        );
        assert!(commands(trees.listed(&listing("", &[("c.rs", false)]), Some(0))).is_empty());
    }

    #[test]
    fn a_failed_watch_is_told_again_after_a_listing_and_not_at_every_draw() {
        let mut trees = ProjectTrees::default();
        trees.sync("w");
        assert_eq!(
            commands(trees.listed(&listing("", &[("a.rs", false)]), Some(0))),
            [watch(&[""], 1)]
        );
        trees.watch_failed("w", 1);
        assert!(commands(trees.sync("w")).is_empty());
        assert_eq!(
            commands(trees.listed(&listing("", &[("b.rs", false)]), Some(0))),
            [watch(&[""], 2)]
        );
        trees.watch_failed("w", 2);
        trees.select("w", "b.rs");
        assert_eq!(commands(trees.sync("w")), [watch(&[""], 3)]);
    }

    #[test]
    fn a_late_watch_failure_from_a_superseded_watch_or_reconnect_is_ignored() {
        let mut trees = ProjectTrees::default();
        trees.sync("w");
        assert_eq!(
            commands(trees.listed(&listing("", &[("src", true), ("gone", true)]), Some(0))),
            [watch(&[""], 1)]
        );
        trees.toggle("w", "src");
        assert_eq!(
            commands(trees.listed(&listing("src", &[("lib.rs", false)]), Some(0))),
            [watch(&["", "src"], 2)]
        );
        // Collapsing `src` supersedes watch 2 with watch 3; a late failure of watch 2 is ignored.
        assert_eq!(commands(trees.toggle("w", "src")), [watch(&[""], 3)]);
        trees.watch_failed("w", 2);
        trees.select("w", "src");
        assert!(commands(trees.sync("w")).is_empty());

        // Reconnect supersedes watch 3 even before the new connection sends its watch.
        assert_eq!(commands(trees.reconnect()), [list("", false, 1)]);
        trees.watch_failed("w", 3);
        assert_eq!(
            commands(trees.listed(&listing("", &[("src", true)]), Some(1))),
            [watch(&[""], 5)]
        );
        trees.watch_failed("w", 3);
        trees.select("w", "src");
        assert!(commands(trees.sync("w")).is_empty());
        trees.watch_failed("w", 5);
        assert!(commands(trees.sync("w")).is_empty());
        trees.select("w", "src");
        assert_eq!(commands(trees.sync("w")), [watch(&[""], 6)]);
    }

    #[test]
    fn a_root_listing_failure_reestablishes_the_watch_when_root_returns() {
        let mut trees = ProjectTrees::default();
        let root = [String::new()];
        trees.sync("w");
        trees.listed(&listing("", &[("src", true)]), Some(0));
        trees.toggle("w", "src");
        trees.listed(&listing("src", &[("lib.rs", false)]), Some(0));
        assert_eq!(commands(trees.changed("w", &root)), [list("", false, 0)]);
        assert!(commands(trees.list_failed("w", "", 0)).is_empty());
        assert!(commands(trees.sync("w")).is_empty());
        assert_eq!(commands(trees.changed("w", &root)), [list("", false, 0)]);
        assert_eq!(
            commands(trees.listed(&listing("", &[("src", true)]), Some(0))),
            [list("src", false, 0)]
        );
        let src = listing("src", &[("lib.rs", false)]);
        assert_eq!(
            commands(trees.listed(&src, Some(0))),
            [watch(&["", "src"], 3)]
        );

        // The engine tells nothing of a folder that is gone: a click asks for all of it again.
        trees.changed("w", &root);
        trees.list_failed("w", "", 0);
        trees.select("w", "src");
        let again = [list("", false, 0), list("src", false, 0)];
        assert_eq!(commands(trees.sync("w")), again);
    }

    /// The folders of the one command sent, which watches them.
    #[track_caller]
    fn watched(sent: &[EditorCommand]) -> &[String] {
        let [EditorCommand::Watch { paths, .. }] = sent else {
            panic!("expected one watch, got {sent:?}");
        };
        paths
    }

    #[test]
    fn sync_and_reconnect_cap_watched_directories_at_limit() {
        use soyeht_protocol::limits::PROJECT_TREE_WATCHES;
        let mut trees = ProjectTrees::default();
        let total = PROJECT_TREE_WATCHES + 1;
        let names: Vec<String> = (0..total).map(|i| format!("f{i:04}")).collect();
        let entries: Vec<(&str, bool)> = names.iter().map(|n| (n.as_str(), true)).collect();
        trees.sync("w");
        trees.listed(&listing(ROOT, &entries), Some(0));
        let mut last = Vec::new();
        for name in &names {
            trees.toggle("w", name);
            last = commands(trees.listed(&listing(name, &[("a.rs", false)]), Some(0)));
        }
        assert!(trees.watches_capped("w"));
        let paths = watched(&last);
        assert_eq!(paths.len(), PROJECT_TREE_WATCHES);
        assert!(paths.iter().any(|p| p == ROOT));
        assert!(!paths.contains(&names[0]));
        assert!(!paths.contains(&names[1]));
        assert!(paths.contains(&names[2]));

        // A folder that is watched again may have changed in the meantime.
        let again = commands(trees.toggle("w", &names[total - 1]));
        assert_eq!(again, [list(&names[1], false, 0)]);
        last = commands(trees.listed(&listing(&names[1], &[("new.rs", false)]), Some(0)));
        let paths = watched(&last);
        assert!(paths.contains(&names[1]) && !paths.contains(&names[0]));
        trees.toggle("w", &names[total - 1]);

        assert_eq!(commands(trees.reconnect()), [list(ROOT, false, 1)]);
        trees.listed(&listing(ROOT, &entries), Some(1));
        for name in &names {
            last = commands(trees.listed(&listing(name, &[("a.rs", false)]), Some(1)));
        }
        let paths = watched(&last);
        assert_eq!(paths.len(), PROJECT_TREE_WATCHES);
        assert!(paths.iter().any(|p| p == ROOT));
        assert!(!paths.contains(&names[0]));
    }
}
