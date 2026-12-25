//! The hooks of the engine integration tests and the end-to-end suite (ADR 0091).
//!
//! Compiled only with the `test-hooks` feature, and installed only by `soyeht-engine-test`.
//! A test steers the running engine by dropping a marker file in its data directory, or by
//! setting an environment variable before it starts. No shipped engine contains this module,
//! so no file or variable changes how it behaves.

use crate::{
    core::Core,
    editor::{
        FileSystemPort,
        interfered_files::{InterferedFiles, Interference},
    },
    errors,
    hooks::{Hooks, days_in_seconds},
    model::RunningPane,
    pairing_approval::Approval,
    pairing_peers::PairingPeers,
    ports::{PortScanError, PortScanObservation, PortScanPort, SupervisorPort},
    usage::FixtureHost,
};
mod avatar_packages;
mod peers;
mod session_layout;
mod wake_lock;
pub use peers::{
    FIXTURE_COMPUTER_NODE, FIXTURE_NODE_KEY, FIXTURE_PHONE_ADDRESS, FIXTURE_PHONE_NODE,
    FIXTURE_TAILNET, FixturePeers, fixture_identity, fixture_node_name,
};
use soyeht_ink::Recognizer;
use soyeht_ptyd::wire::Request;
use soyeht_store::segments::Record;
use soyeht_usage::host::Host;
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Fails the poll of the agent pane named in the file.
const FAIL_AGENT_POLL: &str = "test-fail-agent-poll";
/// Closes the polled agent's process before its poll, once; the file is removed.
const DROP_AGENT_BEFORE_POLL: &str = "test-drop-current-agent-before-poll";
/// Appends one gap to the candidate's screen just before a harness switch commits.
const ADVANCE_SCREEN_BEFORE_SWITCH: &str = "test-advance-screen-before-harness-switch-commit";
/// The time of every harness switch is over while this file exists.
const SWITCH_TIME_IS_OVER: &str = "test-harness-switch-time-is-over";
/// Makes closing the process a harness switch retired fail.
const FAIL_OLD_CLOSE: &str = "test-fail-harness-switch-old-close";
/// Makes the stand-in avatar builder say the face models are not installed while it holds `missing`
/// (its install writes `installed` into it).
const AVATAR_MODELS: &str = "test-avatar-models";
/// Makes the stand-in avatar builder wait at its install and at its third picture while it exists.
const AVATAR_HOLD: &str = "test-avatar-hold";
/// Makes the stand-in avatar builder fail the making of the pictures with the kind it holds.
const AVATAR_FACE_FAIL: &str = "test-avatar-face-fail";
/// Milliseconds the second read of a move's commit waits before it reads the folder.
const MOVE_COMMIT_DELAY: &str = "test-move-commit-delay-ms";
/// Starting the second read of a move's commit fails while this file exists.
const FAIL_MOVE_COMMIT_START: &str = "test-fail-move-commit-start";
/// Milliseconds the packing of a move waits before it reads the folder.
const MOVE_PACK_DELAY: &str = "test-move-pack-delay-ms";
/// Milliseconds the last step of an arrival waits before it writes the work in the worktree.
const MOVE_FILES_DELAY: &str = "test-move-files-delay-ms";
/// Written when the last step of an arrival starts to wait, so a test knows what was recorded.
const MOVE_FILES_REACHED: &str = "test-move-files-reached";
/// Storing a move's arrival fails while this file exists.
const FAIL_MOVE_ARRIVAL: &str = "test-fail-move-arrival";
/// Milliseconds a harness may take to load a session a move placed.
const PLACED_SESSION_LOAD: &str = "test-placed-session-load-ms";
/// A move may clone an origin that is a path while this file exists.
const CLONE_LOCAL_ORIGINS: &str = "test-clone-local-origins";
/// Milliseconds a clone that is whole waits before it takes the project's name.
const MOVE_CLONE_DELAY: &str = "test-move-clone-delay-ms";
/// Written when that wait starts: git has exited, so a test can stop the engine.
const MOVE_CLONE_REACHED: &str = "test-move-clone-reached";
/// While it exists, `pane.view.say` waits before its paste.
const SAY_HOLD_BEFORE_PASTE: &str = "test-say-hold-before-paste";
/// While it exists, `pane.view.say` waits after its paste, before it checks for its Enter.
const SAY_HOLD_AFTER_PASTE: &str = "test-say-hold-after-paste";
const MOVE_PUSH_DELAY: &str = "test-move-push-delay-ms";
/// Where the test agent keeps its sessions: the declaration `session_layout::of` reads.
const SESSION_LAYOUT: &str = "test-session-layout";
/// The folder the harnesses' records are looked for in: the path this file holds.
const RECORD_HOME: &str = "test-record-home";
/// An administrator manages the servers of Claude Code while this file exists.
const CLAUDE_MANAGED_SERVERS: &str = "test-claude-managed-servers";
/// Holds the request whose method this file names at its disk work, until the file is gone.
const HOLD_DISK_WORK: &str = "test-hold-disk-work";
/// Milliseconds the files of a message may take.
const PROMPT_FILES_WAIT: &str = "test-prompt-files-wait-ms";
/// Has a line for each request held there until one goes on, so a test knows they got there and
/// are there still.
const DISK_WORK_HELD: &str = "test-disk-work-held";
/// The line of a request whose thread holds the Core lock while it does its disk work: it is not held
/// there, for nobody could be served meanwhile, and the file stays.
const HELD_UNDER_THE_LOCK: &[u8] = b"under the lock\n";
/// The line a request adds there when it went on because it was held for too long, not because the
/// test let it go. The file then stays.
const HOLD_GIVEN_UP: &[u8] = b"given up\n";
/// How long a held request waits for the marker to go: a test that fails does not hold the engine
/// for ever. It stays under the deadline of the request's `Offload`.
const HOLD_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);
/// Recording what an arrival's step made fails when this file holds the step's name (`branch` or
/// `worktree`).
const FAIL_MOVE_RECORD: &str = "test-fail-move-record";
/// Seconds a committed move's lease runs before a forced release is allowed.
const MOVE_LEASE: &str = "test-move-lease-sec";
/// Seconds a target's `receiving` or `received` move waits for a request before it expires.
const MOVE_IDLE: &str = "test-move-idle-sec";
/// Seconds a target's `arrived` move waits to be started before it expires.
const MOVE_STAGE: &str = "test-move-stage-sec";
/// Holds the editor's autosaves.
const PAUSE_EDITOR_AUTOSAVE: &str = "test-pause-editor-autosave";
/// Milliseconds a language server that nothing needs stays running.
const LANGUAGE_IDLE_GRACE: &str = "test-language-idle-grace-ms";
/// Holds the writes to language servers while it exists: they stay unconfirmed.
const HOLD_LANGUAGE_WRITES: &str = "test-hold-language-writes";
/// While this marker exists every local client counts as the signed Mac app.
const ATTEST_LOCAL_UI: &str = "test-attest-local-ui";
/// Holds the way a pairing is approved (`signed-app`, `persons-code`, `refused` or `system`) in place
/// of the signed app's rule, which a test engine follows with no marker.
const PAIRING_APPROVAL: &str = "test-pairing-approval";
/// While this marker exists the pairing rules see every connection from the network as the
/// fixture phone's (see [`FixturePeers::phone`]); its text may say `whois-down` (Tailscale cannot
/// be asked) or `same-node` (Tailscale says the phone is this computer).
const PAIRING_PEERS: &str = "test-pairing-peers";
/// Names the directory of the usage fixtures (see [`FixtureHost`]).
const USAGE_FIXTURES_VARIABLE: &str = "SOYEHT_TEST_USAGE_READER_DIR";
/// Reads skill folders on the probe instead of by file events, which a loaded machine delivers
/// late.
const POLL_SKILLS_VARIABLE: &str = "SOYEHT_TEST_SKILL_POLL";
/// Set, the disk does not answer while the marker [`HOLD_DISK`] exists: a flush of a terminal
/// segment and a write of the editor wait for it to go.
const HELD_DISK_VARIABLE: &str = "SOYEHT_TEST_HELD_DISK";
/// See [`HELD_DISK_VARIABLE`].
const HOLD_DISK: &str = "test-hold-disk";

/// Replaces the system's handwriting recognizer with one that reads every writing as one word
/// after pausing this many milliseconds, as a slow recognizer would.
const INK_RECOGNIZER_VARIABLE: &str = "SOYEHT_TEST_INK_RECOGNIZER_MS";

/// No file-event stream starts while it exists, as when the system's service does not answer.
const HOLD_WATCH_START: &str = "test-hold-watch-start";

/// Writes one log line for every hold of the Core lock and every request to the supervisor, with
/// the commits the stores have made so far (see [`crate::measuring`]).
const MEASURE_COST_VARIABLE: &str = "SOYEHT_TEST_MEASURE_COST";

/// Milliseconds the tick may sleep with no deadline and no event, in place of its second.
const TICK_CEILING_VARIABLE: &str = "SOYEHT_TEST_TICK_CEILING_MS";

/// Milliseconds of grace after an agent's work; set, the engine holds a stand-in wake lock in
/// place of the system's (see [`wake_lock`]).
const KEEP_AWAKE_VARIABLE: &str = "SOYEHT_TEST_KEEP_AWAKE_GRACE_MS";

/// Takes the scan of the local servers out of the engine: it cannot list, so it is never run.
const NO_PORT_SCAN_VARIABLE: &str = "SOYEHT_TEST_NO_PORT_SCAN";

/// Set, the engine builds an avatar with a stand-in program that makes a small package (ADR 0166).
const AVATAR_BUILDER_VARIABLE: &str = "SOYEHT_TEST_AVATAR_BUILDER";

/// Leaves the user's skill folder unfollowed (see [`Hooks::follows_user_skills`]).
const NO_USER_SKILLS_VARIABLE: &str = "SOYEHT_TEST_NO_USER_SKILLS";

struct NoPortScan;

impl PortScanPort for NoPortScan {
    fn unavailable(&self) -> Option<&'static str> {
        Some("the scan is out of this test engine")
    }

    fn scan(&mut self) -> Result<PortScanObservation, PortScanError> {
        Err(PortScanError::Unsupported(
            "the scan is out of this test engine",
        ))
    }
}

pub struct FileHooks {
    directory: PathBuf,
    held_disk: bool,
    usage_fixtures: Option<PathBuf>,
    poll_skills: bool,
    ink_pause: Option<std::time::Duration>,
    tick_ceiling: Option<std::time::Duration>,
    keep_awake_grace: Option<std::time::Duration>,
    no_port_scan: bool,
    no_user_skills: bool,
    builds_avatars: bool,
    measures_cost: bool,
}

impl FileHooks {
    /// The hooks of an engine whose data lives in `directory`, with the environment it started in.
    pub fn from_environment(directory: &Path) -> Self {
        let held_disk = std::env::var_os(HELD_DISK_VARIABLE).is_some();
        if held_disk {
            soyeht_store::segments::slow_disk::hold_while(directory.join(HOLD_DISK));
        }
        crate::file_events::slow_start::hold_while(directory.join(HOLD_WATCH_START));
        let mut ink_pause = None;
        if let Ok(value) = std::env::var(INK_RECOGNIZER_VARIABLE)
            && let Ok(pause) = value.parse()
        {
            ink_pause = Some(std::time::Duration::from_millis(pause));
        }
        let mut keep_awake_grace = None;
        if let Ok(value) = std::env::var(KEEP_AWAKE_VARIABLE)
            && let Ok(milliseconds) = value.parse()
        {
            keep_awake_grace = Some(std::time::Duration::from_millis(milliseconds));
        }
        let mut tick_ceiling = None;
        if let Ok(value) = std::env::var(TICK_CEILING_VARIABLE)
            && let Ok(milliseconds) = value.parse()
        {
            tick_ceiling = Some(std::time::Duration::from_millis(milliseconds));
        }
        Self {
            directory: directory.into(),
            held_disk,
            tick_ceiling,
            keep_awake_grace,
            no_port_scan: std::env::var_os(NO_PORT_SCAN_VARIABLE).is_some(),
            no_user_skills: std::env::var_os(NO_USER_SKILLS_VARIABLE).is_some(),
            builds_avatars: std::env::var_os(AVATAR_BUILDER_VARIABLE).is_some(),
            measures_cost: std::env::var_os(MEASURE_COST_VARIABLE).is_some(),
            usage_fixtures: std::env::var_os(USAGE_FIXTURES_VARIABLE).map(PathBuf::from),
            poll_skills: std::env::var_os(POLL_SKILLS_VARIABLE).is_some(),
            ink_pause,
        }
    }

    fn marker(&self, name: &str) -> PathBuf {
        self.directory.join(name)
    }

    /// The number the marker `name` holds, if it exists and holds one.
    fn number(&self, name: &str) -> Option<u64> {
        let Ok(text) = std::fs::read_to_string(self.marker(name)) else {
            return None;
        };
        // A marker that holds no number is the same as no marker: the hook then does nothing.
        text.trim().parse().ok()
    }

    /// Waits while the marker `name` exists, at most as long as a request may take, and writes
    /// `<name>-reached` when it starts to.
    fn held(&self, name: &str) -> Box<dyn FnOnce() + Send> {
        let held = self.marker(name);
        let reached = self.marker(&format!("{name}-reached"));
        Box::new(move || {
            if !held.exists() {
                return;
            }
            // A marker that cannot be written leaves the test waiting for it, which it reports.
            std::fs::write(reached, "").unwrap_or_default();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while held.exists() && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        })
    }
}

impl Hooks for FileHooks {
    fn attests_local_ui(&self) -> bool {
        self.marker(ATTEST_LOCAL_UI).exists()
    }

    fn pairing_peers(&self) -> Option<Arc<dyn PairingPeers>> {
        let Ok(text) = std::fs::read_to_string(self.marker(PAIRING_PEERS)) else {
            return None;
        };
        let peers = FixturePeers::phone();
        match text.trim() {
            "whois-down" => peers.set_node(FIXTURE_PHONE_ADDRESS, None),
            "same-node" => peers.set_node(FIXTURE_PHONE_ADDRESS, Some(FIXTURE_COMPUTER_NODE)),
            _ => {}
        }
        Some(Arc::new(peers))
    }

    fn pairing_approval(&self) -> Option<Approval> {
        // The tests of pairing were written for the signed app's rule, which every system can
        // run, while Linux asks for the person's code by itself (ADR 0164): with no marker this
        // engine follows the signed app's, and `system` is the way to ask for the system's own.
        let Ok(text) = std::fs::read_to_string(self.marker(PAIRING_APPROVAL)) else {
            return Some(Approval::SignedApp);
        };
        match text.trim() {
            "signed-app" => Some(Approval::SignedApp),
            "persons-code" => Some(Approval::PersonsCode),
            "refused" => Some(Approval::Refused),
            _ => None,
        }
    }

    fn before_agent_poll(&self, core: &mut Core, pane: &str) -> errors::Result<()> {
        if let Ok(target) = std::fs::read_to_string(self.marker(FAIL_AGENT_POLL))
            && target.trim() == pane
        {
            return Err(errors::not_found("Injected per-pane polling failure"));
        }
        let marker = self.marker(DROP_AGENT_BEFORE_POLL);
        if marker.exists() {
            std::fs::remove_file(marker).map_err(errors::io)?;
            let instance_id = core.panes[pane]
                .stored
                .instance_id
                .clone()
                .ok_or_else(|| errors::internal("Agent process has no adopted instance"))?;
            // A hook of a test engine: it closes the process under the lock on purpose.
            let link = core.supervisor()?;
            let closed = link.call(Request::Close { instance_id });
            core.settle_supervisor(&link, closed)?;
        }
        Ok(())
    }

    fn before_switch_commit(&self, pane: &mut RunningPane) -> errors::Result<()> {
        if self.marker(ADVANCE_SCREEN_BEFORE_SWITCH).exists() {
            let from = pane.screen.next_offset();
            pane.screen.append_deferred(Record::Gap {
                from,
                to: from.saturating_add(1),
            })?;
        }
        Ok(())
    }

    fn fail_old_close(&self) -> bool {
        self.marker(FAIL_OLD_CLOSE).is_file()
    }

    fn avatar_builder(&self) -> Option<Arc<dyn crate::avatar_builder::AvatarBuilder>> {
        self.builds_avatars.then(|| {
            Arc::new(avatar_packages::StandInBuilder)
                as Arc<dyn crate::avatar_builder::AvatarBuilder>
        })
    }

    fn pause_editor_autosave(&self) -> bool {
        self.marker(PAUSE_EDITOR_AUTOSAVE).is_file()
    }

    fn language_idle_grace_ms(&self) -> i64 {
        self.number(LANGUAGE_IDLE_GRACE)
            .and_then(|value| i64::try_from(value).ok())
            .unwrap_or(soyeht_protocol::limits::LSP_IDLE_GRACE_MS as i64)
    }

    fn hold_language_write(&self) -> bool {
        self.marker(HOLD_LANGUAGE_WRITES).is_file()
    }

    fn move_commit_delay(&self) -> std::time::Duration {
        self.number(MOVE_COMMIT_DELAY)
            .map_or(std::time::Duration::ZERO, std::time::Duration::from_millis)
    }

    fn fail_move_commit_start(&self) -> bool {
        self.marker(FAIL_MOVE_COMMIT_START).is_file()
    }

    fn move_pack_delay(&self) -> std::time::Duration {
        self.number(MOVE_PACK_DELAY)
            .map_or(std::time::Duration::ZERO, std::time::Duration::from_millis)
    }

    fn move_files_delay(&self) -> std::time::Duration {
        let Some(millis) = self.number(MOVE_FILES_DELAY) else {
            return std::time::Duration::ZERO;
        };
        // A marker that cannot be written leaves the test waiting for it, which it reports.
        std::fs::write(self.marker(MOVE_FILES_REACHED), "").unwrap_or_default();
        std::time::Duration::from_millis(millis)
    }

    fn session_layout(&self, harness: &str) -> Option<crate::Layout> {
        session_layout::of(&self.marker(SESSION_LAYOUT), harness)
    }

    fn record_home(&self) -> Option<PathBuf> {
        // A marker with no path, or one that does not read, is no marker: the hook then does nothing.
        let Ok(text) = std::fs::read_to_string(self.marker(RECORD_HOME)) else {
            return None;
        };
        Some(PathBuf::from(text.trim())).filter(|home| home.is_absolute())
    }

    fn before_disk_work(&self, method: &str) {
        let holds = || {
            std::fs::read_to_string(self.marker(HOLD_DISK_WORK))
                .is_ok_and(|text| text.trim() == method)
        };
        if !holds() {
            return;
        }
        let held = self.marker(DISK_WORK_HELD);
        let note = |line: &[u8]| {
            // A marker that cannot be written leaves the test waiting for it, which it reports.
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&held)
                .and_then(|mut file| std::io::Write::write_all(&mut file, line))
                .unwrap_or_default();
        };
        if soyeht_process::forbidden().is_some() {
            return note(HELD_UNDER_THE_LOCK);
        }
        note(b"held\n");
        let limit = std::time::Instant::now() + HOLD_LIMIT;
        while holds() && std::time::Instant::now() < limit {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if holds() {
            return note(HOLD_GIVEN_UP);
        }
        std::fs::remove_file(&held).unwrap_or_default();
    }

    fn prompt_files_wait(&self) -> Option<std::time::Duration> {
        self.number(PROMPT_FILES_WAIT)
            .map(std::time::Duration::from_millis)
    }

    fn before_segment_write(&self, pane: &str) -> errors::Result<()> {
        self.before_disk_work(&format!("pane.write:{pane}"));
        Ok(())
    }

    fn claude_managed_servers(&self) -> Option<PathBuf> {
        Some(self.marker(CLAUDE_MANAGED_SERVERS))
    }

    fn fail_move_arrival(&self) -> bool {
        self.marker(FAIL_MOVE_ARRIVAL).is_file()
    }

    fn switch_time_is_over(&self) -> bool {
        self.marker(SWITCH_TIME_IS_OVER).is_file()
    }

    fn placed_session_load_ms(&self) -> u64 {
        self.number(PLACED_SESSION_LOAD)
            .unwrap_or(soyeht_protocol::limits::HARNESS_SWITCH_TIMEOUT_SEC as u64 * 1000)
    }

    fn move_push_delay(&self) -> std::time::Duration {
        self.number(MOVE_PUSH_DELAY)
            .map_or(std::time::Duration::ZERO, std::time::Duration::from_millis)
    }

    fn view_say_before_paste(&self) -> Box<dyn FnOnce() + Send> {
        self.held(SAY_HOLD_BEFORE_PASTE)
    }

    fn view_say_after_paste(&self) -> Box<dyn FnOnce() + Send> {
        self.held(SAY_HOLD_AFTER_PASTE)
    }

    fn move_clone_whole(&self) -> Box<dyn FnOnce() + Send> {
        let delay = self.number(MOVE_CLONE_DELAY);
        let reached = self.marker(MOVE_CLONE_REACHED);
        Box::new(move || {
            let Some(millis) = delay else { return };
            // A marker that cannot be written leaves the test waiting for it, which it reports.
            std::fs::write(reached, "").unwrap_or_default();
            std::thread::sleep(std::time::Duration::from_millis(millis));
        })
    }

    fn clone_local_origins(&self) -> bool {
        self.marker(CLONE_LOCAL_ORIGINS).is_file()
    }

    fn fail_move_record(&self, step: &str) -> bool {
        std::fs::read_to_string(self.marker(FAIL_MOVE_RECORD)).is_ok_and(|text| text.trim() == step)
    }

    fn move_lease_sec(&self) -> u64 {
        self.number(MOVE_LEASE)
            .unwrap_or(soyeht_protocol::limits::MOVE_LEASE_SEC as u64)
    }

    fn move_idle_sec(&self) -> u64 {
        self.number(MOVE_IDLE)
            .unwrap_or(soyeht_protocol::limits::MOVE_IDLE_HOURS as u64 * 3600)
    }

    fn move_stage_sec(&self) -> u64 {
        self.number(MOVE_STAGE)
            .unwrap_or(days_in_seconds(soyeht_protocol::limits::MOVE_STAGE_DAYS))
    }

    fn tick_ceiling(&self) -> Option<std::time::Duration> {
        self.tick_ceiling
    }

    fn keep_awake_port(&self) -> Option<Box<dyn crate::keep_awake::AwakePort>> {
        self.keep_awake_grace
            .is_some()
            .then(|| Box::new(wake_lock::StandIn) as Box<dyn crate::keep_awake::AwakePort>)
    }

    fn keep_awake_grace(&self) -> Option<std::time::Duration> {
        self.keep_awake_grace
    }

    fn follows_user_skills(&self) -> bool {
        !self.no_user_skills
    }

    fn port_scan(&self) -> Option<Box<dyn PortScanPort>> {
        self.no_port_scan
            .then(|| Box::new(NoPortScan) as Box<dyn PortScanPort>)
    }

    fn poll_skills_only(&self) -> bool {
        self.poll_skills
    }

    fn editor_disk(&self) -> Option<Box<dyn FileSystemPort>> {
        self.held_disk
            .then(|| Box::new(InterferedFiles(HeldWrites)) as Box<dyn FileSystemPort>)
    }

    fn ink_recognizer(&self) -> Option<Box<dyn Recognizer>> {
        Some(Box::new(PausedRecognizer(self.ink_pause?)))
    }

    fn usage_host(&self) -> Option<Arc<dyn Host>> {
        let directory = self.usage_fixtures.clone()?;
        Some(Arc::new(FixtureHost::new(directory)))
    }

    fn watches_holds(&self) -> bool {
        self.measures_cost
    }

    fn lock_taken(&self, purpose: &str) {
        crate::measuring::lock_taken(purpose);
    }

    fn lock_held(
        &self,
        purpose: &str,
        method: &str,
        held: std::time::Duration,
        costs: &soyeht_platform::hold_cost::Costs,
        waited: std::time::Duration,
    ) {
        crate::measuring::lock_held(purpose, method, held, costs, waited);
    }

    fn supervisor_port(&self, port: Box<dyn SupervisorPort>) -> Box<dyn SupervisorPort> {
        if self.measures_cost {
            Box::new(crate::measuring::Counting(port))
        } else {
            port
        }
    }
}

/// A recognizer that takes `.0` to read and says whether it was started under the Core lock,
/// which is the one thing a test of `ink.recognize` needs to see (ADR 0079).
struct PausedRecognizer(std::time::Duration);

impl Recognizer for PausedRecognizer {
    fn id(&self) -> &'static str {
        "paused-fixture"
    }

    fn languages(&mut self) -> soyeht_ink::Result<Vec<String>> {
        Ok(vec!["en-US".into()])
    }

    fn read(
        &mut self,
        _image: &soyeht_ink::Bitmap,
        _languages: &[String],
        _most: usize,
    ) -> soyeht_ink::Result<Vec<soyeht_ink::Candidate>> {
        std::thread::sleep(self.0);
        let text = match soyeht_process::forbidden() {
            None => "off-the-lock",
            Some(_) => "under-the-lock",
        };
        Ok(vec![soyeht_ink::Candidate {
            text: text.into(),
            score: Some(1.0),
        }])
    }
}

/// Makes every write of the editor wait for the held disk (as the flush of a terminal segment
/// does), so a test can show what waits for a save.
struct HeldWrites;

impl Interference for HeldWrites {
    fn before_write(&self, _path: &Path) -> io::Result<()> {
        soyeht_store::segments::slow_disk::wait("save");
        Ok(())
    }
}
