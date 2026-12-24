//! Lists the engine hands over in pages, read to the end.

use crate::tasks::TaskUpdate;
use crate::{Event, Result, commands, rpc::Rpc};
use soyeht_protocol::{
    HarnessListParams, PaneQueueListParams, PaneQueueListResult, Request, TaskListParams,
    TaskListResult, client_policy,
};

/// Reads a list from its first page on: `page` reads the one at a cursor and says where the next
/// one starts. The read ends at the last page, or once `enough` items are held. A page that fails
/// ends it with the error alone, so a list is never taken half-read for a whole one.
fn every_page<T>(
    enough: usize,
    mut page: impl FnMut(Option<String>) -> Result<(Vec<T>, Option<String>)>,
) -> Result<Vec<T>> {
    let (mut items, mut cursor) = (Vec::new(), None);
    loop {
        let (more, next) = page(cursor.take())?;
        items.extend(more);
        cursor = next;
        if cursor.is_none() || items.len() >= enough {
            return Ok(items);
        }
    }
}

/// Every message waiting for an agent pane, and whether its queue is paused.
pub(crate) fn queue(rpc: &Rpc, pane_id: &str) -> Result<Event> {
    let mut paused = false;
    let items = every_page(client_policy::CAPS_WAITING_MESSAGES, |cursor| {
        let page: PaneQueueListResult =
            serde_json::from_value(rpc.call(&Request::PaneQueueList(PaneQueueListParams {
                pane_id: pane_id.to_owned(),
                cursor,
                limit: Some(client_policy::PAGE_SIZE_QUEUE),
            }))?)?;
        paused = page.paused.unwrap_or(false);
        Ok((page.items, page.next_cursor))
    })?;
    Ok(Event::Queue {
        pane_id: pane_id.to_owned(),
        items,
        paused,
    })
}

/// Every task of a workspace.
pub(crate) fn tasks(rpc: &Rpc, workspace_id: &str) -> Result<Event> {
    let tasks = every_page(usize::MAX, |cursor| {
        let page: TaskListResult =
            serde_json::from_value(rpc.call(&Request::TaskList(TaskListParams {
                workspace_id: workspace_id.to_owned(),
                state: None,
                limit: client_policy::PAGE_SIZE_TASKS,
                cursor,
            }))?)?;
        Ok((page.items, page.next_cursor))
    })?;
    Ok(Event::Task(TaskUpdate::Workspace {
        workspace_id: workspace_id.to_owned(),
        tasks,
    }))
}

/// Every harness the engine lists. `rescan` has the engine read the machine's environment again,
/// which is asked with the first page only, as the Mac client does.
pub(crate) fn harnesses(rpc: &Rpc, rescan: bool) -> Result<Event> {
    let harnesses = every_page(usize::MAX, |cursor| {
        commands::harness_page(rpc.call(&Request::HarnessList(HarnessListParams {
            rescan: (rescan && cursor.is_none()).then_some(true),
            cursor,
            limit: Some(client_policy::PAGE_SIZE_HARNESSES),
        }))?)
    })?;
    Ok(Event::Harnesses(harnesses))
}
