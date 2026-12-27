//! The systemd user units that start the engine and the supervisor on Linux: where they are,
//! the line that names a unit's program, and the removal of the units whose program is gone
//! (ADR 0121). Compiled on every system, so the rule is tested everywhere; only Linux runs it.

use std::path::{Path, PathBuf};

/// The line of a unit that makes systemd skip it, without a failure, when the program is gone.
/// The path follows, with `%` written `%%`.
pub const CONDITION: &str = "ConditionPathExists=";

/// What the name of every unit of the app begins with. `soyeht-service` tests that the unit
/// names of every profile of `contracts/profiles.json` do.
pub const NAME_PREFIX: &str = "soyeht-next";

/// The folder systemd reads a person's units from: below `$XDG_CONFIG_HOME` when that is an
/// absolute path, else below `~/.config`.
pub fn user_directory(home: &Path, config_home: Option<&Path>) -> PathBuf {
    config_home
        .filter(|path| path.is_absolute())
        .map_or_else(|| home.join(".config"), Path::to_owned)
        .join("systemd/user")
}

/// The app's unit that this process runs as, read from its control group; `None` for a process
/// started otherwise, and on a system with no control groups.
pub fn own_unit() -> Option<String> {
    // ignored: with no such file the process runs as no unit.
    unit_of_cgroup(&std::fs::read_to_string("/proc/self/cgroup").ok()?)
}

/// The unit named last on the control group line of `cgroup`, when it is a service of the app.
fn unit_of_cgroup(cgroup: &str) -> Option<String> {
    let name = cgroup
        .lines()
        .find_map(|line| line.strip_prefix("0::"))?
        .rsplit('/')
        .next()?;
    (name.starts_with(NAME_PREFIX) && name.ends_with(".service")).then(|| name.to_owned())
}

/// The program a unit's [`CONDITION`] line names.
pub fn program_of(unit: &str) -> Option<String> {
    unit.lines()
        .find_map(|line| line.strip_prefix(CONDITION))
        .map(|program| program.replace("%%", "%"))
}

/// Removes this person's units whose program was beside `program` and is gone, with the links
/// that start them at login.
#[cfg(target_os = "linux")]
pub(super) fn forget_gone(program: &Path) {
    // A relative `HOME` would name units below the current folder.
    let home = std::env::home_dir().filter(|home| home.is_absolute());
    let (Some(home), Some(folder)) = (home, program.parent()) else {
        return;
    };
    let config_home = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    forget(
        &user_directory(&home, config_home.as_deref()),
        folder,
        || std::thread::sleep(super::watching::POLL),
    );
}

/// Removes, from the unit folder `units`, every unit of the app whose program was in `folder`
/// and stays missing for as many looks as the watched program did, waiting with `pause` before
/// each. A unit of another folder, such as another build's, stays.
#[cfg(any(test, target_os = "linux"))]
fn forget(units: &Path, folder: &Path, mut pause: impl FnMut()) {
    use crate::log;
    use std::{fs, io};

    let mut gone = units_of(units, folder);
    if gone.is_empty() {
        return;
    }
    for _ in 0..super::watching::MISSES {
        pause();
        gone.retain(|(_, program)| !super::watching::present(program));
    }
    for (name, _) in gone {
        let (mut removed, mut failed) = (false, false);
        // The link first: a unit without its link is inert, a link without its unit is litter.
        for file in [
            units.join("default.target.wants").join(&name),
            units.join(&name),
        ] {
            match fs::remove_file(&file) {
                Ok(()) => removed = true,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    failed = true;
                    log::failure("program.unit_not_removed", &error);
                }
            }
        }
        // The other program of the folder may have removed them first.
        if removed && !failed {
            log::event("program.unit_removed", &[]);
        }
    }
}

/// The app's units in `units` that start a program in `folder` which is missing now, each with
/// that program.
#[cfg(any(test, target_os = "linux"))]
fn units_of(units: &Path, folder: &Path) -> Vec<(std::ffi::OsString, PathBuf)> {
    use crate::log;
    use std::{fs, io};

    let entries = match fs::read_dir(units) {
        Ok(entries) => entries,
        // No unit was ever written here.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            log::failure("program.units_unreadable", &error);
            return Vec::new();
        }
    };
    let mut found = Vec::new();
    // An entry the folder's listing cannot give is a unit left alone, which is the safe side.
    for entry in entries.filter_map(std::result::Result::ok) {
        let name = entry.file_name();
        let ours = name
            .to_str()
            .is_some_and(|name| name.starts_with(NAME_PREFIX) && name.ends_with(".service"));
        if !ours {
            continue;
        }
        // A unit that cannot be read names no program, and stays.
        let program = match fs::read_to_string(entry.path()) {
            Ok(text) => program_of(&text).map(PathBuf::from),
            Err(error) => {
                log::failure("program.unit_unreadable", &error);
                continue;
            }
        };
        if let Some(program) = program
            && program.parent() == Some(folder)
            && !super::watching::present(&program)
        {
            found.push((name, program));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::scratch_dir;
    use std::fs;

    #[test]
    fn the_program_is_read_back_from_the_condition_line() {
        let unit =
            "[Unit]\nDescription=x\nConditionPathExists=/opt/50%%/soyeht-engine\n\n[Service]\n";
        assert_eq!(program_of(unit).as_deref(), Some("/opt/50%/soyeht-engine"));
        assert_eq!(program_of("[Unit]\nDescription=x\n"), None);
    }

    #[test]
    fn a_process_knows_the_unit_of_the_app_it_runs_as() {
        let slice = "0::/user.slice/user-1000.slice/user@1000.service/app.slice";
        assert_eq!(
            unit_of_cgroup(&format!("{slice}/soyeht-next-proof.service\n")).as_deref(),
            Some("soyeht-next-proof.service")
        );
        for other in [
            format!("{slice}/soyeht-proof-window.service"),
            format!("{slice}/app-gnome-com.soyeht.next-42.scope"),
            "0::/user.slice/user-1000.slice/session-3.scope".to_owned(),
            "1:name=systemd:/soyeht-next-proof.service".to_owned(),
        ] {
            assert_eq!(unit_of_cgroup(&other), None, "{other}");
        }
    }

    #[test]
    fn the_units_folder_follows_an_absolute_config_home_only() {
        let home = Path::new("/home/a");
        let named = crate::testing::rooted("/cfg");
        assert_eq!(
            user_directory(home, Some(&named)),
            named.join("systemd/user")
        );
        for config_home in [None, Some(Path::new("relative"))] {
            assert_eq!(
                user_directory(home, config_home),
                Path::new("/home/a/.config/systemd/user")
            );
        }
    }

    /// A unit named `name` that starts `program`, with its login link.
    fn unit(units: &Path, name: &str, program: &Path) {
        let wants = units.join("default.target.wants");
        fs::create_dir_all(&wants).unwrap();
        let condition = program.display().to_string().replace('%', "%%");
        fs::write(
            units.join(name),
            format!("[Unit]\n{CONDITION}{condition}\n"),
        )
        .unwrap();
        fs::write(wants.join(name), "link").unwrap();
    }

    #[test]
    fn a_program_that_comes_back_while_it_is_looked_for_keeps_its_unit() {
        let root = scratch_dir("forget-back");
        let (units, folder) = (root.join("units"), root.join("programs"));
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join("soyeht-engine");
        unit(&units, "soyeht-next-one.service", &program);
        let mut looks = 0;
        forget(&units, &folder, || {
            looks += 1;
            if looks == 2 {
                fs::write(&program, "upgraded").unwrap();
            }
        });
        assert!(units.join("soyeht-next-one.service").is_file());
        assert_eq!(looks, 3);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_the_apps_units_of_the_gone_folder_whose_program_is_missing_are_removed() {
        let root = scratch_dir("forget-units");
        let (units, removed, kept) = (root.join("units"), root.join("gone"), root.join("other"));
        fs::create_dir_all(&removed).unwrap();
        fs::create_dir_all(&kept).unwrap();
        fs::write(removed.join("soyeht-ptyd"), "still here").unwrap();
        fs::write(kept.join("soyeht-engine"), "another build").unwrap();
        unit(
            &units,
            "soyeht-next-one.service",
            &removed.join("soyeht-engine"),
        );
        unit(
            &units,
            "soyeht-next-two.service",
            &removed.join("soyeht-ptyd"),
        );
        unit(
            &units,
            "soyeht-next-three.service",
            &kept.join("soyeht-engine"),
        );
        unit(&units, "other.service", &removed.join("soyeht-engine"));

        forget(&units, &removed, || {});

        let mut left: Vec<String> = fs::read_dir(&units)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "default.target.wants",
                "other.service",
                "soyeht-next-three.service",
                "soyeht-next-two.service",
            ]
        );
        let link = units.join("default.target.wants/soyeht-next-one.service");
        assert!(!link.exists());

        // The supervisor's program goes too: its unit follows.
        fs::remove_dir_all(&removed).unwrap();
        forget(&units, &removed, || {});
        assert!(!units.join("soyeht-next-two.service").exists());
        // A folder that never held a unit is not an error.
        forget(&root.join("none"), &removed, || {});
        fs::remove_dir_all(&root).unwrap();
    }
}
