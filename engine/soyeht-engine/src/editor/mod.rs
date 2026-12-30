//! File ownership, viewport projection, and filesystem isolation.

pub(crate) mod agent_review;
pub(crate) mod api;
#[cfg(test)]
mod conflict_choice_tests;
#[cfg(test)]
mod conflict_history_tests;
#[cfg(test)]
mod containment_fuzz;
mod creation;
mod disk_effects;
#[cfg(test)]
mod effect_backoff_tests;
mod find;
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) mod interfered_files;
#[cfg(test)]
mod keystroke_tests;
mod pages;
pub(crate) mod persistence;
mod project_delete;
mod project_entries;
mod project_files;
mod project_paths;
mod project_reader;
#[cfg(test)]
mod project_tests;
pub(crate) mod project_tree;
mod project_watch;
#[cfg(test)]
mod project_watch_tests;
mod save_failure;
#[cfg(test)]
mod save_failure_tests;
#[cfg(test)]
mod save_temporary_tests;
mod schedule;
mod search;
mod service;
mod syntax_trees;
mod system_files;
mod tabs;
#[cfg(test)]
pub(crate) mod test_fixture;
#[cfg(test)]
mod test_support;
mod text_compare;
mod text_refusal;
pub(crate) mod timed_files;
mod trash;
mod undo;
mod write_lock;

pub(crate) use pages::{file_page, shows_a_page};
pub(crate) use persistence::require_person;
pub(crate) use project_delete::ProjectDeletes;
pub(crate) use project_files::{ProjectFile, checked_wire_path, enumerate_project_files, language};
pub(crate) use project_tree::project_error;
pub use project_watch::Watches as ProjectWatches;
pub use save_failure::ReadOnly;
pub(crate) use schedule::{Effect, Failure};
pub(crate) use service::resolve_in;
pub use service::{FileSystemPort, Service};
pub use system_files::SystemFiles;
pub(crate) use tabs::refresh_tabs;

impl Service {
    pub(crate) fn files(&self) -> std::sync::Arc<dyn FileSystemPort> {
        std::sync::Arc::clone(&self.files)
    }
}

use crate::{core::Core, errors, errors::Result};
use serde_json::Value;
use soyeht_protocol::method::*;

pub fn handles(method: &str) -> bool {
    matches!(
        method,
        FILE_OPEN
            | FILE_READ
            | FILE_WRITE
            | FILE_SAVE
            | FILE_WATCH
            | FILE_HISTORY
            | FILE_REVERT
            | FILE_UNDO
            | FILE_REDO
            | FILE_SEARCH
            | FILE_FIND
            | FILE_REPLACE
            | PROJECT_TREE_LIST
            | PROJECT_TREE_WATCH
            | PROJECT_ENTRY_CREATE
            | PROJECT_ENTRY_RENAME
            | EDITOR_TABS_LIST
            | EDITOR_TABS_MOVE
            | EDITOR_REVIEW_ACCEPT
            | EDITOR_REVIEW_REJECT
            | EDITOR_REVIEW_COMMENT
    )
}

impl Core {
    pub fn editor_request(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Value> {
        match method {
            FILE_WRITE => self.file_write(connection, params),
            FILE_SAVE => self.file_save(connection, params),
            FILE_WATCH => self.file_watch(connection, params),
            FILE_HISTORY => self.file_history(params),
            FILE_REVERT => self.file_revert(connection, params),
            FILE_UNDO | FILE_REDO => self.file_undo(connection, method, params),
            FILE_FIND => self.file_find(params),
            FILE_REPLACE => self.file_replace(connection, params),
            PROJECT_ENTRY_CREATE => self.project_entry_create(connection, params),
            PROJECT_ENTRY_RENAME => self.project_entry_rename(connection, params),
            EDITOR_TABS_LIST => self.editor_tabs_list(params),
            EDITOR_TABS_MOVE => self.editor_tabs_move(connection, params),
            EDITOR_REVIEW_ACCEPT | EDITOR_REVIEW_REJECT => {
                self.editor_review(connection, method, params)
            }
            EDITOR_REVIEW_COMMENT => self.editor_review_comment(connection, params),
            _ => Err(errors::internal("Unknown editor method")),
        }
    }
}
