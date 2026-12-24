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
        let mut rig = Self::new();
        let shell_directory = rig.path.join("shell");
        fs::create_dir(&shell_directory).unwrap();
        write_script(
            &shell_directory.join("bash"),
            &format!(
                "#!/bin/sh\nprintf '\\036%s\\037' '{}:/usr/bin:/bin'\n",
                rig.path.join("bin").display()
            ),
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
}
