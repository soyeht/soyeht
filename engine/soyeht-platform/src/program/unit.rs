//! The systemd user units that start the engine and the supervisor on Linux: where they are,
//! the line that names a unit's program, and the removal of the units whose program is gone
//! (ADR 0121). Compiled on every system, so the rule is tested everywhere; only Linux runs it.

use std::path::{Path, PathBuf};

/// The line of a unit that makes systemd skip it, without a failure, when the program is gone.
/// The path follows, with `%` written `%%`.
pub const CONDITION: &str = "ConditionPathExists=";

/// The folder systemd reads a person's units from: below `$XDG_CONFIG_HOME` when that is an
/// absolute path, else below `~/.config`.
pub fn user_directory(home: &Path, config_home: Option<&Path>) -> PathBuf {
    config_home
        .filter(|path| path.is_absolute())
        .map_or_else(|| home.join(".config"), Path::to_owned)
        .join("systemd/user")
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
    let (Some(home), Some(folder)) = (std::env::home_dir(), program.parent()) else {
        return;
    };
    let config_home = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    forget(&user_directory(&home, config_home.as_deref()), folder);
}

/// Removes, from the unit folder `units`, every unit of the app whose program was in `folder`
/// and is not there any more. A unit of another folder, such as another build's, stays.
#[cfg(any(test, target_os = "linux"))]
fn forget(units: &Path, folder: &Path) {
    use crate::log;
    use std::{fs, io};

    // What the name of every unit of the app begins with (`contracts/profiles.json`).
    const PREFIX: &str = "soyeht-next";

    let entries = match fs::read_dir(units) {
        Ok(entries) => entries,
        // No unit was ever written here.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        Err(error) => return log::failure("program.units_unreadable", &error),
    };
    for entry in entries.filter_map(std::result::Result::ok) {
        let name = entry.file_name();
        let ours = name
            .to_str()
            .is_some_and(|name| name.starts_with(PREFIX) && name.ends_with(".service"));
        if !ours {
            continue;
        }
        // A unit that cannot be read names no program, and stays.
        let program = match fs::read_to_string(entry.path()) {
            Ok(text) => program_of(&text),
            Err(error) => {
                crate::log::failure("program.unit_unreadable", &error);
                continue;
            }
        };
        let Some(program) = program else {
            continue;
        };
        let program = Path::new(&program);
        if program.parent() != Some(folder) || super::watching::present(program) {
            continue;
        }
        // The link first: a unit without its link is inert, a link without its unit is litter.
        for file in [units.join("default.target.wants").join(&name), entry.path()] {
            match fs::remove_file(&file) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => log::failure("program.unit_not_removed", &error),
            }
        }
        log::event("program.unit_removed", &[]);
    }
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
    fn the_units_folder_follows_an_absolute_config_home_only() {
        let home = Path::new("/home/a");
        assert_eq!(
            user_directory(home, Some(Path::new("/cfg"))),
            Path::new("/cfg/systemd/user")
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

        forget(&units, &removed);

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
        forget(&units, &removed);
        assert!(!units.join("soyeht-next-two.service").exists());
        // A folder that never held a unit is not an error.
        forget(&root.join("none"), &removed);
        fs::remove_dir_all(&root).unwrap();
    }
}
