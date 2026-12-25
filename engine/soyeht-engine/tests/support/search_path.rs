//! A rig whose engine does not ask the machine's login shell where programs are, and the
//! stand-in harness programs a test puts on its search path.

use super::*;

impl Rig {
    /// Writes `file` as a stand-in harness program that runs `body`. The engine runs a harness
    /// with `--version` to learn it is there: that run answers and ends before `body`, so it
    /// cannot write over what a pane's start recorded.
    #[cfg(unix)]
    pub fn write_stand_in(file: &Path, body: &str) {
        write_script(
            file,
            &format!("#!/bin/sh\ncase \"$1\" in --version) echo stand-in; exit 0;; esac\n{body}"),
        );
    }

    /// The engine's own `PATH`, which it falls back to when its login shell does not answer in
    /// time. A rig with a shell of its own keeps the machine's folders out of it, as it does out
    /// of the shell's answer, so a busy host cannot make the engine find the machine's programs.
    pub fn engine_path(&self) -> std::ffi::OsString {
        if self.login_shell.is_none() {
            return test_path(&self.path);
        }
        std::env::join_paths([self.path.join("bin"), "/usr/bin".into(), "/bin".into()]).unwrap()
    }

    /// A rig whose engine searches the rig's `bin` and the system's, and nothing else. The machine's
    /// own login shell is not asked, so a `claude` or an `npx` it installs cannot stand in for the
    /// rig's fakes.
    #[cfg(unix)]
    pub fn with_own_search_path() -> Self {
        Self::with_login_folders(&[])
    }

    /// [`with_own_search_path`](Self::with_own_search_path) whose login shell also names
    /// `folders` of the rig, ahead of the rest. The engine's own `PATH` holds none of them.
    #[cfg(unix)]
    pub fn with_login_folders(folders: &[&str]) -> Self {
        Self::with_login_path(|root| {
            let search: String = folders
                .iter()
                .chain(&["bin"])
                .map(|folder| format!("{}:", root.join(folder).display()))
                .collect();
            format!("{search}/usr/bin:/bin")
        })
    }

    /// A rig whose login shell answers with the `PATH` that `answer` makes of the rig's folder.
    #[cfg(unix)]
    pub fn with_login_path(answer: impl FnOnce(&std::path::Path) -> String) -> Self {
        let mut rig = Self::new();
        let shell_directory = rig.path.join("shell");
        Self::write_login_shell(
            &shell_directory.join("bash"),
            "",
            &format!("'{}'", answer(&rig.path)),
        );
        rig.kill_engine();
        // The first engine may have logged its own choice before it was stopped; a test counts
        // only the choices of the engine that searches the rig's path. It also remembered the
        // launch `PATH` of this machine in the data directory, and an engine uses what it
        // remembers until its shell answers: left there, the engine that starts below would find
        // the machine's own `claude` and log it before the rig's shell answered, on a busy host.
        for stale in ["engine.log", "launch-path"] {
            if let Err(error) = fs::remove_file(rig.path.join(stale)) {
                assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "{error}");
            }
        }
        rig.login_shell = Some(shell_directory.join("bash"));
        // Its own home: an entry also searches the folders the vendors' installers use under the
        // home (`~/.local/bin`), where this machine may have a real program of the same name.
        let home = rig.path.join("home");
        fs::create_dir(&home).unwrap();
        rig.environment
            .push(("HOME".to_owned(), home.display().to_string()));
        rig.start();
        rig
    }

    /// Restarts the engine of a rig with a home of its own so that `contents` is its person's
    /// global git configuration, the file of that home.
    #[cfg(unix)]
    pub fn give_the_person_git_configuration(&mut self, contents: &str) {
        let config = self.path.join("home/.gitconfig");
        fs::write(&config, contents).unwrap();
        self.kill_engine();
        self.environment
            .push(("GIT_CONFIG_GLOBAL".to_owned(), config.display().to_string()));
        self.start();
    }

    /// A stand-in login shell, written in `directory`, that answers with the `PATH` the engine was
    /// started with: a program a test puts in the rig's `bin` stays ahead of the machine's, which a
    /// real login shell does not promise. An engine takes it as its `SHELL`.
    #[cfg(unix)]
    pub fn shell_keeping_path(directory: &std::path::Path) -> String {
        let shell = directory.join("keeps-path/bash");
        Self::write_login_shell(&shell, "", "\"$PATH\"");
        shell.display().to_string()
    }

    /// Writes the stand-in login shell `shell`, the one place that knows how the engine's probe
    /// is answered: it runs `startup`, the lines of the person's startup files, and answers the
    /// shell word `answer` as its `PATH`.
    #[cfg(unix)]
    pub fn write_login_shell(shell: &std::path::Path, startup: &str, answer: &str) {
        fs::create_dir_all(shell.parent().unwrap()).unwrap();
        write_script(
            shell,
            &format!("#!/bin/sh\n{startup}printf '\\036%s\\037' {answer}\n"),
        );
    }
}
