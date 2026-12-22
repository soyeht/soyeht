//! "Uninstall Soyeht…" (ADR 0118): what the window does when a person asks to remove the app.
//!
//! The window removes nothing itself. On an installed Windows copy it opens the installer's
//! uninstaller, which asks whether to keep the data and is the one path there (ADR 0123).
//! Anywhere else it asks, runs the `soyeht` program beside it, which starts a program of its own
//! that waits for the window to end, and closes.

use crate::{
    autostart::program_file,
    diagnostics::{Failure, ask_within},
    login_start,
};
use soyeht_protocol::{
    client_policy::{
        UNINSTALL_APP_IMAGE_NOTE, UNINSTALL_NOT_STARTED, UNINSTALL_PACKAGE_NOTE, UNINSTALL_WORKING,
    },
    data_directory::APPIMAGE_FOLDER,
};
use std::{
    io,
    path::{Path, PathBuf},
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
    /// This copy has neither.
    Unavailable,
}

/// The way for the program that is running.
pub fn way() -> Way {
    // A system that cannot say where this program is has no folder to look in.
    std::env::current_exe().map_or(Way::Unavailable, |executable| {
        way_of(&executable, cfg!(windows))
    })
}

fn way_of(executable: &Path, windows: bool) -> Way {
    let Some(folder) = executable.parent() else {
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
        afterwards: afterwards(executable),
    }
}

/// What the uninstall leaves of this copy: the AppImage file a copy was made from, or the package
/// that owns a program installed under `/usr`.
fn afterwards(executable: &Path) -> Option<&'static str> {
    let above = executable.parent().and_then(Path::parent);
    if above.and_then(Path::file_name) == Some(APPIMAGE_FOLDER.as_ref()) {
        Some(UNINSTALL_APP_IMAGE_NOTE)
    } else if executable.starts_with("/usr") {
        Some(UNINSTALL_PACKAGE_NOTE)
    } else {
        None
    }
}

/// Opens the installer's uninstaller, which outlives this window and ends it.
pub fn open_installer(uninstaller: &Path) -> io::Result<()> {
    let log = std::env::temp_dir().join("soyeht-next-uninstaller.log");
    soyeht_platform::process::detached::spawn_detached(uninstaller, &[], &log).map(drop)
}

/// Starts the uninstall of the profile this window runs as, which waits for this process to end:
/// the window closes when this returns. Blocks while `soyeht` checks what it would refuse.
pub fn start(delete_data: bool) -> Result<(), Failure> {
    let arguments = arguments(delete_data, std::process::id());
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    ask_within(&arguments, login_start::LIMITS).map(drop)
}

/// The arguments after the profile's own.
fn arguments(delete_data: bool, window: u32) -> Vec<String> {
    let data: &[&str] = if delete_data {
        &["--delete-data", "--yes"]
    } else {
        &[]
    };
    let rest = ["--remove-app", "--detach", "--after"];
    ["uninstall"]
        .iter()
        .chain(data)
        .chain(&rest)
        .map(|argument| (*argument).to_owned())
        .chain([window.to_string()])
        .collect()
}

/// Where the question is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    Closed,
    Asking,
    Working,
    /// `soyeht` refused or did not run: nothing was changed.
    NotStarted,
}

/// What the window keeps: how this copy is removed, and the question while it is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uninstall {
    way: Way,
    phase: Phase,
}

impl Uninstall {
    /// For the program that is running.
    pub fn here() -> Self {
        Self::of(way())
    }

    fn of(way: Way) -> Self {
        Self {
            way,
            phase: Phase::Closed,
        }
    }

    /// Whether this copy of the app can be removed from the window.
    pub fn available(&self) -> bool {
        self.way != Way::Unavailable
    }

    pub fn shown(&self) -> bool {
        self.phase != Phase::Closed
    }

    pub fn working(&self) -> bool {
        self.phase == Phase::Working
    }

    /// The person asked: the installer's uninstaller to open, or nothing when the window asks
    /// the question itself (or has no way at all).
    pub fn ask(&mut self) -> Option<PathBuf> {
        match &self.way {
            Way::Installer(uninstaller) => return Some(uninstaller.clone()),
            Way::Ask { .. } if self.phase == Phase::Closed => self.phase = Phase::Asking,
            Way::Ask { .. } | Way::Unavailable => {}
        }
        None
    }

    /// Closes the question, which an uninstall under way does not do.
    pub fn cancel(&mut self) {
        if self.phase != Phase::Working {
            self.phase = Phase::Closed;
        }
    }

    /// Takes an answer: false means do nothing.
    pub fn begin(&mut self) -> bool {
        if !matches!(self.phase, Phase::Asking | Phase::NotStarted) {
            return false;
        }
        self.phase = Phase::Working;
        true
    }

    pub fn not_started(&mut self) {
        self.phase = Phase::NotStarted;
    }

    /// What is left for the person to remove afterwards, when something is.
    pub fn afterwards(&self) -> Option<&'static str> {
        match self.way {
            Way::Ask { afterwards } => afterwards,
            Way::Installer(_) | Way::Unavailable => None,
        }
    }

    /// The sentence over the buttons, if there is one to say, and whether it reports a problem.
    pub fn message(&self) -> Option<(&'static str, bool)> {
        match self.phase {
            Phase::Closed | Phase::Asking => None,
            Phase::Working => Some((UNINSTALL_WORKING, false)),
            Phase::NotStarted => Some((UNINSTALL_NOT_STARTED, true)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A folder with the files named, removed by the caller's next run.
    fn folder(label: &str, files: &[&str]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("next-way-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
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
            way_of(&executable, true),
            Way::Installer(root.join(WINDOWS_UNINSTALLER))
        );
        assert_eq!(way_of(&executable, false), Way::Ask { afterwards: None });
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_copy_with_no_command_line_offers_nothing() {
        let root = folder("none", &[]);
        assert_eq!(
            way_of(&root.join("soyeht-desktop"), false),
            Way::Unavailable
        );
        assert_eq!(way_of(&root.join("soyeht-desktop"), true), Way::Unavailable);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_is_left_to_remove_depends_on_where_the_program_is() {
        let copied = Path::new("/home/a/.local/share")
            .join(APPIMAGE_FOLDER)
            .join("programs/soyeht-desktop");
        assert_eq!(afterwards(&copied), Some(UNINSTALL_APP_IMAGE_NOTE));
        let packaged = Path::new("/usr/lib/soyeht/soyeht-desktop");
        assert_eq!(afterwards(packaged), Some(UNINSTALL_PACKAGE_NOTE));
        assert_eq!(afterwards(Path::new("/opt/build/soyeht-desktop")), None);
    }

    #[test]
    fn the_command_waits_for_this_window_and_deletes_only_when_asked() {
        assert_eq!(
            arguments(false, 7),
            ["uninstall", "--remove-app", "--detach", "--after", "7"]
        );
        assert_eq!(
            arguments(true, 7),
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
    fn a_question_is_answered_once_and_a_refusal_can_be_tried_again() {
        let mut uninstall = Uninstall::of(Way::Ask {
            afterwards: Some(UNINSTALL_PACKAGE_NOTE),
        });
        assert!(!uninstall.begin(), "nothing was asked");
        assert_eq!(uninstall.ask(), None);
        assert!(uninstall.shown() && uninstall.message().is_none());
        assert_eq!(uninstall.afterwards(), Some(UNINSTALL_PACKAGE_NOTE));
        assert!(uninstall.begin());
        assert!(!uninstall.begin());
        uninstall.cancel();
        assert!(uninstall.working(), "an uninstall under way is not closed");
        assert_eq!(uninstall.message(), Some((UNINSTALL_WORKING, false)));
        uninstall.not_started();
        assert_eq!(uninstall.message(), Some((UNINSTALL_NOT_STARTED, true)));
        assert!(uninstall.begin());
        uninstall.not_started();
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
