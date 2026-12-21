//! The harness's own session in a move (contract 26, sections 6.1 and 6.2).
//!
//! A harness whose adapter declares where it keeps a session (`Layout`) can have that session
//! resumed on the target, with the harness's own memory, in place of the package of the last
//! messages. The source packs the files the declaration lists (`archive::pack`); the target
//! places them by its own copy of the declaration (`archive::place`), and the harness then loads
//! the session by id as it does after any restart. A harness with no declaration, a version the
//! declaration does not accept, a file that is not what it should be, or a session the target
//! already has: each makes the move `package`, never a refusal.

mod archive;
pub(super) mod arrival;
mod cursor;
mod layout;
pub(super) mod settle;

/// What a move's row says when it continues from the package although the source sent the
/// harness's own session (contract 26, section 6.2).
pub(super) mod reason {
    /// This machine has no declaration for the harness, or the source sent no session.
    pub(in crate::moves) const UNSUPPORTED: &str = "native_unsupported";
    /// The harness here has a version the declaration does not accept for the source's.
    pub(in crate::moves) const VERSION: &str = "native_version";
    /// The artifact or its placing was refused.
    pub(in crate::moves) const REFUSED: &str = "native_refused";
    /// The harness could not load the session that was placed.
    pub(in crate::moves) const LOST: &str = "native_lost";
}

pub(crate) use archive::{likely, pack, place, remove};
pub(crate) use layout::is_session_id;
pub use layout::{Layout, SessionFile, same_version};

use crate::hooks::Hooks;

/// The declaration of `harness`'s session files on this machine, or none: a harness whose adapter
/// declares nothing continues from the package. A test hook may stand in for a harness.
pub(crate) fn layout_of(hooks: &dyn Hooks, harness: &str) -> Option<Layout> {
    if let Some(layout) = hooks.session_layout(harness) {
        return Some(layout);
    }
    if harness != cursor::HARNESS {
        return None;
    }
    let home = std::env::home_dir().filter(|home| home.is_absolute())?;
    Some(cursor::layout(&home))
}

/// The declaration and the id of the session of a pane the source packs, when there is both.
pub(super) fn source_of(
    hooks: &std::sync::Arc<dyn Hooks>,
    harness: &str,
    session: Option<&str>,
) -> Option<(Layout, String)> {
    let session = session.filter(|session| is_session_id(session))?;
    Some((layout_of(hooks.as_ref(), harness)?, session.to_owned()))
}

#[cfg(test)]
mod tests;
