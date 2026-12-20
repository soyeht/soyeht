//! A conversation a harness keeps in a server, read as a listing of its newest messages.
//!
//! The harness's own program prints the listing (`soyeht_process::run`: a deadline and a byte
//! budget, and never under the Core lock). Each step reads the newest messages again, so a message
//! that grew (a call that ended) is seen again; only a message that changed since the last step is
//! decoded. The listing is the server's page: `{"data": [...]}`, the newest message first. A page
//! too big for the byte budget is asked again for half as many messages, and the smaller number is
//! kept.

use crate::{
    draft::Decoder,
    tail::{Source, Step},
};
use serde_json::Value;
use soyeht_process::{Error, Limits, Output};
use soyeht_protocol::limits::RENDERED_VIEW_READ_BYTES;
use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    io,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

/// The most messages one step reads: the newest.
const NEWEST_MESSAGES: usize = 30;
/// A listing the program does not print within this (all the tries of a step together) is a failed
/// step, tried again at the next tick.
const DEADLINE: Duration = Duration::from_secs(8);

/// One conversation being followed through a command. It owns the decoder, so it moves to the
/// thread that steps it and comes back, as a [`Tail`](crate::Tail) does.
pub struct Listing {
    program: PathBuf,
    session: String,
    /// The program's arguments that print the newest `limit` messages of `session`.
    args: fn(session: &str, limit: usize) -> Vec<String>,
    /// How many of the newest messages a step asks for: halved when a page is too big.
    limit: usize,
    make: fn() -> Box<dyn Decoder>,
    decoder: Box<dyn Decoder>,
    /// The id and a fingerprint of each message of the last step, oldest first.
    seen: Vec<(String, u64)>,
    /// The last body was not a listing, and the step said so: it is said once, not at every poll.
    malformed: bool,
}

impl Listing {
    pub(crate) fn new(
        program: PathBuf,
        session: &str,
        args: fn(session: &str, limit: usize) -> Vec<String>,
        make: fn() -> Box<dyn Decoder>,
    ) -> Self {
        Self {
            program,
            session: session.to_owned(),
            args,
            limit: NEWEST_MESSAGES,
            make,
            decoder: make(),
            seen: Vec::new(),
            malformed: false,
        }
    }

    /// Runs the command and decodes what changed. A program that is not there, and a session the
    /// server does not know yet (HTTP 404), are `io::ErrorKind::NotFound`, as a record that is not
    /// there is. A server that cannot answer now (HTTP 429 or 5xx, as while it starts) gives an
    /// empty step, so the view keeps what it held and the next tick asks again. Any other failure
    /// is the caller's to report.
    pub fn poll(&mut self) -> io::Result<Step> {
        let deadline = Instant::now() + DEADLINE;
        loop {
            let mut command = Command::new(&self.program);
            command.args((self.args)(&self.session, self.limit));
            let left = deadline.saturating_duration_since(Instant::now());
            let limits = Limits::new(left, RENDERED_VIEW_READ_BYTES);
            match soyeht_process::run(command, limits) {
                Ok(Output {
                    status,
                    stdout,
                    stderr,
                }) => {
                    if status.success() {
                        let mut step = self.read(&stdout);
                        step.earlier |= self.limit < NEWEST_MESSAGES;
                        return Ok(step);
                    }
                    return failed(&status.to_string(), &stderr);
                }
                // The page is too big for the budget: ask for half as many messages, and keep that.
                Err(Error::OutputTooLarge { .. }) if self.limit > 1 => self.limit /= 2,
                Err(Error::Spawn { source, .. }) => return Err(source),
                Err(other) => return Err(io::Error::other(other)),
            }
        }
    }

    /// What a listing says that the last one did not: the messages that are new or changed. A
    /// listing that does not follow from the last one (a message that was in it is gone, or none of
    /// them is) means the conversation was rewound or moved far: the step starts again from the
    /// newest messages.
    pub fn read(&mut self, body: &[u8]) -> Step {
        let mut step = Step::default();
        let Ok(page) = serde_json::from_slice::<Value>(body) else {
            return self.not_a_listing(step);
        };
        let Some(newest_first) = page["data"].as_array() else {
            return self.not_a_listing(step);
        };
        self.malformed = false;
        let messages: Vec<&Value> = newest_first.iter().take(self.limit).rev().collect();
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
            step.earlier = messages.len() >= self.limit;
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

impl Listing {
    /// An answer that is not a listing. It is counted once for as long as the answers are not
    /// listings, not at every poll.
    fn not_a_listing(&mut self, mut step: Step) -> Step {
        step.ignored = u32::from(!self.malformed);
        self.malformed = true;
        step
    }
}

impl Source for Listing {
    fn poll(&mut self) -> io::Result<Step> {
        Listing::poll(self)
    }
}

/// A program that ended with a failure: what its error output says of the HTTP answer (the first
/// line is `HTTP <code> <reason>`) tells a session that is not there yet and a server that cannot
/// answer now from a failure to report.
fn failed(status: &str, stderr: &[u8]) -> io::Result<Step> {
    let text = String::from_utf8_lossy(stderr);
    let code = text
        .lines()
        .find_map(|line| line.strip_prefix("HTTP "))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|code| code.parse::<u16>().ok());
    match code {
        Some(404) => Err(io::ErrorKind::NotFound.into()),
        Some(429 | 500..=599) => Ok(Step::default()),
        _ => Err(io::Error::other(format!("the listing ended with {status}"))),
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
