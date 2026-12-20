//! A conversation a harness keeps in a server, read as a listing of its newest messages.
//!
//! The harness's own program prints the listing (`soyeht_process::run`: a deadline and a byte
//! budget, and never under the Core lock). Each step reads the newest messages again, so a message
//! that grew (a call that ended) is seen again; only a message that changed since the last step is
//! decoded. The listing is the server's page: `{"data": [...]}`, the newest message first.

use crate::{
    draft::Decoder,
    tail::{Source, Step},
};
use serde_json::Value;
use soyeht_process::{Limits, Output};
use soyeht_protocol::limits::RENDERED_VIEW_READ_BYTES;
use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    io,
    path::PathBuf,
    process::Command,
    time::Duration,
};

/// The most messages one step reads: the newest.
pub(crate) const NEWEST_MESSAGES: usize = 30;
/// A listing the program does not print within this is a failed step, tried again at the next tick.
const DEADLINE: Duration = Duration::from_secs(8);

/// One conversation being followed through a command. It owns the decoder, so it moves to the
/// thread that steps it and comes back, as a [`Tail`](crate::Tail) does.
pub struct Listing {
    program: PathBuf,
    args: Vec<String>,
    make: fn() -> Box<dyn Decoder>,
    decoder: Box<dyn Decoder>,
    /// The id and a fingerprint of each message of the last step, oldest first.
    seen: Vec<(String, u64)>,
}

impl Listing {
    pub(crate) fn new(program: PathBuf, args: Vec<String>, make: fn() -> Box<dyn Decoder>) -> Self {
        Self {
            program,
            args,
            make,
            decoder: make(),
            seen: Vec::new(),
        }
    }

    /// Runs the command and decodes what changed. A program that is not there is
    /// `io::ErrorKind::NotFound`, as a record that is not there is; any other failure is the
    /// caller's to report.
    pub fn poll(&mut self) -> io::Result<Step> {
        let mut command = Command::new(&self.program);
        command.args(&self.args);
        let limits = Limits::new(DEADLINE, RENDERED_VIEW_READ_BYTES);
        let Output { status, stdout, .. } =
            soyeht_process::run(command, limits).map_err(|error| match error {
                soyeht_process::Error::Spawn { source, .. } => source,
                other => io::Error::other(other),
            })?;
        if !status.success() {
            return Err(io::Error::other(format!("the listing ended with {status}")));
        }
        Ok(self.read(&stdout))
    }

    /// What a listing says that the last one did not: the messages that are new or changed. A
    /// listing that does not follow from the last one (a message that was in it is gone, or none of
    /// them is) means the conversation was rewound or moved far: the step starts again from the
    /// newest messages.
    pub fn read(&mut self, body: &[u8]) -> Step {
        let mut step = Step::default();
        let Ok(page) = serde_json::from_slice::<Value>(body) else {
            step.ignored = 1;
            return step;
        };
        let Some(newest_first) = page["data"].as_array() else {
            step.ignored = 1;
            return step;
        };
        let messages: Vec<&Value> = newest_first.iter().take(NEWEST_MESSAGES).rev().collect();
        let listed: Vec<(String, u64)> = messages
            .iter()
            .map(|message| {
                let id = message["id"].as_str().unwrap_or("").to_owned();
                (id, fingerprint(message))
            })
            .collect();
        if !follows(&self.seen, &listed) {
            step.reset = true;
            self.decoder = (self.make)();
            self.seen.clear();
        }
        if self.seen.is_empty() {
            step.earlier = messages.len() >= NEWEST_MESSAGES;
        }
        let known: BTreeMap<&str, u64> = self
            .seen
            .iter()
            .map(|(id, print)| (id.as_str(), *print))
            .collect();
        for (message, (id, print)) in messages.iter().zip(&listed) {
            if known.get(id.as_str()) == Some(print) {
                continue;
            }
            if !self.decoder.record(0, message, &mut step.drafts) {
                step.ignored += 1;
            }
        }
        self.seen = listed;
        step
    }
}

impl Source for Listing {
    fn poll(&mut self) -> io::Result<Step> {
        Listing::poll(self)
    }
}

/// Whether `listed` can be the listing that came after `seen`: nothing new, or messages added at
/// the end and the last ones changed. The first listing follows anything.
fn follows(seen: &[(String, u64)], listed: &[(String, u64)]) -> bool {
    let Some(first) = listed.first() else {
        return seen.is_empty();
    };
    if seen.is_empty() {
        return true;
    }
    let Some(from) = seen.iter().position(|(id, _)| *id == first.0) else {
        return false;
    };
    seen[from..]
        .iter()
        .all(|(id, _)| listed.iter().any(|(listed_id, _)| listed_id == id))
}

fn fingerprint(message: &Value) -> u64 {
    let mut hasher = DefaultHasher::new();
    message.to_string().hash(&mut hasher);
    hasher.finish()
}
