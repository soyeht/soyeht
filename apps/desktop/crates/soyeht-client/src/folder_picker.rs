//! Choosing a folder of another machine (contract 22, section 7): the folder the picker shows, as
//! that machine's engine listed it (`folder.list`, section 6), and the row the keys are on. Every
//! path here is the engine's, written as its system writes it: none is joined or cut here.

use crate::{Command, Error, state::name_of};
use soyeht_protocol::{
    ErrorKind, FolderListResult,
    client_policy::{
        FOLDER_PICKER_FAILED, FOLDER_PICKER_GONE, FOLDER_PICKER_NO_ANSWER, FOLDER_PICKER_UNREADABLE,
    },
};

/// The picker of one machine's folders.
#[derive(Debug)]
pub struct FolderPicker {
    /// Names the listing on its way; an answer with another name is of nothing asked for now.
    awaited: Option<u64>,
    listing: Option<FolderListResult>,
    failure: Option<&'static str>,
    row: usize,
    /// The folder left upwards, which is highlighted in the list of its parent.
    left: Option<String>,
}

impl FolderPicker {
    /// A picker that has asked for the home folder of the engine's account, as request `ticket`.
    pub fn open(ticket: u64) -> (Self, Command) {
        let mut picker = Self {
            awaited: None,
            listing: None,
            failure: None,
            row: 0,
            left: None,
        };
        let command = picker.ask(ticket, None, None);
        (picker, command)
    }

    /// The folder shown, once one was listed. It stays while another is asked for, and after one
    /// that could not be read.
    pub fn listing(&self) -> Option<&FolderListResult> {
        self.listing.as_ref()
    }

    pub fn loading(&self) -> bool {
        self.awaited.is_some()
    }

    /// Why the folder last asked for is not shown.
    pub fn failure(&self) -> Option<&'static str> {
        self.failure
    }

    /// The highlighted row of the list.
    pub fn row(&self) -> usize {
        self.row
    }

    /// The folder "Choose" takes: the one shown, unless another is on its way.
    pub fn folder(&self) -> Option<&str> {
        let listing = self.listing.as_ref()?;
        (!self.loading()).then_some(listing.path.as_str())
    }

    /// Asks for the folder at `row` of the list. None while one is on its way.
    pub fn enter(&mut self, row: usize, ticket: u64) -> Option<Command> {
        if self.loading() {
            return None;
        }
        let listing = self.listing.as_ref()?;
        let name = listing.folders.get(row)?.clone();
        let path = listing.path.clone();
        self.row = row;
        self.left = None;
        Some(self.ask(ticket, Some(path), Some(name)))
    }

    /// Asks for the folder that holds the one shown. None at a root, and while one is on its way.
    pub fn up(&mut self, ticket: u64) -> Option<Command> {
        if self.loading() {
            return None;
        }
        let listing = self.listing.as_ref()?;
        let parent = listing.parent.clone()?;
        self.left = Some(name_of(&listing.path));
        Some(self.ask(ticket, Some(parent), None))
    }

    /// Asks for the home folder again, when nothing could be listed at all.
    pub fn try_again(&mut self, ticket: u64) -> Option<Command> {
        (!self.loading() && self.listing.is_none()).then(|| self.ask(ticket, None, None))
    }

    /// Moves the highlight by `by` rows, and stays at the first and the last.
    pub fn step(&mut self, by: isize) {
        let rows = self
            .listing
            .as_ref()
            .map_or(0, |listing| listing.folders.len());
        self.row = self
            .row
            .saturating_add_signed(by)
            .min(rows.saturating_sub(1));
    }

    /// The answer to request `ticket`. False when the picker no longer waits for it.
    pub fn listed(&mut self, ticket: u64, listing: FolderListResult) -> bool {
        if self.awaited != Some(ticket) {
            return false;
        }
        self.awaited = None;
        let left = self.left.take();
        self.row = left
            .and_then(|left| listing.folders.iter().position(|name| *name == left))
            .unwrap_or_default();
        self.listing = Some(listing);
        true
    }

    /// Request `ticket` failed, with the words of `why`. False when the picker no longer waits
    /// for it.
    pub fn failed(&mut self, ticket: u64, why: &'static str) -> bool {
        if self.awaited != Some(ticket) {
            return false;
        }
        self.awaited = None;
        self.left = None;
        self.failure = Some(why);
        true
    }

    fn ask(&mut self, ticket: u64, path: Option<String>, name: Option<String>) -> Command {
        self.awaited = Some(ticket);
        self.failure = None;
        Command::ListFolder { path, name, ticket }
    }
}

/// What the picker says when a folder could not be listed because of `error`.
pub fn why(error: &Error) -> &'static str {
    let kind = match error {
        Error::Remote(refusal) => Some(&refusal.data.kind),
        _ => None,
    };
    match kind {
        Some(ErrorKind::NotFound) => FOLDER_PICKER_GONE,
        Some(ErrorKind::InvalidParams) => FOLDER_PICKER_UNREADABLE,
        Some(ErrorKind::FolderUnanswered) => FOLDER_PICKER_NO_ANSWER,
        _ => FOLDER_PICKER_FAILED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Event, Snapshot, State,
        testing::{folders, refused},
    };
    use serde_json::json;
    use soyeht_protocol::Request;

    fn asked(command: Option<Command>) -> (Option<String>, Option<String>) {
        match command {
            Some(Command::ListFolder { path, name, .. }) => (path, name),
            other => panic!("not a listing: {other:?}"),
        }
    }

    fn text(value: &str) -> Option<String> {
        Some(value.to_owned())
    }

    /// A picker that shows the home folder of a Linux account.
    fn at_home() -> FolderPicker {
        let (mut picker, command) = FolderPicker::open(1);
        assert_eq!(asked(Some(command)), (None, None));
        assert!(picker.loading() && picker.folder().is_none());
        let home = folders("/home/ana", Some("/home"), &["api", "web", ".cache"]);
        assert!(picker.listed(1, home));
        picker
    }

    #[test]
    fn a_folder_is_entered_by_its_name_and_left_by_the_parent_the_engine_gave() {
        let mut picker = at_home();
        assert_eq!(picker.folder(), Some("/home/ana"));
        assert_eq!(asked(picker.enter(1, 2)), (text("/home/ana"), text("web")));
        // Nothing is chosen or asked while the answer is on its way.
        assert_eq!(picker.folder(), None);
        assert_eq!((picker.enter(0, 3), picker.up(3)), (None, None));
        assert!(picker.listed(2, folders("/home/ana/web", Some("/home/ana"), &[])));
        assert_eq!(asked(picker.up(4)), (text("/home/ana"), None));
        let home = folders("/home/ana", Some("/home"), &["api", "web", ".cache"]);
        assert!(picker.listed(4, home));
        assert_eq!(picker.row(), 1, "the folder just left is highlighted");
    }

    #[test]
    fn a_path_of_windows_is_taken_as_it_is_written() {
        let (mut picker, _) = FolderPicker::open(1);
        let shown = folders("C:\\Users\\ana", Some("C:\\Users"), &["src"]);
        assert!(picker.listed(1, shown));
        assert_eq!(picker.folder(), Some("C:\\Users\\ana"));
        assert_eq!(
            asked(picker.enter(0, 2)),
            (text("C:\\Users\\ana"), text("src"))
        );
        assert!(picker.listed(2, folders("C:\\", None, &["Users"])));
        assert_eq!(picker.up(3), None, "a root has no parent");
    }

    #[test]
    fn an_answer_that_is_not_the_one_awaited_changes_nothing() {
        let mut picker = at_home();
        assert!(picker.enter(0, 2).is_some());
        assert!(!picker.listed(1, folders("/elsewhere", None, &[])));
        assert!(!picker.failed(1, "old"));
        assert_eq!((picker.loading(), picker.failure()), (true, None));
        assert_eq!(picker.listing().unwrap().path, "/home/ana");
    }

    #[test]
    fn a_folder_that_cannot_be_read_leaves_the_one_shown_and_says_why() {
        let mut picker = at_home();
        assert!(picker.enter(0, 2).is_some());
        assert!(picker.failed(2, "no"));
        assert_eq!(
            (picker.failure(), picker.folder()),
            (Some("no"), Some("/home/ana"))
        );
        assert_eq!(picker.try_again(3), None, "a list is shown");
        assert!(picker.enter(1, 4).is_some());
        assert_eq!(picker.failure(), None);
    }

    #[test]
    fn with_nothing_listed_the_home_folder_is_asked_again() {
        let (mut picker, _) = FolderPicker::open(1);
        assert_eq!(picker.try_again(2), None, "one is on its way");
        assert!(picker.failed(1, "no"));
        assert_eq!(picker.folder(), None);
        assert_eq!(asked(picker.try_again(2)), (None, None));
        assert!(picker.loading());
    }

    #[test]
    fn the_highlight_stays_on_the_rows_there_are() {
        let mut picker = at_home();
        for (by, row) in [(-1, 0), (1, 1), (1, 2), (1, 2), (-1, 1)] {
            picker.step(by);
            assert_eq!(picker.row(), row);
        }
        let (mut empty, _) = FolderPicker::open(1);
        empty.step(1);
        assert_eq!(empty.row(), 0);
    }

    #[test]
    fn a_listing_is_asked_off_the_typing_queue_and_its_answer_is_the_pickers() {
        let command = Command::ListFolder {
            path: text("/home"),
            name: text("ana"),
            ticket: 7,
        };
        let Some(Request::FolderList(params)) = crate::commands::request(&command) else {
            panic!("not a folder.list");
        };
        assert_eq!((params.path, params.name), (text("/home"), text("ana")));
        assert!(command.is_background());
        assert!(command.failure_is_shown_in_place(&Error::Disconnected));
        let failed = command.failure(&refused(ErrorKind::NotFound));
        assert!(
            matches!(failed, Some(Event::FolderListFailed { ticket: 7, why: w })
            if w == "This folder is no longer there.")
        );
        let answer = json!({"path": "/home/ana", "folders": ["web"], "truncated": true});
        let Ok(Some(Event::FolderListed { ticket: 7, listing })) =
            crate::commands::outcome(&command, answer)
        else {
            panic!("no listing");
        };
        assert_eq!(listing.folders, ["web"]);
        assert!(listing.truncated && listing.parent.is_none());
    }

    #[test]
    fn the_engine_lists_folders_only_when_its_capabilities_say_so() {
        let mut state = State::default();
        assert_eq!(state.lists_folders(), None);
        for (offered, lists) in [(vec![], false), (vec![json!("folder-list")], true)] {
            state.apply(Event::Connected(Snapshot {
                capabilities: offered,
                ..Snapshot::default()
            }));
            assert_eq!(state.lists_folders(), Some(lists));
        }
    }

    #[test]
    fn each_failure_has_its_words() {
        for (kind, words) in [
            (ErrorKind::NotFound, FOLDER_PICKER_GONE),
            (ErrorKind::InvalidParams, FOLDER_PICKER_UNREADABLE),
            (ErrorKind::FolderUnanswered, FOLDER_PICKER_NO_ANSWER),
        ] {
            assert_eq!(why(&refused(kind)), words);
        }
        for error in [Error::Disconnected, refused(ErrorKind::InternalError)] {
            assert_eq!(why(&error), FOLDER_PICKER_FAILED);
        }
    }
}
