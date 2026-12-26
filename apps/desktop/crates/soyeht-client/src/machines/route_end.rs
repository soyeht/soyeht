//! Why a route ended, and what the client does about it (contract 22, section 4.5): one reason
//! for every end, from when it ended, the exit status of `ssh` and what `ssh` wrote to standard
//! error. The cases are `contracts/vectors/ssh-route.json`.

use soyeht_protocol::client_policy as policy;

/// What `ssh` wrote that says more than the status does, in the order the rows are tried: the
/// reason, and the texts of OpenSSH that mean it.
const STDERR_RULES: &[(Reason, &[&str])] = &[
    (
        Reason::SshUnusable,
        &["Bad configuration option", "Bad owner or permissions"],
    ),
    // A changed host key comes before a refused sign-in on purpose: `ssh` turns password sign-in
    // off when a host key has changed, so both lines are there and the key is the cause.
    (
        Reason::HostKey,
        &[
            "Host key verification failed",
            "REMOTE HOST IDENTIFICATION HAS CHANGED",
        ],
    ),
    (
        Reason::NeedsLogin,
        &["Permission denied", "Too many authentication failures"],
    ),
];

/// The status `ssh` ends with when it, and not the remote command, failed.
const SSH_FAILED: i32 = 255;

/// Why a route ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The route was up and ended: the machine is not reachable, and is dialled again.
    Ended,
    /// The machine did not answer: dialled again.
    Unreachable,
    /// `ssh` could not sign in without asking the person something.
    NeedsLogin,
    /// `ssh` does not know the host's key, or the key has changed.
    HostKey,
    /// `ssh` is missing, could not start, or stopped on its configuration.
    SshUnusable,
    NotInstalled,
    NotRegistered,
    NotStarted,
    Refused,
    Failed,
    /// The other end is a later version.
    Version,
    NotSoyeht,
    /// This computer has no tailnet address: the paired machine is dialled again when one comes
    /// back (contract 22, section 5).
    NoTailnet,
    /// The engine that answered is not the one the pairing named: dialled again, and only the
    /// paired engine's own refusal stops the route.
    NotPairedEngine,
    /// This computer holds as many connections to the paired machine as it may: dialled again,
    /// because the limit passes when one of them ends.
    ConnectionLimit,
    /// The paired engine refuses this computer's access, or this computer's saved access cannot
    /// check it: the person pairs again.
    Revoked,
}

impl Reason {
    /// The name of the reason in `ssh-route.json` and on the log line: its variant in snake case.
    /// (Written out, some of the names would be spellings of error codes of the wire, which they
    /// are not.)
    pub fn name(self) -> String {
        let mut name = String::new();
        for letter in format!("{self:?}").chars() {
            if letter.is_uppercase() && !name.is_empty() {
                name.push('_');
            }
            name.extend(letter.to_lowercase());
        }
        name
    }

    /// Whether a timer dials again: a lost line is, and so is a paired route that waits for an
    /// address or an engine. Every other reason waits for the person, who sees it with a "Try
    /// again" action, so that a machine whose services are not registered is asked to start them
    /// once and not at every wait.
    pub fn retried_by_timer(self) -> bool {
        matches!(
            self,
            Self::Ended
                | Self::Unreachable
                | Self::NoTailnet
                | Self::NotPairedEngine
                | Self::ConnectionLimit
        )
    }

    /// The words the person sees (`x-clientPolicy`). A route that ended is shown as the machine
    /// not being reachable.
    pub fn text(self) -> &'static str {
        match self {
            Self::Ended | Self::Unreachable => policy::MACHINE_UNREACHABLE,
            Self::NeedsLogin => policy::MACHINE_NEEDS_LOGIN,
            Self::HostKey => policy::MACHINE_HOST_KEY,
            Self::SshUnusable => policy::MACHINE_SSH_UNUSABLE,
            Self::NotInstalled => policy::MACHINE_NOT_INSTALLED,
            Self::NotRegistered => policy::MACHINE_NOT_REGISTERED,
            Self::NotStarted => policy::MACHINE_NOT_STARTED,
            Self::Refused => policy::MACHINE_REFUSED,
            Self::Failed => policy::MACHINE_FAILED,
            Self::Version => policy::MACHINE_VERSION,
            Self::NotSoyeht => policy::MACHINE_NOT_SOYEHT,
            Self::NoTailnet => policy::MACHINE_NO_TAILNET,
            Self::NotPairedEngine => policy::MACHINE_NOT_PAIRED_ENGINE,
            Self::ConnectionLimit => policy::DEVICE_CONNECTION_LIMIT,
            Self::Revoked => policy::MACHINE_REVOKED,
        }
    }
}

/// How `ssh` ended.
#[derive(Debug, Clone, Copy)]
pub struct Exit<'a> {
    /// The bridge's greeting was read before it ended.
    pub greeted: bool,
    /// `ssh` started at all.
    pub spawned: bool,
    /// Its status, or none when a signal ended it.
    pub status: Option<i32>,
    /// The client ended it (no greeting in time, or the application stopped): the status of a
    /// program that was killed is a signal on Unix and an ordinary code on Windows, so it is not
    /// read.
    pub ended_by_client: bool,
    /// What it wrote to standard error before the greeting, up to `bridgeStderrBytes`.
    pub stderr: &'a str,
}

impl Exit<'_> {
    /// The one reason for this end: the rows of the table of section 4.5, from the top.
    pub fn reason(&self) -> Reason {
        if !self.spawned {
            return Reason::SshUnusable;
        }
        if self.greeted {
            return Reason::Ended;
        }
        if self.ended_by_client {
            return Reason::Unreachable;
        }
        match self.status {
            Some(127 | 126) => Reason::NotInstalled,
            Some(5) => Reason::NotRegistered,
            Some(6 | 3) => Reason::NotStarted,
            Some(4) => Reason::Refused,
            Some(1) => Reason::Failed,
            Some(SSH_FAILED) => self.ssh_failure(),
            None => Reason::Unreachable,
            Some(_) => Reason::NotSoyeht,
        }
    }

    fn ssh_failure(&self) -> Reason {
        STDERR_RULES
            .iter()
            .find(|(_, texts)| texts.iter().any(|text| self.stderr.contains(text)))
            .map_or(Reason::Unreachable, |(reason, _)| *reason)
    }

    /// The kind of the bridge's own log line, when it wrote one (`soyeht connect` writes exactly
    /// one line to standard error when it fails).
    pub fn bridge_kind(&self) -> Option<String> {
        self.stderr.lines().find_map(|line| {
            let line: serde_json::Value = serde_json::from_str(line).ok()?;
            (line["event"] == "cli.connect_failed")
                .then(|| line["kind"].as_str().map(str::to_owned))
                .flatten()
        })
    }
}

/// The names of the reasons in `all` that a timer dials again, in order, as the vectors list them.
#[cfg(test)]
pub(crate) fn retried_names(all: &[Reason]) -> Vec<String> {
    sorted(
        all.iter()
            .filter(|reason| reason.retried_by_timer())
            .map(|reason| reason.name())
            .collect(),
    )
}

/// `names`, in order.
#[cfg(test)]
pub(crate) fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort_unstable();
    names
}
