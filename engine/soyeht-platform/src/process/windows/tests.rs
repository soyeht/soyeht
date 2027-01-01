use super::*;

fn line(program: &str, arguments: &[&str]) -> Result<String, UnsafeBatchArgument> {
    let line = command_line(Path::new(program), arguments.iter().map(OsStr::new))?;
    Ok(String::from_utf16_lossy(&line[..line.len() - 1]))
}

#[test]
fn batch_arguments_with_command_characters_are_quoted_whole() {
    assert_eq!(
        line(r"C:\t\a.cmd", &["a&b", "x|y", "c d", "<>^()", ""]).unwrap(),
        r#""C:\t\a.cmd" "a&b" "x|y" "c d" "<>^()" """#
    );
    assert!(line(r"C:\t\A.BAT", &["a&b"]).unwrap().ends_with(r#""a&b""#));
    assert_eq!(
        line(r"C:\t\a.cmd", &[r"D:\", r"C:\a\\", r"C:\a\b", "next"]).unwrap(),
        r#""C:\t\a.cmd" "D:\\" "C:\a\\\\" "C:\a\b" "next""#
    );
}

#[test]
fn a_batch_argument_that_could_end_the_quoting_or_expand_is_refused() {
    for unsafe_argument in ["a\"b", "50%", "%PATH%", "a\nb", "a\rb", "a\0b"] {
        assert_eq!(
            line(r"C:\t\a.cmd", &[unsafe_argument]),
            Err(UnsafeBatchArgument),
            "{unsafe_argument:?}"
        );
    }
    // The same text is a normal argument for a program that reads its own command line.
    assert_eq!(
        line(r"C:\t\a.exe", &["50%", "a b", "q\"t"]).unwrap(),
        r#""C:\t\a.exe" 50% "a b" "q\"t""#
    );
}

#[test]
fn dotted_program_names_append_windows_extensions_and_known_extensions_stay_as_is() {
    let directory = crate::testing::scratch_dir("win-resolve");
    let python = directory.join("python3.11.exe");
    std::fs::write(&python, "").unwrap();
    assert_eq!(
        with_extension(&directory.join("python3.11")),
        Some(python.clone())
    );
    assert_eq!(with_extension(&python), Some(python));
    // A name that already has a Windows extension does not get another one appended.
    std::fs::write(directory.join("tool.exe.cmd"), "").unwrap();
    assert_eq!(with_extension(&directory.join("tool.exe")), None);
    // An extensionless file does not shadow a `.cmd` next to it.
    std::fs::write(directory.join("npm"), "").unwrap();
    let npm_cmd = directory.join("npm.cmd");
    std::fs::write(&npm_cmd, "").unwrap();
    assert_eq!(with_extension(&directory.join("npm")), Some(npm_cmd));
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn empty_path_entries_are_skipped_instead_of_searching_the_current_folder() {
    let directory = crate::testing::scratch_dir("win-path-empty");
    // The tests run in the folder of the crate, which has a file of that name.
    let expected = directory.join("Cargo.toml");
    std::fs::write(&expected, "").unwrap();
    let mut command = Command::new("Cargo.toml");
    command.env("PATH", format!(";{}", directory.display()));
    assert_eq!(resolve(&command), expected);
    std::fs::remove_dir_all(&directory).unwrap();
}
