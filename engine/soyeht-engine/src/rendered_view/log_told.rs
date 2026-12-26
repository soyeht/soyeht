//! A harness that names its conversation in a log of its own (contract 28, section 3).
//!
//! Antigravity's command line has no hook for the start of a session, and nowhere per launch to
//! put one, but it writes a log of the process (`--log-file`, which Soyeht gives it: a file of
//! this process alone) and the log says which conversation the process creates, resumes or
//! switches to. The conversation is the id in the newest line that says so. Nothing else is read
//! from the log, and the id is checked as a session id, so it can name no path.

use soyeht_platform::fs::OpenOptionsPrivateExt as _;
use soyeht_transcript::is_session_id;
use std::{
    fs::{File, Metadata, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    time::SystemTime,
};

/// The length and modification time of the log at the last read, so an unchanged log is not read
/// and scanned again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Seen {
    len: u64,
    modified: SystemTime,
}

/// How much of the end of a log is read: the newest lines, never the whole file.
const TAIL_BYTES: u64 = 256 * 1024;

/// The most a log may grow to before it is emptied (the conversation it named is already held by
/// the pane, and the next message the harness sends writes it again): a long session must not fill
/// the disk with a file only its tail is read from.
const LOG_CAP_BYTES: u64 = 16 * 1024 * 1024;

/// What the harness's messages say before the id of the conversation the process works on: it
/// creates one, or opens the stream of the one a person resumed or switched to, or sends a message
/// to it. Messages that name a conversation the person only looks at (a list, a detail) are not
/// here.
const MARKERS: &[&str] = &[
    "Created conversation ",
    "Streaming conversation ",
    "Starting conversation update stream for ",
    "Sending user message to conversation ",
];

/// Opens `log` to read, and to empty it when it has grown too much, as a file and nothing else: a
/// link is not followed, and a pipe or a device is refused after it is opened without waiting for a
/// writer (a pipe at the log's path would otherwise hold the step for ever).
fn open(log: &Path) -> io::Result<(File, Metadata)> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open_no_follow(log)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "A harness log is not a file",
        ));
    }
    Ok((file, metadata))
}

/// The conversation the newest message of the log that names one is about. A log that is not there
/// yet, has not changed since `seen`, or says none gives `None`. A log grown past its cap is
/// emptied after it is read, through the handle it was read with.
pub(super) fn conversation(log: &Path, seen: &mut Option<Seen>) -> io::Result<Option<String>> {
    let (mut file, metadata) = match open(log) {
        Ok(opened) => opened,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            *seen = None;
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let length = metadata.len();
    // ignored: a filesystem with no modification time reads the log each time.
    let current = metadata.modified().ok().map(|modified| Seen {
        len: length,
        modified,
    });
    if current.is_some() && current == *seen {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(length.saturating_sub(TAIL_BYTES)))?;
    let mut bytes = Vec::new();
    (&file).take(TAIL_BYTES).read_to_end(&mut bytes)?;
    let found = newest(&String::from_utf8_lossy(&bytes));
    if length > LOG_CAP_BYTES {
        file.set_len(0)?;
        *seen = None;
    } else {
        *seen = current;
    }
    Ok(found)
}

/// The message of a line of the harness's log: what follows the `file.go:123] ` that the logger
/// puts before it, so text a conversation or a person put inside a message is never read as one.
fn message(line: &str) -> Option<&str> {
    let (origin, message) = line.split_once("] ")?;
    let (file, number) = origin.rsplit_once(':')?;
    (file.ends_with(".go")
        && !number.is_empty()
        && number.bytes().all(|byte| byte.is_ascii_digit()))
    .then_some(message)
}

fn newest(text: &str) -> Option<String> {
    text.lines().rev().find_map(|line| {
        let message = message(line)?;
        MARKERS.iter().find_map(|marker| {
            // The id is the whole word after the marker: `a/b` is no id, and is not read as `a`.
            let id = message.strip_prefix(marker)?.split_whitespace().next()?;
            is_session_id(id).then(|| id.to_owned())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "0beada26-af9a-481b-b831-c6130361bea8";
    const B: &str = "d69dd4a4-cdb5-44c7-a77e-6908c76e478c";

    /// The lines the real program wrote (ADR 0194), with the ids replaced.
    fn line(text: &str) -> String {
        format!(
            "ERROR: logging before google.Init: I1220 21:32:33.974442      46 server.go:1153] {text}\n"
        )
    }

    #[test]
    fn the_conversation_is_the_one_the_newest_line_that_names_one_is_about() {
        let created = line(&format!("Created conversation {A}"));
        assert_eq!(newest(&created).as_deref(), Some(A));
        // A person who resumes another conversation, or starts a new one, moves it.
        let resumed = format!("{created}{}", line(&format!("Streaming conversation {B}")));
        assert_eq!(newest(&resumed).as_deref(), Some(B));
        let again = format!("{resumed}{}", line(&format!("Created conversation {A}")));
        assert_eq!(newest(&again).as_deref(), Some(A));
    }

    #[test]
    fn a_line_that_only_looks_at_a_conversation_does_not_move_it() {
        let text = format!(
            "{}{}{}",
            line(&format!("Created conversation {A}")),
            line(&format!(
                "GetConversationDetail: found conversation {B} (active=false)"
            )),
            line("ListConversations returning 14 summaries"),
        );
        assert_eq!(newest(&text).as_deref(), Some(A));
        assert_eq!(
            newest(&line("Starting new conversation (agent=false)")),
            None
        );
    }

    #[test]
    fn only_the_message_of_a_line_counts_never_text_a_message_holds() {
        // The marker inside another message, or in a line with no origin, names nothing.
        let inside = line(&format!("User said: ] Created conversation {A}"));
        assert_eq!(newest(&inside), None);
        let bare = format!("Created conversation {A}\n");
        assert_eq!(newest(&bare), None);
        let other =
            format!("I1220 21:32:33.974442 46 server.go:1] Looked at: Created conversation {A}\n");
        assert_eq!(newest(&other), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_log_that_is_a_link_or_a_pipe_is_refused_and_a_big_one_is_emptied_after_it_is_read() {
        let folder = crate::test_paths::scratch_folder("logkinds");
        let real = folder.join("real.log");
        std::fs::write(&real, line(&format!("Created conversation {A}"))).unwrap();
        let link = folder.join("link.log");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(conversation(&link, &mut None).is_err());
        let pipe = folder.join("pipe.log");
        let made = std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap();
        assert!(made.success());
        // It returns at once: a pipe nobody writes to would hold a blocking open for ever.
        assert!(conversation(&pipe, &mut None).is_err());
        assert_eq!(conversation(&real, &mut None).unwrap().as_deref(), Some(A));
        let big = folder.join("big.log");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(LOG_CAP_BYTES + 1).unwrap();
        assert_eq!(conversation(&big, &mut None).unwrap(), None);
        assert_eq!(std::fs::metadata(&big).unwrap().len(), 0);
    }

    #[test]
    fn what_is_not_a_session_id_names_nothing() {
        for bad in ["../../etc/passwd", "a/b", ""] {
            assert_eq!(newest(&line(&format!("Created conversation {bad}"))), None);
        }
    }

    #[test]
    fn a_log_that_is_not_there_yet_says_none_and_a_long_one_is_read_from_its_end() {
        let folder = crate::test_paths::scratch_folder("logtold");
        let log = folder.join("agy.log");
        assert_eq!(conversation(&log, &mut None).unwrap(), None);
        let filler = line("Language server listening on random port at 49843 for HTTPS (gRPC)");
        let mut text = line(&format!("Created conversation {B}"));
        text.push_str(&filler.repeat((TAIL_BYTES as usize / filler.len()) + 2));
        text.push_str(&line(&format!("Created conversation {A}")));
        std::fs::write(&log, text).unwrap();
        assert_eq!(conversation(&log, &mut None).unwrap().as_deref(), Some(A));
    }

    #[test]
    fn an_unchanged_log_is_not_read_again_until_its_length_or_time_changes() {
        let folder = crate::test_paths::scratch_folder("logskip");
        let log = folder.join("agy.log");
        let first = line(&format!("Created conversation {A}"));
        std::fs::write(&log, &first).unwrap();
        let mut seen = None;
        assert_eq!(conversation(&log, &mut seen).unwrap().as_deref(), Some(A));
        assert!(seen.is_some());
        // Unchanged length and mtime: skipped.
        assert_eq!(conversation(&log, &mut seen).unwrap(), None);
        // Changed length: read again.
        let second = format!("{first}{}", line(&format!("Streaming conversation {B}")));
        std::fs::write(&log, &second).unwrap();
        assert_eq!(conversation(&log, &mut seen).unwrap().as_deref(), Some(B));
        assert_eq!(conversation(&log, &mut seen).unwrap(), None);
    }

    /// A step for a pane whose harness names its conversation in its log (the harness of the step
    /// is any with a decoder: only the log is read before a conversation is known).
    fn step(session: &str, log: &Path) -> super::super::Work {
        super::super::Work {
            source: super::super::source::Record::File(
                soyeht_transcript::harness("registry.claude-acp").unwrap(),
            ),
            session: session.into(),
            epoch: "e".into(),
            reported: None,
            home: None,
            path: None,
            follower: None,
            log: Some(log.to_path_buf()),
            log_seen: None,
        }
    }

    #[test]
    fn a_step_says_the_conversation_the_log_names_when_it_is_not_the_one_it_was_for() {
        let folder = crate::test_paths::scratch_folder("logstep");
        let log = folder.join("agy.log");
        // No log yet, and no conversation: nothing to read.
        let done = step("", &log).run().unwrap();
        assert!(done.logged.is_none() && matches!(done.found, super::super::Found::Nothing));
        std::fs::write(&log, line(&format!("Created conversation {A}"))).unwrap();
        assert_eq!(step("", &log).run().unwrap().logged.as_deref(), Some(A));
        // The conversation the step is for is the one the log names: no change to tell.
        assert!(step(A, &log).run().unwrap().logged.is_none());
        std::fs::write(&log, line(&format!("Streaming conversation {B}"))).unwrap();
        assert_eq!(step(A, &log).run().unwrap().logged.as_deref(), Some(B));
    }
}
