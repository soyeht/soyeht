//! A window on a machine whose engine lists its folders, for the tests of the folder picker.

use super::testing::{runs, snapshot, tell, typed, window};
use crate::workbench::Workbench;
use serde_json::json;
use soyeht_client::{Event, Snapshot};

/// The number of the last request the window made.
pub(crate) fn last_ticket(window: &Workbench) -> u64 {
    window.next_ticket
}

/// An engine as `snapshot` that also lists its folders (`folder.list`) and has a second
/// workspace, `two`, at `/not-here/two`.
fn listing_snapshot() -> Snapshot {
    let mut listing = snapshot("terminal");
    listing.capabilities = vec![json!("folder-list")];
    listing.workspaces.push(typed(json!({
        "workspaceId": "two", "name": "two", "path": "/not-here/two", "layout": {}
    })));
    listing
}

/// An engine as `listing_snapshot` with no workspace yet.
pub(crate) fn empty_listing_snapshot() -> Snapshot {
    Snapshot {
        capabilities: listing_snapshot().capabilities,
        ..Snapshot::default()
    }
}

/// `window`, with a remote machine in view whose engine lists its folders.
pub(crate) fn listing_window(cx: &mut gpui::TestAppContext) -> gpui::Entity<Workbench> {
    let workbench = window(cx, true);
    workbench.update(cx, |this, cx| {
        tell(
            this,
            vec![Event::Connected(listing_snapshot()), runs("linux")],
            cx,
        );
    });
    workbench
}
