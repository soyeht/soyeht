//! The command line of the program that builds a package (`soyeht-avatar-build build`): one list for
//! the engine, which runs the program, and for the test that runs the real program with the engine's
//! exact arguments, so a flag that is renamed in one place fails there.

use std::{ffi::OsString, path::Path};

/// The arguments of `soyeht-avatar-build` for a build of the engine's: the data folder, then the
/// command and its flags, the progress file last.
pub fn build_arguments(
    data: &Path,
    source: &Path,
    frames: &Path,
    out: &Path,
    progress_file: &Path,
) -> Vec<OsString> {
    let flag = |name: &str, value: &Path| [OsString::from(name), value.as_os_str().to_owned()];
    ["--data-dir"]
        .map(OsString::from)
        .into_iter()
        .chain([data.as_os_str().to_owned(), OsString::from("build")])
        .chain(flag("--source", source))
        .chain(flag("--frames", frames))
        .chain(flag("--out", out))
        .chain(flag("--progress-file", progress_file))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arguments_are_the_data_folder_the_command_and_each_flag_with_its_value() {
        fn at(name: &str) -> &Path {
            Path::new(name)
        }
        let arguments = build_arguments(at("d"), at("s.png"), at("f"), at("o"), at("p.json"));
        assert_eq!(
            arguments,
            [
                "--data-dir",
                "d",
                "build",
                "--source",
                "s.png",
                "--frames",
                "f",
                "--out",
                "o",
                "--progress-file",
                "p.json"
            ]
        );
    }
}
