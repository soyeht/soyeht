//! The seam through which a test makes the running engine misbehave on demand.
//!
//! A production engine runs with [`NoHooks`]: every question answers "no" and nothing is
//! read from the data directory or the environment. The hooks that act live in
//! [`crate::test_hooks`], which exists only when the `test-hooks` feature is on, and
//! `soyeht-engine-test` is the only program that installs them (ADR 0091).
//!
//! Hooks run on the engine's own paths, some of them under the Core lock, and a hook may read
//! a marker file or close a process there. That is acceptable only because a hook exists solely
//! in the test program: the rule against blocking IO under the Core lock (ADR 0079) is for
//! code a person's engine runs.

use crate::{
    core::Core,
    editor::FileSystemPort,
    errors::Result,
    model::RunningPane,
    ports::{PortScanPort, SupervisorPort},
};
use soyeht_ink::Recognizer;
use soyeht_usage::host::Host;
use std::sync::Arc;

/// The seconds of a limit that the contract counts in days.
pub(crate) const fn days_in_seconds(days: usize) -> u64 {
    days as u64 * 86400
}

pub trait Hooks: Send + Sync {
    /// Ends the process with `code`. The engine calls it when it cannot go on, for example on a
    /// poisoned Core lock (ADR 0159), so that the service manager starts a new one. A test
    /// overrides it to record the call; the default is the only place the engine exits from.
    fn end_process(&self, code: i32) {
        std::process::exit(code)
    }

    /// Runs before an agent pane is polled; an error fails that poll.
    fn before_agent_poll(&self, _core: &mut Core, _pane: &str) -> Result<()> {
        Ok(())
    }

    /// Runs on the candidate pane just before a harness switch commits.
    fn before_switch_commit(&self, _pane: &mut RunningPane) -> Result<()> {
        Ok(())
    }

    /// The folder a harness's records are looked for in, in place of the person's home folder
    /// (contract 28). A test points it at a folder with records it wrote.
    fn record_home(&self) -> Option<std::path::PathBuf> {
        None
    }

    /// Runs where a request does its disk work, or counts a whole document, just before it: on a
    /// thread that does not hold the Core lock (ADR 0079). `method` is the request's. A test holds
    /// one request there and sees that the others, and terminal output, go on. Work the engine
    /// starts itself gives its own name: `editor.syntax` is the parse of an open file.
    fn before_disk_work(&self, _method: &str) {}

    /// How long the files of a message may take, in place of the engine's own. A test that holds
    /// them back shortens it, so that it does not wait for as long as a person does.
    fn prompt_files_wait(&self) -> Option<std::time::Duration> {
        None
    }

    /// Runs in the job that writes the output of the terminal pane `pane` to its segment file, just
    /// before the write and off the Core lock (ADR 0095); an error fails that write. A test holds
    /// the write of one pane there, or has the disk refuse it.
    fn before_segment_write(&self, _pane: &str) -> Result<()> {
        Ok(())
    }

    /// How long the parse of an open file may take, in place of `engine`, the engine's own. A test
    /// gives none, so that a parse is given up.
    fn syntax_budget(&self, engine: std::time::Duration) -> std::time::Duration {
        engine
    }

    /// The file that says an administrator manages the servers of Claude Code (ADR 0165), in place
    /// of the system's. A test points it into its own folder, so the machine it runs on does not
    /// decide the result.
    fn claude_managed_servers(&self) -> Option<std::path::PathBuf> {
        None
    }

    /// Whether the engine answers a harness that asks whether its reports are read (ADR 0211): what
    /// the platform says. A test sets it to see both on every system.
    fn answers_status_questions(&self) -> bool {
        soyeht_platform::terminal::ANSWERS_STATUS_QUESTIONS
    }

    /// The processes of the computer, in place of the system's: a test says which ones stand above
    /// the sender of a message (ADR 0223).
    fn processes(&self) -> Option<Arc<dyn crate::agents::sender_line::Processes>> {
        None
    }

    /// Runs on the thread that reads the manifest of a harness's package, just before it does
    /// (contract 05, "The version"). A test holds it there, as a disk that does not answer would.
    fn before_manifest_read(&self) {}

    /// Whether the time a harness switch has for its new agent is over before the clock says so,
    /// which is how a test sees both sides of the deadline without waiting for it. `false` is the
    /// shipped engine's.
    fn switch_time_is_over(&self) -> bool {
        false
    }

    /// Whether closing the process a harness switch retired fails.
    fn fail_old_close(&self) -> bool {
        false
    }

    /// How long a look replays a pane's screen for its dialog (contract 28, section 7), in place
    /// of the engine's own. A test gives none, so that a look runs out of time.
    fn screen_look_limit(&self) -> Option<std::time::Duration> {
        None
    }

    /// What a look for a dialog is said to have taken, which the wait before the pane's next one
    /// follows: what was measured. A test says a look took nearly its limit without making one
    /// take that long.
    fn screen_look_took(&self, measured: std::time::Duration) -> std::time::Duration {
        measured
    }

    /// The longest the tick sleeps with no deadline and no event (ADR 0147, step 1b); `None` is
    /// the default of the shipped engine. A test raises it to show that no subsystem of the tick
    /// relies on it.
    fn tick_ceiling(&self) -> Option<std::time::Duration> {
        None
    }

    /// A scan of the listening ports that replaces the system's. A test that follows the deadlines
    /// of the tick uses one that cannot list, so the scan every five seconds is not one of them.
    fn port_scan(&self) -> Option<Box<dyn PortScanPort>> {
        None
    }

    /// The program that builds an avatar's package, in place of `soyeht-avatar-build`, which the
    /// engine starts. A test uses one that makes a package of a few bytes, or fails on demand.
    fn avatar_builder(&self) -> Option<Arc<dyn crate::avatar_builder::AvatarBuilder>> {
        None
    }

    /// How long the second read of a move's commit waits before it reads the folder, so a test can
    /// change the folder in between (contract 26, section 5.1) or restart the engine while the
    /// commit is reading. `Duration::ZERO` is the shipped engine's.
    fn move_commit_delay(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }

    /// Whether starting the second read of a move's commit fails, as a worker pool that takes no
    /// more work does. `false` is the shipped engine's.
    fn fail_move_commit_start(&self) -> bool {
        false
    }

    /// How long the packing of a move waits before it reads the folder, so a test can act while a
    /// move is `preparing` (contract 26, section 8.2). `Duration::ZERO` is the shipped engine's.
    fn move_pack_delay(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }

    /// How long the last step of a move's arrival waits before it writes the work in the worktree,
    /// so a test can stop the engine while the arrival is materializing (contract 26, section
    /// 8.2). `Duration::ZERO` is the shipped engine's.
    fn move_files_delay(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }

    /// Whether storing the arrival fails, after its pane was made, so a test can see what the
    /// failure removes. `false` is the shipped engine's.
    fn fail_move_arrival(&self) -> bool {
        false
    }

    /// How long a harness may take to load a session a move placed before the pane gives it up
    /// and opens a new one from the package (contract 26, section 6.2), in milliseconds. A test
    /// shortens it.
    fn placed_session_load_ms(&self) -> u64 {
        soyeht_protocol::limits::HARNESS_SWITCH_TIMEOUT_SEC as u64 * 1000
    }

    /// Whether a move may clone an origin that is a path on this machine, which is how a test has a
    /// repository to clone with no network (contract 26, slice M11). `false` is the shipped
    /// engine's: only the address of a remote repository is cloned.
    fn clone_local_origins(&self) -> bool {
        false
    }

    /// How long the push of a branch waits before it asks git, so a test can ask for a second push
    /// while one runs (contract 26, section 8.4). `Duration::ZERO` is the shipped engine's.
    fn move_push_delay(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }

    /// What a clone's own thread does once the clone is whole and before it takes the project's
    /// name, so a test can know it got there and stop the engine at that point (contract 26,
    /// section 5.6). The shipped engine does nothing.
    fn move_clone_whole(&self) -> Box<dyn FnOnce() + Send> {
        Box::new(|| {})
    }

    /// Where a harness the test names keeps the files of a session, in place of the declaration
    /// the engine holds for the harnesses it knows (contract 26, section 6.2). `None` is the
    /// shipped engine's.
    fn session_layout(&self, _harness: &str) -> Option<crate::Layout> {
        None
    }

    /// Whether recording what the arrival's `step` made (`branch` or `worktree`) fails, so a test
    /// can see what the failure removes. `false` is the shipped engine's.
    fn fail_move_record(&self, _step: &str) -> bool {
        false
    }

    /// The seconds a committed move's lease runs before the person may release it by force
    /// (contract 26, section 8.3). A test shortens it so the forced release does not wait five
    /// minutes.
    fn move_lease_sec(&self) -> u64 {
        soyeht_protocol::limits::MOVE_LEASE_SEC as u64
    }

    /// The seconds a target's `receiving` or `received` move waits for a request before it is
    /// cancelled (contract 26, section 8.2). A test shortens it.
    fn move_idle_sec(&self) -> u64 {
        soyeht_protocol::limits::MOVE_IDLE_HOURS as u64 * 3600
    }

    /// The seconds a target's `arrived` move waits to be started before it is cancelled.
    fn move_stage_sec(&self) -> u64 {
        days_in_seconds(soyeht_protocol::limits::MOVE_STAGE_DAYS)
    }

    /// How long a language server that nothing needs stays running before it is stopped, in
    /// milliseconds. A test shortens it.
    fn language_idle_grace_ms(&self) -> i64 {
        soyeht_protocol::limits::LSP_IDLE_GRACE_MS as i64
    }

    /// Whether the editor holds its autosaves.
    fn pause_editor_autosave(&self) -> bool {
        false
    }

    /// Whether writes to language servers are held back: they stay pending and are asked for
    /// again, so a test can close an editor or restart the engine while one is unconfirmed.
    fn hold_language_write(&self) -> bool {
        false
    }

    /// Whether the user's skill folder is followed from the start. A test that follows the
    /// deadlines of the tick leaves it out, so its probe every two seconds is not one of them.
    fn follows_user_skills(&self) -> bool {
        true
    }

    /// Whether skill folders are read on the probe instead of by file events.
    fn poll_skills_only(&self) -> bool {
        false
    }

    /// A disk that replaces the machine's for the files the editor opens, saves and watches,
    /// for example a slow one.
    fn editor_disk(&self) -> Option<Box<dyn FileSystemPort>> {
        None
    }

    /// Whether every local client counts as the signed Mac app, which a test program is not.
    fn attests_local_ui(&self) -> bool {
        false
    }

    /// The way a pairing is approved, in place of the system's (ADR 0164): a test runs the Linux
    /// rules on a Mac, or the Windows ones anywhere.
    fn pairing_approval(&self) -> Option<crate::pairing_approval::Approval> {
        None
    }

    /// The answers about interfaces and Tailscale that replace the system's, which decide where a
    /// pairing may come from (ADR 0164): a test says which listener and node a connection came
    /// from.
    fn pairing_peers(&self) -> Option<Arc<dyn crate::pairing_peers::PairingPeers>> {
        None
    }

    /// A recognizer that replaces the system's for `ink.recognize`.
    fn ink_recognizer(&self) -> Option<Box<dyn Recognizer>> {
        None
    }

    /// Run off the Core lock just before `pane.view.say` writes its paste: a test has the harness
    /// say something between the engine's check and the write.
    fn view_say_before_paste(&self) -> Box<dyn FnOnce() + Send> {
        Box::new(|| {})
    }

    /// Run off the Core lock once the paste of `pane.view.say` is written, before the engine
    /// checks again for its Enter.
    fn view_say_after_paste(&self) -> Box<dyn FnOnce() + Send> {
        Box::new(|| {})
    }

    /// Whether [`Hooks::lock_taken`] and [`Hooks::lock_held`] want to hear of every hold of the Core
    /// lock. Asked as the lock is taken, so a hook that does not measure costs the hold nothing.
    fn watches_holds(&self) -> bool {
        false
    }

    /// A hold of the Core lock for `purpose` begins, on this thread. The test engine writes a line of
    /// its log here, with the lock held; the time of the hold counts from after that.
    fn lock_taken(&self, _purpose: &str) {}

    /// A hold of the Core lock for `purpose` (and, for a request, its `method`) has ended: how
    /// long the lock was held, what of that went to which kind of disk work, and how long the caller
    /// waited for it. Runs after the lock is released, on the thread that held it.
    fn lock_held(
        &self,
        _purpose: &str,
        _method: &str,
        _held: std::time::Duration,
        _costs: &soyeht_platform::hold_cost::Costs,
        _waited: std::time::Duration,
    ) {
    }

    /// The link to the supervisor, which a test may wrap to see the requests the engine makes.
    fn supervisor_port(&self, port: Box<dyn SupervisorPort>) -> Box<dyn SupervisorPort> {
        port
    }

    /// A wake lock and a power source that replace the system's: a test holds nothing and says
    /// where the computer gets its power.
    fn keep_awake_port(&self) -> Option<Box<dyn crate::keep_awake::AwakePort>> {
        None
    }

    /// How long after the last sign of an agent at work the lock is still wanted, in place of the
    /// contract's `powerAgentGraceSec`; `None` is the shipped engine. A test shortens it to see the
    /// lock let go.
    fn keep_awake_grace(&self) -> Option<std::time::Duration> {
        None
    }

    /// A host that replaces the machine's files, commands and network for the usage sources.
    /// The background usage schedule does not run over it: the test drives refreshes itself.
    fn usage_host(&self) -> Option<Arc<dyn Host>> {
        None
    }
}

/// The hooks of every shipped engine: none.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoHooks;

impl Hooks for NoHooks {}
