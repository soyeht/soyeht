use super::*;
use crate::{
    core::Core,
    core_lock,
    outbox::{self, CloseReason, Outbox, Receiver},
    ports::StorePort,
};
use serde_json::json;
use soyeht_protocol::{frame::Frame, method};
use std::sync::{Arc, Mutex};

fn told(text: &str) -> Frame {
    Frame::Json(text.into())
}

fn printed() -> Frame {
    Frame::Terminal {
        pane_ref: 1,
        generation: 1,
        offset: 0,
        bytes: b"output".to_vec(),
    }
}

/// The frames the writer gets now, by their text; a terminal's bytes are `output`.
async fn written(receiver: &mut Receiver) -> Vec<String> {
    let mut frames = Vec::new();
    // The queue answers at once or waits for a commit: no time has to pass.
    while let std::task::Poll::Ready(packet) = futures_util::poll!(std::pin::pin!(receiver.next()))
    {
        frames.push(match packet.unwrap().unwrap().frame {
            Frame::Json(bytes) | Frame::Terminal { bytes, .. } => String::from_utf8(bytes).unwrap(),
            Frame::Attachment { .. } => "attachment".into(),
        });
    }
    frames
}

fn connection() -> (Marks, Outbox, Receiver) {
    let marks = Marks::of_a_new_engine();
    let (outbox, receiver) = outbox::channel_of(marks.clone());
    (marks, outbox, receiver)
}

#[tokio::test]
async fn what_the_engine_tells_waits_for_its_commit_and_a_terminal_does_not() {
    let (marks, outbox, mut receiver) = connection();
    let before = marks.now();
    outbox.send(told("old"));
    let mark = marks.commit_undurable();
    // An answer of a hold before the commit does not wait for it.
    outbox.send_answer(told("read"), method::ENGINE_STATUS, before);
    outbox.send(told("event"));
    outbox.send_answer(told("answer"), method::PANE_RENAME, mark);
    outbox.send(printed());

    assert_eq!(written(&mut receiver).await, ["old", "read", "output"]);
    outbox.send(printed());
    assert_eq!(written(&mut receiver).await, ["output"]);
    marks.flush();
    assert_eq!(written(&mut receiver).await, ["event", "answer"]);

    // With nothing before it that waits.
    outbox.send_answer(told("alone"), method::PANE_RENAME, marks.commit_undurable());
    assert!(written(&mut receiver).await.is_empty());
    marks.flush();
    assert_eq!(written(&mut receiver).await, ["alone"]);
}

/// The answer goes behind the bytes of its attachment, in the queue of the terminals.
#[tokio::test]
async fn an_answer_in_the_queue_of_the_terminals_holds_back_no_terminal_and_keeps_its_parts_in_order()
 {
    let (marks, outbox, mut receiver) = connection();
    let wait = outbox.wait_for(marks.commit_undurable());
    outbox.send_ordered(told("part"), wait);
    outbox.send(printed());
    outbox.send_ordered_answer(told("answer"), method::WEB_SCREENSHOT, wait);

    assert_eq!(written(&mut receiver).await, ["output"]);
    marks.flush();
    assert_eq!(written(&mut receiver).await, ["part", "answer"]);
}

#[tokio::test]
async fn a_page_of_a_snapshot_waits_for_what_it_saw() {
    let (marks, outbox, mut receiver) = connection();
    let mark = marks.commit_undurable();
    let page = tokio::spawn(async move { outbox.write_page(told("page"), mark).await });
    tokio::task::yield_now().await;
    assert!(written(&mut receiver).await.is_empty());
    marks.flush();
    let mut packet = receiver.next().await.unwrap().unwrap();
    packet.written();
    page.await.unwrap().unwrap();
}

/// A close does not wait for a commit, and what waits then is not sent.
#[tokio::test]
async fn a_connection_that_closes_drops_what_waits() {
    let (marks, outbox, mut receiver) = connection();
    marks.commit_undurable();
    outbox.send(told("event"));
    assert!(written(&mut receiver).await.is_empty());
    assert_ne!(outbox.queued(), 0);
    outbox.close(CloseReason::ServerShutdown);
    assert!(receiver.next().await.unwrap().is_none());
    assert_eq!(outbox.queued(), 0);
}

fn engine() -> (Arc<Mutex<Core>>, std::path::PathBuf) {
    let directory = std::env::temp_dir().join(format!("soyeht-marks-{}", uuid::Uuid::new_v4()));
    let core = Core::open(&directory).unwrap();
    (Arc::new(Mutex::new(core)), directory)
}

/// The commits that the hold which runs `change` adds, as the next hold counts them.
fn commits_of(core: &Arc<Mutex<Core>>, change: impl FnOnce(&mut Core)) -> u64 {
    let before = core_lock::lock(core, "before").unwrap().marks().now();
    change(&mut core_lock::lock(core, "change").unwrap());
    let core = core_lock::lock(core, "after").unwrap();
    assert!(core.marks().wait_for(core.marks().now()).is_over());
    core.marks().now().0 - before.0
}

fn change(core: &mut Core, key: &str, fails: bool) {
    let changed = StorePort::mutate(&mut core.store, "test", key, "seed", |_| {
        if fails {
            return Err(soyeht_store::Error::EventParametersNotObject);
        }
        Ok((json!({}), Vec::new()))
    });
    assert_eq!(changed.is_err(), fails);
}

#[test]
fn a_commit_raises_the_mark_and_a_read_or_a_change_that_failed_does_not() {
    let (core, directory) = engine();
    assert_eq!(commits_of(&core, |core| change(core, "one", false)), 1);
    let outside_a_transaction = |core: &mut Core| {
        core.store.metadata_or_insert("mark-test", "1").unwrap();
    };
    assert_eq!(commits_of(&core, outside_a_transaction), 1);
    let two = |core: &mut Core| {
        change(core, "two", false);
        change(core, "three", false);
    };
    assert_eq!(commits_of(&core, two), 2);
    assert_eq!(commits_of(&core, |core| change(core, "four", true)), 0);
    let read = |core: &mut Core| drop(core.store.workspaces().unwrap());
    assert_eq!(commits_of(&core, read), 0);
    drop(core);
    std::fs::remove_dir_all(directory).unwrap();
}

/// What a hold sends takes the commits the hold made so far, and its answer all of them. With
/// `synchronous=FULL` neither has anything to wait for.
#[tokio::test]
async fn a_frame_and_an_answer_have_the_mark_of_their_moment_and_wait_for_nothing() {
    let (core, directory) = engine();
    let hold = core_lock::with_mark(&core, "test", |core| {
        let first = core.marks().now();
        change(core, "one", false);
        let second = core.marks().now();
        assert!(core.marks().wait_for(second).is_over());
        change(core, "two", false);
        Ok((first, second))
    });
    let (moments, mark) = hold.await;
    let (first, second) = moments.unwrap();
    assert_eq!((second.0 - first.0, mark.0 - second.0), (1, 1));
    let refused = core_lock::with_mark(&core, "test", |core| -> crate::errors::Result<()> {
        change(core, "three", false);
        Err(crate::errors::invalid("refused after a commit"))
    });
    let (refused, after) = refused.await;
    assert!(refused.is_err());
    assert_eq!(after.0 - mark.0, 1, "an error tells of its commits too");
    crate::test_paths::remove_after(core, directory);
}

/// The files whose code may say that something waits for no commit, or begin a count of commits, how
/// often each does, and for what. Anything else that leaves without a mark would leave too early once
/// commits are flushed after they are made, and no other test could see it today. It reads the text:
/// a use through another name (`use Mark as M`) gets past it.
const WITHOUT_A_MARK: [(&str, usize, &str); 3] = [
    ("core.rs", 1, "the engine's own count begins here"),
    ("core_lock.rs", 2, "a hold that never began made no commit"),
    (
        "outbox.rs",
        5,
        "a terminal's bytes, the error of a queue that is full, an empty place in the queue, and the \
         queue of a unit test",
    ),
];

#[test]
fn only_the_files_that_say_why_send_something_without_a_mark() {
    let sources = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut without = Vec::new();
    let mut folders = vec![sources.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            if path.is_dir() {
                folders.push(path);
            } else if !name.ends_with("tests.rs") && !path.iter().any(|part| part == "tests") {
                let text = std::fs::read_to_string(&path).unwrap();
                let (code, _) = text.split_once("\nmod tests {").unwrap_or((&text, ""));
                let words = ["Mark::NONE", "Wait::NONE", "Marks::of_a_new_engine("];
                let uses: usize = words.iter().map(|word| code.matches(word).count()).sum();
                if uses > 0 {
                    let file = path.strip_prefix(&sources).unwrap();
                    without.push((file.to_str().unwrap().replace('\\', "/"), uses));
                }
            }
        }
    }
    without.sort();
    without.retain(|(file, _)| file != "commit_marks.rs");
    let listed = WITHOUT_A_MARK.map(|(file, uses, _)| (file.to_owned(), uses));
    assert_eq!(without, listed);
}
