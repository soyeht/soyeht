//! Whether what an account started goes on when its last session on the machine ends.
//!
//! An engine on a server is reached over SSH, and the person's only session there is the SSH one.
//! A service manager that belongs to the account's sessions stops with the last of them and takes
//! the engine, and every terminal and agent it holds, with it. Whether that happens is a setting of
//! the system, not of Soyeht, and only the system can say.

use std::path::PathBuf;

/// Where the system keeps the answer for this process: found once, when the process starts, and
/// asked again for as long as it runs, because an administrator can change the answer.
///
/// On Linux a process that a systemd user manager started (a user unit, as the login service of
/// the engine is) is stopped with that manager, which ends with the account's last session unless
/// the account lingers (`loginctl enable-linger`). So there is an answer only for a process under
/// a user manager, and it is whether the account lingers. A process no user manager started has
/// none (what becomes of it depends on settings this does not read), and neither have macOS and
/// Windows.
#[derive(Debug)]
pub struct Lingering {
    /// The file that is there while the account lingers.
    file: PathBuf,
}

impl Lingering {
    /// The answer's place for this process, run by the account named `account`, or `None` when
    /// the system has no answer for it and never will. It reads one small file of the process.
    pub fn of(account: &str) -> Option<Self> {
        system::lingering(account)
    }

    /// Whether this process and what it started keep running after the account's last session
    /// ends, now. `None` when the system does not say. It looks for one local file.
    pub fn keeps_running_after_logout(&self) -> Option<bool> {
        // ignored: a directory that cannot be read is no answer
        self.file.try_exists().ok()
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::Lingering;
    use std::path::Path;

    /// Where systemd's login manager keeps one empty file per lingering account.
    const LINGER: &str = "/var/lib/systemd/linger";
    const OWN_CGROUP: &str = "/proc/self/cgroup";

    pub(super) fn lingering(account: &str) -> Option<Lingering> {
        // ignored: a system that does not show the file gives no answer, which is what `None` says
        let cgroup = std::fs::read_to_string(OWN_CGROUP).ok()?;
        place(&cgroup, account, Path::new(LINGER))
    }

    /// The answer's place for a process whose `/proc/self/cgroup` is `cgroup`, run by the account
    /// `name`, where `linger` is the directory of the lingering accounts. A name that is not the
    /// name of a file in that directory has no place.
    pub(super) fn place(cgroup: &str, name: &str, linger: &Path) -> Option<Lingering> {
        let names_a_file = !matches!(name, "" | "." | "..") && !name.contains(['/', '\0']);
        (under_user_manager(cgroup) && names_a_file).then(|| Lingering {
            file: linger.join(name),
        })
    }

    /// Whether a control group path of the process lies under a systemd user manager's own unit,
    /// `user@<uid>.service`. A login session's processes are under `session-<n>.scope` instead.
    pub(super) fn under_user_manager(cgroup: &str) -> bool {
        cgroup.lines().any(|line| {
            // `hierarchy-id:controllers:path`; the path may itself hold colons.
            line.splitn(3, ':').nth(2).is_some_and(|path| {
                path.split('/').any(|part| {
                    part.strip_prefix("user@")
                        .and_then(|rest| rest.strip_suffix(".service"))
                        .is_some_and(|uid| {
                            !uid.is_empty() && uid.bytes().all(|b| b.is_ascii_digit())
                        })
                })
            })
        })
    }
}

#[cfg(not(target_os = "linux"))]
mod system {
    pub(super) fn lingering(_account: &str) -> Option<super::Lingering> {
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_linux_has_a_place_for_the_answer() {
        // Asking is safe on every system the crate builds for, whatever it finds.
        let place = super::Lingering::of("ana");
        assert!(cfg!(target_os = "linux") || place.is_none());
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use super::super::system::{place, under_user_manager};
        use crate::testing::scratch_dir;
        use std::fs;

        const UNIT: &str =
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/engine.service\n";
        const SESSION: &str = "0::/user.slice/user-1000.slice/session-12.scope\n";

        #[test]
        fn a_user_unit_is_under_the_user_manager_and_a_login_session_is_not() {
            assert!(under_user_manager(UNIT));
            assert!(under_user_manager(
                "12:pids:/user.slice/user-1000.slice/user@1000.service/init.scope\n1:name=systemd:/\n"
            ));
            for other in [
                SESSION,
                "0::/system.slice/sshd.service\n",
                "0::/user.slice/user-1000.slice/user@.service\n",
                "0::/user.slice/user-1000.slice/user@abc.service\n",
                "0::/docker/user@1000.services\n",
                "",
            ] {
                assert!(!under_user_manager(other), "{other:?}");
            }
        }

        #[test]
        fn a_user_unit_keeps_running_only_when_its_account_lingers() {
            let linger = scratch_dir("linger");
            let ana = place(UNIT, "ana", &linger).unwrap();
            assert_eq!(ana.keeps_running_after_logout(), Some(false));
            // The place is found once and the answer follows the file.
            fs::write(linger.join("ana"), "").unwrap();
            assert_eq!(ana.keeps_running_after_logout(), Some(true));
            let bia = place(UNIT, "bia", &linger).unwrap();
            assert_eq!(bia.keeps_running_after_logout(), Some(false));
            fs::remove_dir_all(linger).unwrap();
        }

        #[test]
        fn a_process_no_user_manager_started_and_a_name_that_is_no_file_name_have_no_place() {
            let linger = scratch_dir("linger-none");
            fs::write(linger.join("ana"), "").unwrap();
            assert!(place(SESSION, "ana", &linger).is_none());
            for name in ["", ".", "..", "../ana", "a/b"] {
                assert!(place(UNIT, name, &linger).is_none(), "{name:?}");
            }
            fs::remove_dir_all(linger).unwrap();
        }
    }
}
