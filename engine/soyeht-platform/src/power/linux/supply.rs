//! The power source from `/sys/class/power_supply`: one folder per supply, with a `type`
//! (`Mains`, `Battery`, `UPS`, `USB`), and for a battery its `status` and `capacity`, for mains
//! whether it is `online`.

use crate::power::Source;
use std::{fs, path::Path};

/// Where the kernel lists the supplies.
pub(super) const SUPPLIES: &str = "/sys/class/power_supply";

fn text(folder: &Path, name: &str) -> Option<String> {
    fs::read_to_string(folder.join(name))
        // ignored: a supply that does not show the file has no answer, which is what `None` says
        .ok()
        .map(|text| text.trim().to_owned())
}

/// The reading of the supplies under `root`. The computer runs on a battery when it has one that
/// is discharging and no mains supply says it is online.
pub(super) fn read(root: &Path) -> Source {
    // ignored: no list of supplies is a computer with no battery
    let Ok(entries) = fs::read_dir(root) else {
        return Source::MAINS;
    };
    let mut mains_online = false;
    let mut battery: Option<(bool, Option<u8>)> = None;
    // In name order, so that the same battery decides each time.
    let mut folders: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    folders.sort();
    for folder in folders {
        match text(&folder, "type").as_deref() {
            Some("Mains") => {
                mains_online |= text(&folder, "online").as_deref() == Some("1");
            }
            Some("Battery") if text(&folder, "scope").as_deref() != Some("Device") => {
                let discharging = text(&folder, "status").as_deref() == Some("Discharging");
                let percent = text(&folder, "capacity")
                    .and_then(|capacity| capacity.parse::<u8>().ok())
                    .filter(|percent| *percent <= 100);
                // The first system battery decides, the way a laptop with two reads as one.
                battery.get_or_insert((discharging, percent));
            }
            _ => (),
        }
    }
    match battery {
        Some((discharging, percent)) => Source {
            on_battery: discharging && !mains_online,
            percent,
        },
        None => Source::MAINS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::scratch_dir;

    fn supply(root: &Path, name: &str, files: &[(&str, &str)]) {
        let folder = root.join(name);
        fs::create_dir_all(&folder).unwrap();
        for (file, content) in files {
            fs::write(folder.join(file), format!("{content}\n")).unwrap();
        }
    }

    #[test]
    fn a_discharging_battery_with_no_mains_online_is_a_computer_on_battery() {
        let root = scratch_dir("supply-discharging");
        supply(&root, "AC", &[("type", "Mains"), ("online", "0")]);
        supply(
            &root,
            "BAT0",
            &[
                ("type", "Battery"),
                ("status", "Discharging"),
                ("capacity", "37"),
            ],
        );
        assert_eq!(
            read(&root),
            Source {
                on_battery: true,
                percent: Some(37)
            }
        );
    }

    #[test]
    fn the_first_battery_by_name_decides_whatever_the_order_of_the_folders() {
        let root = scratch_dir("supply-two");
        // Made in the other order: the listing of a folder says nothing about its names.
        supply(
            &root,
            "BAT1",
            &[
                ("type", "Battery"),
                ("status", "Discharging"),
                ("capacity", "80"),
            ],
        );
        supply(
            &root,
            "BAT0",
            &[
                ("type", "Battery"),
                ("status", "Discharging"),
                ("capacity", "12"),
            ],
        );
        for _ in 0..3 {
            assert_eq!(read(&root).percent, Some(12));
        }
    }

    #[test]
    fn mains_online_means_mains_whatever_the_battery_says() {
        let root = scratch_dir("supply-mains");
        supply(&root, "AC", &[("type", "Mains"), ("online", "1")]);
        supply(
            &root,
            "BAT0",
            &[
                ("type", "Battery"),
                ("status", "Charging"),
                ("capacity", "37"),
            ],
        );
        assert_eq!(
            read(&root),
            Source {
                on_battery: false,
                percent: Some(37)
            }
        );
    }

    #[test]
    fn a_computer_with_no_battery_and_a_device_battery_are_on_mains() {
        let root = scratch_dir("supply-none");
        supply(&root, "AC", &[("type", "Mains"), ("online", "1")]);
        // The battery of a wireless mouse is not the computer's.
        supply(
            &root,
            "hidpp",
            &[
                ("type", "Battery"),
                ("scope", "Device"),
                ("status", "Discharging"),
                ("capacity", "5"),
            ],
        );
        assert_eq!(read(&root), Source::MAINS);
        assert_eq!(read(&root.join("missing")), Source::MAINS);
    }
}
