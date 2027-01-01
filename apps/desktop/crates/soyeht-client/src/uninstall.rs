//! "Uninstall Soyeht…" (ADR 0118): what the window does when a person asks to remove the app.
//!
//! The window removes nothing itself. On an installed Windows copy it opens the installer's
//! uninstaller, which asks whether to keep the data and is the one path there (ADR 0123).
//! Anywhere else it asks, runs the `soyeht` program beside it, which starts a program of its own
//! that waits for the window to end, and closes. It refuses while another window of the profile
//! is open, since that window would go on using what is removed.

use crate::{
    autostart::program_file,
    diagnostics::{Failure, ask_within},
    login_start,
    machines::leave_paired,
    profile,
};
use serde_json::Value;
use soyeht_platform::{fs as platform_fs, log};
use soyeht_protocol::{
    Pane, PaneMode, PaneState,
    client_policy::{
        SAVED_MACHINES_LEAVE_MS, UNINSTALL_APP_IMAGE_NOTE, UNINSTALL_NOT_STARTED,
        UNINSTALL_OTHER_WINDOW, UNINSTALL_PACKAGE_NOTE, UNINSTALL_PROGRAMS_NOTE, UNINSTALL_WORKING,
        WINDOW_MARKS_FOLDER, WINDOW_MARKS_PROGRAM,
    },
    data_directory::APPIMAGE_FOLDER,
    profile::BUILD_PROFILE,
};
use std::{
    borrow::Cow,
    fs::File,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

/// The uninstaller the Windows installer leaves beside the programs.
const WINDOWS_UNINSTALLER: &str = "unins000.exe";

/// How this copy of the app is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// The installer's uninstaller.
    Installer(PathBuf),
    /// The window asks and runs the command line. `afterwards` says what is then left for the
    /// person to remove, when something is.
    Ask { afterwards: Option<&'static str> },
    /// This copy has neither, or it is a developer's own build.
    Unavailable,
}

/// The way for the program that is running.
pub fn way() -> Way {
    // A system that cannot say where this program is has no folder to look in.
    std::env::current_exe().map_or(Way::Unavailable, |executable| {
        // A build no packaging script made names no profile of its own: there is nothing
        // installed to remove.
        way_of(&executable, cfg!(windows), BUILD_PROFILE.is_some())
    })
}

fn way_of(executable: &Path, windows: bool, packaged: bool) -> Way {
    let Some(folder) = executable.parent().filter(|_| packaged) else {
        return Way::Unavailable;
    };
    let uninstaller = folder.join(WINDOWS_UNINSTALLER);
    if windows && uninstaller.is_file() {
        return Way::Installer(uninstaller);
    }
    if !program_file(folder, "soyeht").is_file() {
        return Way::Unavailable;
    }
    Way::Ask {
        afterwards: Some(afterwards(executable)),
    }
}

/// What the uninstall leaves of this copy: the AppImage file a copy was made from, the package
/// that owns a program installed under `/usr`, or else the program files themselves.
fn afterwards(executable: &Path) -> &'static str {
    let above = executable.parent().and_then(Path::parent);
    if above.and_then(Path::file_name) == Some(APPIMAGE_FOLDER.as_ref()) {
        UNINSTALL_APP_IMAGE_NOTE
    } else if executable.starts_with("/usr") {
        UNINSTALL_PACKAGE_NOTE
    } else {
        UNINSTALL_PROGRAMS_NOTE
    }
}

/// Opens the installer's uninstaller, which outlives this window; the window ends itself.
/// It has a window of its own to say what failed, so it gets no log, which would stay behind.
pub fn open_installer(uninstaller: &Path) -> io::Result<()> {
    let folder = std::env::temp_dir();
    soyeht_platform::process::detached::spawn_detached_in(&folder, uninstaller, &[], None).map(drop)
}

/// Marks this window as open on the profile's data, so that an uninstall asked from another
/// window can refuse while it is. The mark lasts as long as the returned file.
pub fn announce() -> Option<File> {
    let directory = profile::data_directory_of_profile().ok()?; // ignored: the window says it.
    platform_fs::announce_window(&directory.join(WINDOW_MARKS_FOLDER), std::process::id())
        .map_err(|error| log::failure("desktop.window_not_announced", &error))
        .ok() // ignored: logged above, and the window works without the mark.
}

/// The project folders Soyeht made, when something is in them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projects {
    pub path: String,
    pub folders: u64,
}

/// Asks `soyeht` where the project folders are. It changes nothing and blocks while it runs.
pub fn projects() -> Result<Option<Projects>, Failure> {
    let report = ask_within(&["uninstall", "--list-projects"], login_start::LIMITS)?;
    Ok(projects_of(&report))
}

/// A report that names no projects, or cannot be read, offers no choice: they are kept.
fn projects_of(report: &str) -> Option<Projects> {
    let report: Value = serde_json::from_str(report).ok()?; // ignored: see above.
    let projects = &report["projects"];
    Some(Projects {
        path: projects["path"].as_str()?.to_owned(),
        folders: projects["folders"].as_u64()?,
    })
}

/// Why the uninstall did not start. Nothing was changed.
#[derive(Debug)]
pub enum Refusal {
    /// The window of this process is open too.
    OtherWindow(u32),
    Failed(Failure),
}

/// Starts the uninstall of the profile this window runs as, which waits for this process to end:
/// the window closes when this returns. Blocks while `soyeht` checks what it would refuse.
pub fn start(delete_data: bool, delete_projects: bool) -> Result<(), Refusal> {
    let directory =
        profile::data_directory_of_profile().map_err(|_| Refusal::Failed(Failure::Profile))?;
    start_in(
        &directory,
        delete_data,
        delete_projects,
        |arguments| ask_within(arguments, login_start::LIMITS),
        |directory| leave_paired(directory, Duration::from_millis(SAVED_MACHINES_LEAVE_MS)),
    )
}

/// [`start`] on the data in `directory`: `ask` runs `soyeht` and `leave` takes this computer off
/// the paired machines.
fn start_in(
    directory: &Path,
    delete_data: bool,
    delete_projects: bool,
    ask: impl FnOnce(&[&str]) -> Result<String, Failure>,
    leave: impl FnOnce(&Path),
) -> Result<(), Refusal> {
    let marks = directory.join(WINDOW_MARKS_FOLDER);
    let programs = [WINDOW_MARKS_PROGRAM];
    let others =
        platform_fs::open_windows(&marks, std::process::id(), &programs).map_err(|error| {
            log::failure("desktop.windows_not_listed", &error);
            Refusal::Failed(Failure::Unavailable)
        })?;
    if let Some(other) = others.first() {
        return Err(Refusal::OtherWindow(*other));
    }
    let arguments = arguments(delete_data, delete_projects, std::process::id());
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    ask(&arguments).map_err(Refusal::Failed)?;
    // Only once the uninstall is under way, so one refused here changes nothing on another
    // machine.
    if delete_data {
        leave(directory);
    }
    Ok(())
}

/// How many terminals and agents are running, which the uninstall ends.
pub fn open_sessions(panes: &[Pane]) -> usize {
    panes
        .iter()
        .filter(|pane| matches!(pane.mode, PaneMode::Terminal | PaneMode::Agent))
        .filter(|pane| pane.exit_code.is_none() && pane.state != PaneState::Dead)
        .count()
}

/// The arguments after the profile's own.
fn arguments(delete_data: bool, delete_projects: bool, window: u32) -> Vec<String> {
    let mut arguments = vec!["uninstall"];
    if delete_data {
        arguments.extend(["--delete-data", "--yes"]);
        if delete_projects {
            arguments.push("--delete-projects");
        }
    }
    arguments.extend(["--remove-app", "--detach", "--after"]);
    arguments
        .into_iter()
        .map(str::to_owned)
        .chain([window.to_string()])
        .collect()
}

/// Where the question is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    Closed,
    Asking,
    /// Waiting for typed text to be sent or asked about before `soyeht` starts.
    /// The number is of the press that waits: one that was cancelled starts nothing.
    Waiting(u64),
    Working,
    /// `soyeht` started the uninstall and waits for this window to end.
    Started,
    /// `soyeht` refused or did not run: nothing was changed.
    NotStarted,
    /// Another window of the profile is open: nothing was changed.
    OtherWindow(u32),
    /// The installer's uninstaller could not be opened.
    NoUninstaller,
}

/// What the window keeps: how this copy is removed, and the question while it is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uninstall {
    way: Way,
    phase: Phase,
    projects: Option<Projects>,
    delete_projects: bool,
    /// Why `soyeht` did not start the uninstall, in its words, when it said.
    reason: Option<String>,
    /// The number of the last press; it goes on when the sheet opens again.
    next_ticket: u64,
}

impl Uninstall {
    /// For the program that is running.
    pub fn here() -> Self {
        Self::of(way())
    }

    /// For a copy that is removed `way`.
    pub fn of(way: Way) -> Self {
        Self {
            way,
            phase: Phase::Closed,
            projects: None,
            delete_projects: false,
            reason: None,
            next_ticket: 0,
        }
    }

    /// Whether this copy of the app can be removed from the window.
    pub fn available(&self) -> bool {
        self.way != Way::Unavailable
    }

    pub fn shown(&self) -> bool {
        self.phase != Phase::Closed
    }

    /// Whether the shown sheet asks what to do with the data, and not only says that the
    /// uninstaller did not open.
    pub fn asks(&self) -> bool {
        self.phase != Phase::NoUninstaller
    }

    pub fn working(&self) -> bool {
        self.phase == Phase::Working
    }

    pub fn waiting(&self) -> bool {
        matches!(self.phase, Phase::Waiting(_))
    }

    /// True once an answer was pressed, while waiting to start or running `soyeht`.
    pub fn busy(&self) -> bool {
        matches!(
            self.phase,
            Phase::Waiting(_) | Phase::Working | Phase::Started
        )
    }

    /// The person asked: the installer's uninstaller to open, or nothing when the window asks
    /// the question itself (or has no way at all).
    pub fn ask(&mut self) -> Option<PathBuf> {
        match &self.way {
            Way::Installer(uninstaller) => return Some(uninstaller.clone()),
            Way::Ask { .. } if self.phase == Phase::Closed => {
                self.phase = Phase::Asking;
                self.projects = None;
                self.delete_projects = false;
                self.reason = None;
            }
            Way::Ask { .. } | Way::Unavailable => {}
        }
        None
    }

    /// Closes the question, which an uninstall under way does not do.
    pub fn cancel(&mut self) {
        if !matches!(self.phase, Phase::Working | Phase::Started) {
            self.phase = Phase::Closed;
        }
    }

    /// What `soyeht` said of the project folders.
    pub fn found(&mut self, projects: Option<Projects>) {
        if !self.busy() {
            self.projects = projects;
        }
    }

    /// The project folders the person may choose to delete too.
    pub fn projects(&self) -> Option<&Projects> {
        self.projects.as_ref()
    }

    /// Chooses whether deleting the data takes the project folders, which is not chosen until the
    /// person does.
    pub fn toggle_projects(&mut self) {
        if self.projects.is_some() && !self.busy() {
            self.delete_projects = !self.delete_projects;
        }
    }

    pub fn deletes_projects(&self) -> bool {
        self.projects.is_some() && self.delete_projects
    }

    /// Locks the sheet while typed text is sent first: `None` when nothing can be answered.
    pub fn wait(&mut self) -> Option<u64> {
        if !matches!(
            self.phase,
            Phase::Asking | Phase::NotStarted | Phase::OtherWindow(_)
        ) {
            return None;
        }
        self.next_ticket = self.next_ticket.wrapping_add(1);
        let ticket = self.next_ticket;
        self.phase = Phase::Waiting(ticket);
        self.reason = None;
        Some(ticket)
    }

    /// Ends the wait without starting, so the person can answer or change the box again.
    pub fn stop_waiting(&mut self) {
        if matches!(self.phase, Phase::Waiting(_)) {
            self.phase = Phase::Asking;
        }
    }

    /// Takes an answer: false means do nothing.
    pub fn begin(&mut self, ticket: u64) -> bool {
        if self.phase != Phase::Waiting(ticket) {
            return false;
        }
        self.phase = Phase::Working;
        self.reason = None;
        true
    }

    /// `soyeht` started the uninstall: the window may end now.
    pub fn started(&mut self) {
        self.phase = Phase::Started;
    }

    pub fn refused(&mut self, refusal: &Refusal) {
        self.phase = match refusal {
            Refusal::OtherWindow(process) => Phase::OtherWindow(*process),
            Refusal::Failed(failure) => {
                if let Failure::Refused { reason, .. } = failure {
                    self.reason = Some(reason.clone());
                }
                Phase::NotStarted
            }
        };
    }

    pub fn uninstaller_not_opened(&mut self) {
        self.phase = Phase::NoUninstaller;
    }

    /// What is left for the person to remove afterwards, when something is.
    pub fn afterwards(&self) -> Option<&'static str> {
        match self.way {
            Way::Ask { afterwards } => afterwards,
            Way::Installer(_) | Way::Unavailable => None,
        }
    }

    /// The sentence over the buttons, if there is one to say, and whether it reports a problem.
    pub fn message(&self) -> Option<(Cow<'static, str>, bool)> {
        match self.phase {
            Phase::Closed | Phase::Asking => None,
            Phase::Waiting(_) | Phase::Working | Phase::Started => {
                Some((UNINSTALL_WORKING.into(), false))
            }
            Phase::NotStarted | Phase::NoUninstaller => Some((
                self.reason
                    .as_ref()
                    .map_or(UNINSTALL_NOT_STARTED.into(), |reason| {
                        format!("{UNINSTALL_NOT_STARTED} {reason}").into()
                    }),
                true,
            )),
            Phase::OtherWindow(process) => {
                Some((format!("{UNINSTALL_OTHER_WINDOW} {process}").into(), true))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A new folder with the files named, which the test removes.
    fn folder(label: &str, files: &[&str]) -> PathBuf {
        let root = crate::testing::scratch(&format!("way-{label}"));
        fs::create_dir_all(&root).unwrap();
        for file in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"x").unwrap();
        }
        root
    }

    #[test]
    fn an_installed_windows_copy_opens_its_uninstaller_and_only_on_windows() {
        let soyeht = program_file(Path::new(""), "soyeht");
        let root = folder("windows", &[WINDOWS_UNINSTALLER, soyeht.to_str().unwrap()]);
        let executable = root.join("soyeht-desktop");
        assert_eq!(
            way_of(&executable, true, true),
            Way::Installer(root.join(WINDOWS_UNINSTALLER))
        );
        assert_eq!(
            way_of(&executable, false, true),
            Way::Ask {
                afterwards: Some(UNINSTALL_PROGRAMS_NOTE)
            }
        );
        assert_eq!(
            way_of(&executable, true, false),
            Way::Unavailable,
            "a developer's build"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_copy_with_no_command_line_offers_nothing() {
        let root = folder("none", &[]);
        assert_eq!(
            way_of(&root.join("soyeht-desktop"), false, true),
            Way::Unavailable
        );
        assert_eq!(
            way_of(&root.join("soyeht-desktop"), true, true),
            Way::Unavailable
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_is_left_to_remove_depends_on_where_the_program_is() {
        let copied = Path::new("/home/a/.local/share")
            .join(APPIMAGE_FOLDER)
            .join("programs/soyeht-desktop");
        assert_eq!(afterwards(&copied), UNINSTALL_APP_IMAGE_NOTE);
        let packaged = Path::new("/usr/lib/soyeht/soyeht-desktop");
        assert_eq!(afterwards(packaged), UNINSTALL_PACKAGE_NOTE);
        let elsewhere = Path::new("/opt/build/soyeht-desktop");
        assert_eq!(afterwards(elsewhere), UNINSTALL_PROGRAMS_NOTE);
    }

    #[test]
    fn the_terminals_and_agents_still_running_are_counted() {
        let mut ended = crate::testing::pane("c", "w", "terminal");
        ended.exit_code = Some(0);
        let panes = [
            crate::testing::pane("a", "w", "terminal"),
            crate::testing::pane("b", "w", "agent"),
            ended,
            crate::testing::pane("d", "w", "editor"),
            crate::testing::pane("e", "w", "web"),
        ];
        assert_eq!(open_sessions(&panes), 2);
    }

    #[test]
    fn the_command_waits_for_this_window_and_deletes_only_when_asked() {
        assert_eq!(
            arguments(false, true, 7),
            ["uninstall", "--remove-app", "--detach", "--after", "7"]
        );
        assert!(arguments(true, true, 7).contains(&"--delete-projects".to_owned()));
        assert_eq!(
            arguments(true, false, 7),
            [
                "uninstall",
                "--delete-data",
                "--yes",
                "--remove-app",
                "--detach",
                "--after",
                "7"
            ]
        );
    }

    #[test]
    fn this_computer_is_taken_off_its_machines_only_once_a_deletion_is_under_way() {
        let directory = folder("leaving", &[]);
        // Whether it left, for an answer of the command line and the choice about the data.
        let left = |answer: Result<String, Failure>, delete_data: bool| {
            let mut left = 0;
            let started = start_in(
                &directory,
                delete_data,
                false,
                |_| answer,
                |given| {
                    assert_eq!(given, directory);
                    left += 1;
                },
            );
            (started.is_ok(), left)
        };
        assert_eq!(left(Err(Failure::Unavailable), true), (false, 0));
        assert_eq!(left(Ok(String::new()), true), (true, 1));
        assert_eq!(left(Ok(String::new()), false), (true, 0));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_question_is_answered_once_and_a_refusal_can_be_tried_again() {
        let mut uninstall = Uninstall::of(Way::Ask {
            afterwards: Some(UNINSTALL_PACKAGE_NOTE),
        });
        assert!(
            uninstall.wait().is_none() && !uninstall.begin(0),
            "nothing was asked"
        );
        assert_eq!(uninstall.ask(), None);
        assert!(uninstall.shown() && uninstall.message().is_none());
        assert_eq!(uninstall.afterwards(), Some(UNINSTALL_PACKAGE_NOTE));
        let ticket = uninstall.wait().unwrap();
        assert!(uninstall.wait().is_none());
        assert!(!uninstall.begin(ticket + 1));
        assert!(uninstall.begin(ticket));
        assert!(!uninstall.begin(ticket));
        uninstall.cancel();
        assert!(uninstall.working(), "an uninstall under way is not closed");
        assert_eq!(uninstall.message(), Some((UNINSTALL_WORKING.into(), false)));
        // What the question says after `refusal`, from where the last one left it.
        let mut said = |refusal: Refusal| {
            if let Some(ticket) = uninstall.wait() {
                assert!(uninstall.begin(ticket));
            }
            uninstall.refused(&refusal);
            uninstall.message().unwrap()
        };
        let not_started = (Cow::from(UNINSTALL_NOT_STARTED), true);
        assert_eq!(said(Refusal::Failed(Failure::Unavailable)), not_started);
        let (other, problem) = said(Refusal::OtherWindow(321));
        assert!(other.ends_with("321") && problem, "{other}");
        let (reason, problem) = said(Refusal::Failed(Failure::Refused {
            status: "status:1".into(),
            reason: "The Trash cannot be used".into(),
        }));
        assert!(
            reason.ends_with(" The Trash cannot be used") && problem,
            "{reason}"
        );
        // The reason of one refusal is not said with the next.
        assert_eq!(said(Refusal::Failed(Failure::Unavailable)), not_started);
        uninstall.cancel();
        assert!(!uninstall.shown());
        uninstall.ask();
        let stale = uninstall.wait().unwrap();
        uninstall.cancel();
        uninstall.ask();
        assert!(!uninstall.begin(stale));
        let fresh = uninstall.wait().unwrap();
        assert_ne!(stale, fresh);
        assert!(!uninstall.begin(stale));
        uninstall.stop_waiting();
        assert!(!uninstall.begin(fresh));
    }

    #[test]
    fn the_project_folders_are_offered_when_there_are_some_and_never_chosen_beforehand() {
        let report = r#"{"projects":{"path":"/data/projects","folders":2}}"#;
        let found = projects_of(report);
        assert_eq!(
            found,
            Some(Projects {
                path: "/data/projects".into(),
                folders: 2
            })
        );
        assert_eq!(projects_of(r#"{"projects":null}"#), None);
        assert_eq!(projects_of("soyeht: unknown option"), None);

        let mut uninstall = Uninstall::of(Way::Ask { afterwards: None });
        uninstall.ask();
        uninstall.toggle_projects();
        assert!(!uninstall.deletes_projects(), "there is nothing to choose");
        uninstall.found(found);
        assert!(!uninstall.deletes_projects());
        uninstall.toggle_projects();
        assert!(uninstall.deletes_projects());
        uninstall.cancel();
        uninstall.ask();
        assert!(!uninstall.deletes_projects() && uninstall.projects().is_none());
    }

    #[test]
    fn an_uninstaller_that_does_not_open_is_said_in_the_window() {
        let mut uninstall = Uninstall::of(Way::Installer(PathBuf::from("unins000.exe")));
        assert!(uninstall.ask().is_some());
        uninstall.uninstaller_not_opened();
        assert!(uninstall.shown() && !uninstall.asks());
        assert!(uninstall.message().is_some_and(|(_, problem)| problem));
        assert!(uninstall.wait().is_none() && !uninstall.begin(1));
        assert!(uninstall.ask().is_some(), "it can be tried again");
        uninstall.cancel();
        assert!(!uninstall.shown());
    }

    #[test]
    fn only_a_window_that_asks_shows_a_question() {
        let uninstaller = PathBuf::from("unins000.exe");
        let mut installed = Uninstall::of(Way::Installer(uninstaller.clone()));
        assert!(installed.available());
        assert_eq!(installed.ask(), Some(uninstaller));
        assert!(!installed.shown());
        let mut none = Uninstall::of(Way::Unavailable);
        assert!(!none.available());
        assert_eq!(none.ask(), None);
        assert!(!none.shown());
    }
}
