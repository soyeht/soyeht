//! A manifest on a disk that does not answer: what it holds back is the version of that pane, and
//! nothing else (contract 05, "The version").

use super::*;
use crate::{hooks::Hooks, offload::Background, test_paths::Folder};
use std::{sync::Condvar, time::Instant};

/// Longer than any step of a test takes. A test that would hang fails here.
const LIMIT: Duration = Duration::from_secs(30);

/// A disk that holds every read of a manifest until the test lets go.
#[derive(Default)]
pub(crate) struct Disk {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    begun: usize,
    /// How many reads went on, let go or not.
    over: usize,
    let_go: bool,
}

impl Hooks for Disk {
    fn before_manifest_read(&self) {
        let mut state = self.state.lock().unwrap();
        state.begun += 1;
        self.changed.notify_all();
        let (mut state, _) = self
            .changed
            .wait_timeout_while(state, LIMIT, |state| !state.let_go)
            .unwrap();
        state.over += 1;
    }

    fn answers_status_questions(&self) -> bool {
        true
    }
}

impl Disk {
    /// Puts the disk in the machine of `core`, whose jobs then run on threads as they do for real.
    pub(crate) fn stuck_in(core: &mut Core) -> Arc<Self> {
        let disk = Arc::new(Self::default());
        core.hooks = Arc::clone(&disk) as Arc<dyn Hooks>;
        core.background = Background::default();
        disk
    }

    pub(crate) fn let_go(&self) {
        self.state.lock().unwrap().let_go = true;
        self.changed.notify_all();
    }

    /// Waits until a read is held.
    pub(crate) fn wait_for_a_read(&self) {
        let state = self.state.lock().unwrap();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, LIMIT, |state| state.begun == 0)
            .unwrap();
        assert!(state.begun > 0, "no manifest was read");
    }

    pub(crate) fn begun(&self) -> usize {
        self.state.lock().unwrap().begun
    }

    /// Nothing before this waited for the disk.
    pub(crate) fn assert_still_stuck(&self) {
        assert_eq!(self.state.lock().unwrap().over, 0, "it waited for the disk");
    }
}

/// Applies the work that ends on the workers until `done`.
pub(crate) fn apply_until(core: &mut Core, done: impl Fn(&Core) -> bool) {
    let began = Instant::now();
    while !done(core) {
        assert!(began.elapsed() < LIMIT, "it never came");
        std::thread::sleep(Duration::from_millis(1));
        core.apply_background();
    }
}

fn harness(core: &Core, pane: &str) -> Option<TerminalHarness> {
    core.panes[pane].stored.pane.terminal_harness.clone()
}

/// An npm install in `folder` that says `version`, and the process `pid` of it.
pub(crate) fn installed(folder: &Folder, package: &str, version: &str, pid: u32) -> Vec<Program> {
    let package = folder.join("node_modules").join(package);
    std::fs::create_dir_all(&package).unwrap();
    let manifest = format!(r#"{{"version":"{version}"}}"#);
    std::fs::write(package.join("package.json"), manifest).unwrap();
    let exe = package.join("bin/harness.exe");
    vec![program(pid, exe.to_str().unwrap(), &["harness"])]
}

/// A watched terminal that runs an npm install whose manifest is on a disk that does not answer.
struct Stuck {
    rig: Rig,
    disk: Arc<Disk>,
    folder: Folder,
    pane: String,
    instance: String,
}

impl Stuck {
    fn new() -> Self {
        let folder = crate::test_paths::scratch_folder("npm-stuck");
        let programs = installed(&folder, "@opencode/cli", "2.2.5", 12);
        let (mut rig, pane, instance) = Rig::watching(programs);
        let disk = Disk::stuck_in(&mut rig.core);
        Self {
            rig,
            disk,
            folder,
            pane,
            instance,
        }
    }

    /// The pane printed, so the tick reads the foreground, and the manifest after it.
    fn scan(&mut self) {
        self.rig.rescan(&self.pane);
        apply_until(&mut self.rig.core, |_| self.disk.begun() > 0);
    }

    /// The next scan of `pane` is applied.
    fn scan_again(&mut self, pane: &str) {
        self.rig.rescan(pane);
        apply_until(&mut self.rig.core, |core| {
            !core.background.is_active(SCAN_JOB)
        });
    }

    fn version(&self) -> Option<String> {
        harness(&self.rig.core, &self.pane)?.version
    }

    fn let_go(&mut self) {
        self.disk.let_go();
        apply_until(&mut self.rig.core, |core| !core.background.has_work());
    }
}

#[test]
fn agent_list_does_not_wait_for_a_manifest_that_is_never_read() {
    let mut stuck = Stuck::new();
    let sender = stuck.rig.agent_binding("chief");
    let listed = stuck.rig.agent_list(&sender);
    assert_eq!(listed["items"][0]["harness"], "OpenCode");
    stuck.disk.assert_still_stuck();

    stuck.disk.wait_for_a_read();
    stuck.let_go();
    assert_eq!(stuck.version().as_deref(), Some("2.2.5"));
    stuck.rig.finish();
}

#[test]
fn a_manifest_that_is_never_read_stops_no_label_of_another_pane() {
    let mut stuck = Stuck::new();
    let (other, instance) = stuck.rig.terminal("other");
    let native = "/home/x/.local/share/claude/versions/2.1.325";
    let run = vec![program(40, native, &["claude"])];
    stuck.rig.programs.set(&instance, run);
    stuck.scan();

    stuck.scan_again(&other);
    let shown = harness(&stuck.rig.core, &other).unwrap();
    assert_eq!(shown.version.as_deref(), Some("2.1.325"));
    // The pane itself is known, and what is missing is its version.
    let own = harness(&stuck.rig.core, &stuck.pane).unwrap();
    assert_eq!((own.name.as_str(), own.version), ("OpenCode", None));
    // The harness leaves the other pane: that is seen too.
    let shell = vec![program(41, "/bin/zsh", &["-zsh"])];
    stuck.rig.programs.set(&instance, shell);
    stuck.scan_again(&other);
    assert_eq!(harness(&stuck.rig.core, &other), None);
    stuck.disk.assert_still_stuck();
    stuck.let_go();
    stuck.rig.finish();
}

#[test]
fn a_manifest_that_is_never_read_is_not_read_a_second_time() {
    let mut stuck = Stuck::new();
    let sender = stuck.rig.agent_binding("chief");
    stuck.scan();
    stuck.rig.agent_list(&sender);
    let pane = stuck.pane.clone();
    for _ in 0..3 {
        stuck.scan_again(&pane);
    }
    stuck.disk.assert_still_stuck();
    stuck.let_go();
    stuck.scan_again(&pane);
    // No job is left that could still begin one.
    assert!(!stuck.rig.core.background.has_work());
    assert_eq!(stuck.disk.begun(), 1);
    assert_eq!(stuck.version().as_deref(), Some("2.2.5"));
    stuck.rig.finish();
}

#[test]
fn what_a_late_read_says_is_not_shown_for_the_process_that_came_after() {
    let mut stuck = Stuck::new();
    stuck.scan();
    let next = installed(&stuck.folder, "opencode-ai", "1.19.6", 13);
    stuck.rig.programs.set(&stuck.instance, next);
    let pane = stuck.pane.clone();
    stuck.scan_again(&pane);
    // The pane has one read at a time, so this one waits for its turn.
    assert_eq!(stuck.disk.begun(), 1);
    stuck.let_go();
    assert_eq!(stuck.version(), None);
    // It comes with the next scan, without anything printed.
    stuck.rig.advance(INTERVAL_MS);
    stuck.rig.core.advance_foreground().unwrap();
    apply_until(&mut stuck.rig.core, |core| {
        harness(core, &pane).is_some_and(|harness| harness.version.is_some())
    });
    assert_eq!(stuck.version().as_deref(), Some("1.19.6"));
    stuck.rig.finish();
}

#[test]
fn a_pane_that_closed_while_its_manifest_was_read_is_left_alone() {
    let mut stuck = Stuck::new();
    stuck.scan();
    let pane = stuck.pane.clone();
    stuck.scan_again(&pane);
    let remembered = |core: &Core| core.foreground().versions.unread(&pane).is_some();
    assert!(remembered(&stuck.rig.core));
    let running = stuck.rig.core.panes.get_mut(&pane).unwrap();
    running.stored.closed = true;
    stuck.rig.core.release_closed_pane(&pane).unwrap();
    assert!(!remembered(&stuck.rig.core));
    stuck.let_go();
    assert_eq!(stuck.version(), None);
    assert!(stuck.rig.core.foreground().printed.is_empty());
    stuck.rig.finish();
}
