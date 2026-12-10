//! Whether what an account started goes on when its last session on the machine ends.
//!
//! An engine on a server is reached over SSH, and the person's only session there is the SSH one.
//! A service manager that belongs to the account's sessions stops with the last of them and takes
//! the engine, and every terminal and agent it holds, with it. Whether that happens is a setting of
//! the system, not of Soyeht, and only the system can say.

/// Whether this process and what it started keep running after the account's last session ends.
/// `None` when the system gives no answer.
///
/// On Linux a process that a systemd user manager started (a user unit, as the login service of
/// the engine is) is stopped with that manager, which ends with the account's last session unless
/// the account lingers (`loginctl enable-linger`). So: `Some(true)` under a user manager of a
/// lingering account, `Some(false)` under a user manager of one that does not linger, and `None`
/// for a process no user manager started (what becomes of it depends on settings this does not
/// read) and when the account has no name. macOS and Windows give no answer.
///
/// It reads two small files and the user database: a caller under a lock asks before it.
pub fn keeps_running_after_logout() -> Option<bool> {
    system::keeps_running_after_logout()
}

/// Whether this system ever answers [`keeps_running_after_logout`]. Where it does not, a caller
/// that would ask again later has nothing to ask.
pub fn can_answer() -> bool {
    system::CAN_ANSWER
}

#[cfg(target_os = "linux")]
mod system {
    use std::path::Path;

    pub(super) const CAN_ANSWER: bool = true;

    /// Where systemd's login manager keeps one empty file per lingering account.
    const LINGER: &str = "/var/lib/systemd/linger";
    const OWN_CGROUP: &str = "/proc/self/cgroup";

    pub(super) fn keeps_running_after_logout() -> Option<bool> {
        // ignored: a system that does not show the file gives no answer, which is what `None` says
        let cgroup = std::fs::read_to_string(OWN_CGROUP).ok()?;
        // ignored: a user database that cannot be read is no answer, and nothing is decided on it
        let name = crate::user::name().ok().flatten()?;
        answer(&cgroup, &name, Path::new(LINGER))
    }

    /// The answer for a process whose `/proc/self/cgroup` is `cgroup`, run by the account `name`,
    /// where `linger` is the directory of the lingering accounts.
    pub(super) fn answer(cgroup: &str, name: &str, linger: &Path) -> Option<bool> {
        if !under_user_manager(cgroup) || name.is_empty() || name.contains(['/', '\0']) {
            return None;
        }
        // ignored: a directory that cannot be read is no answer
        linger.join(name).try_exists().ok()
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
    pub(super) const CAN_ANSWER: bool = false;

    pub(super) fn keeps_running_after_logout() -> Option<bool> {
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_system_that_never_answers_gives_no_answer() {
        // Whatever the answer, asking is safe on every system the crate builds for.
        let answer = super::keeps_running_after_logout();
        assert!(super::can_answer() || answer.is_none());
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use super::super::system::{answer, under_user_manager};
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
            assert_eq!(answer(UNIT, "ana", &linger), Some(false));
            fs::write(linger.join("ana"), "").unwrap();
            assert_eq!(answer(UNIT, "ana", &linger), Some(true));
            assert_eq!(answer(UNIT, "bia", &linger), Some(false));
            fs::remove_dir_all(linger).unwrap();
        }

        #[test]
        fn a_process_no_user_manager_started_and_a_name_that_is_no_file_name_get_no_answer() {
            let linger = scratch_dir("linger-none");
            fs::write(linger.join("ana"), "").unwrap();
            assert_eq!(answer(SESSION, "ana", &linger), None);
            for name in ["", "../ana", "a/b"] {
                assert_eq!(answer(UNIT, name, &linger), None, "{name:?}");
            }
            fs::remove_dir_all(linger).unwrap();
        }
    }
}
