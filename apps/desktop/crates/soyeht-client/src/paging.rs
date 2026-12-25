//! Lists the engine hands over in pages, read to the end.

use crate::tasks::TaskUpdate;
use crate::{Error, Event, Result, commands, rpc::Rpc};
use soyeht_protocol::{
    ErrorKind, HarnessListParams, PaneQueueListParams, PaneQueueListResult, Request,
    TaskListParams, TaskListResult, client_policy,
};
use std::collections::HashSet;

/// Reads a list from its first page on: `page` reads the one at a cursor and says where the next
/// one starts. The read ends at the last page, or once `enough` items are held. A page that fails
/// ends it with the error alone, so a list is never taken half-read for a whole one. So does a
/// page that names one already read as the next one: the list would be read for ever.
fn every_page<T>(
    enough: usize,
    mut page: impl FnMut(Option<String>) -> Result<(Vec<T>, Option<String>)>,
) -> Result<Vec<T>> {
    let (mut items, mut cursor, mut named) = (Vec::new(), None, HashSet::new());
    loop {
        let (more, next) = page(cursor.take())?;
        items.extend(more);
        match next {
            Some(next) if items.len() < enough => {
                if !named.insert(next.clone()) {
                    return Err(Error::Invalid(
                        "a list names a page already read as the next one",
                    ));
                }
                cursor = Some(next);
            }
            _ => return Ok(items),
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
    match harness_list(rpc, rescan) {
        // The engine refuses a later page of a list that changed since the first one. It is read
        // once more from the first page; the environment it just read is not read again.
        Err(Error::Remote(refusal)) if refusal.data.kind == ErrorKind::ResyncRequired => {
            harness_list(rpc, false)
        }
        read => read,
    }
}

fn harness_list(rpc: &Rpc, rescan: bool) -> Result<Event> {
    let mut environment_issue = None;
    let harnesses = every_page(usize::MAX, |cursor| {
        let (items, next, issue) =
            commands::harness_page(rpc.call(&Request::HarnessList(HarnessListParams {
                rescan: (rescan && cursor.is_none()).then_some(true),
                cursor,
                limit: Some(client_policy::PAGE_SIZE_HARNESSES),
            }))?)?;
        environment_issue = environment_issue.take().or(issue);
        Ok((items, next))
    })?;
    Ok(Event::Harnesses(harnesses, environment_issue))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_leads_back_to_one_already_read_ends_the_read() {
        let mut reads = 0;
        // "c2" and "c3" name each other; the fifth read ends it, so a reader that goes round
        // fails this test instead of never ending.
        let read = every_page(usize::MAX, |cursor| {
            reads += 1;
            let next = match cursor.as_deref() {
                Some("c2") => "c3",
                _ => "c2",
            };
            Ok((vec![reads], (reads < 5).then(|| next.to_owned())))
        });
        assert!(matches!(read, Err(Error::Invalid(_))), "got {read:?}");
        assert_eq!(reads, 3);
    }

    #[test]
    fn a_page_that_names_itself_as_the_next_one_ends_the_read() {
        let mut reads = 0;
        // An engine that names "c2" for ever; the fifth read ends it, so a reader that goes on
        // past the repeat fails this test instead of never ending.
        let read = every_page(usize::MAX, |_| {
            reads += 1;
            Ok((vec![reads], (reads < 5).then(|| "c2".to_owned())))
        });
        assert!(matches!(read, Err(Error::Invalid(_))), "got {read:?}");
        assert_eq!(reads, 2);
    }
}
