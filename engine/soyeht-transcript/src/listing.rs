//! A conversation a harness keeps in a server, read as a listing of its newest messages.
//!
//! The harness's own program prints the listing (`soyeht_process::run`: a deadline and a byte
//! budget, and never under the Core lock), started with only the environment the follower was
//! given, in the harness's folder. Each step reads the newest messages again, so a message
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
    ffi::OsString,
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
    /// The whole environment the program starts with.
    environment: BTreeMap<OsString, OsString>,
    /// The folder the harness runs in, which the program is run in while it is there.
    folder: PathBuf,
    session: String,
    /// The program's arguments that print the newest `limit` messages of `session`.
    args: fn(session: &str, limit: usize) -> Vec<String>,
    /// How many of the newest messages a step asks for: halved when a page is too big.
    limit: usize,
    make: fn() -> Box<dyn Decoder>,
    decoder: Box<dyn Decoder>,
    /// The id and a fingerprint of each message of the last step, oldest first.
    seen: Vec<(String, u64)>,
    /// The ids of the items each message gave the view.
    items: BTreeMap<String, Vec<String>>,
    /// The last body was not a listing, and the step said so: it is said once, not at every poll.
    malformed: bool,
}

impl Listing {
    pub(crate) fn new(
        program: PathBuf,
        environment: BTreeMap<OsString, OsString>,
        folder: PathBuf,
        session: &str,
        args: fn(session: &str, limit: usize) -> Vec<String>,
        make: fn() -> Box<dyn Decoder>,
    ) -> Self {
        Self {
            program,
            environment,
            folder,
            session: session.to_owned(),
            args,
            limit: NEWEST_MESSAGES,
            make,
            decoder: make(),
            seen: Vec::new(),
            items: BTreeMap::new(),
            malformed: false,
        }
    }

    /// Runs the command and decodes what changed. A session the server does not know yet (HTTP
    /// 404) is `io::ErrorKind::NotFound`, as a record that is not there is, and a program that is
    /// not there is `io::ErrorKind::Unsupported`: nothing can read the conversation. A server that
    /// cannot answer now (HTTP 429 or 5xx, as while it starts) is `io::ErrorKind::WouldBlock`: the
    /// view stays as it was and is asked for again. Any other failure is the caller's to report.
    pub fn poll(&mut self) -> io::Result<Step> {
        let deadline = Instant::now() + DEADLINE;
        loop {
            let mut command = Command::new(&self.program);
            command
                .args((self.args)(&self.session, self.limit))
                .env_clear()
                .envs(&self.environment);
            // A folder that is gone is let be: the server holds a session whatever folder it is
            // asked for from, and a program cannot be started in a folder that is not there.
            if self.folder.is_dir() {
                command.current_dir(&self.folder);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let limits = Limits::new(left, RENDERED_VIEW_READ_BYTES);
            match soyeht_process::run(command, limits) {
                Ok(Output {
                    status,
                    stdout,
                    stderr,
                }) => {
                    if status.success() {
                        return Ok(self.read(&stdout));
                    }
                    return failed(&status.to_string(), &stderr);
                }
                // The page is too big for the budget: ask for half as many messages, and keep that.
                Err(Error::OutputTooLarge { .. }) if self.limit > 1 => self.limit /= 2,
                Err(Error::Spawn { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "the program that reads the conversation is not there",
                    ));
                }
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
        let mut starts_again = !follows(&self.seen, &listed);
        loop {
            if starts_again {
                step = Step {
                    reset: true,
                    ..Step::default()
                };
                self.decoder = (self.make)();
                self.seen.clear();
                self.items.clear();
            }
            if self.seen.is_empty() {
                step.earlier = messages.len() >= self.limit;
            }
            // A message that is not the newest and gained an item the view does not have yet would
            // draw it after the messages that came later: the view starts again from the listing,
            // which has them in their places.
            if self.decode_changed(&messages, &listed, &mut step) && !starts_again {
                starts_again = true;
                continue;
            }
            break;
        }
        self.seen = listed;
        step
    }

    /// Decodes the messages that are new or changed since the last step into `step`. True when a
    /// message other than the newest gave an item it had not given before, or any message lost an
    /// item it gave before.
    fn decode_changed(
        &mut self,
        messages: &[&Value],
        listed: &[(String, u64)],
        step: &mut Step,
    ) -> bool {
        let known: BTreeMap<&str, u64> = self
            .seen
            .iter()
            .map(|(id, print)| (id.as_str(), *print))
            .collect();
        let mut regrown = false;
        let mut now = BTreeMap::new();
        for (index, (message, (id, print))) in messages.iter().zip(listed).enumerate() {
            if known.get(id.as_str()) == Some(print) {
                continue;
            }
            let from = step.drafts.len();
            if !self.decoder.record(0, message, &mut step.drafts) {
                step.ignored += 1;
            }
            let given: Vec<String> = step.drafts[from..]
                .iter()
                .filter_map(|draft| draft.item_id().map(str::to_owned))
                .collect();
            let before = self.items.get(id);
            let added_early = index + 1 < messages.len()
                && before.is_some_and(|before| given.iter().any(|item| !before.contains(item)));
            let removed =
                before.is_some_and(|before| before.iter().any(|item| !given.contains(item)));
            regrown |= added_early || removed;
            now.insert(id.clone(), given);
        }
        let listed_ids: Vec<&str> = listed.iter().map(|(id, _)| id.as_str()).collect();
        self.items.retain(|id, _| listed_ids.contains(&id.as_str()));
        self.items.extend(now);
        regrown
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
        Some(429 | 500..=599) => Err(io::ErrorKind::WouldBlock.into()),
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

pub(crate) fn fingerprint(message: &Value) -> u64 {
    let mut hasher = DefaultHasher::new();
    message.to_string().hash(&mut hasher);
    hasher.finish()
}
