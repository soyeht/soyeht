//! Who is running this process.

use std::{io, path::PathBuf};

/// A stable text identity of the user running this process: the numeric user id on Unix and
/// the security identifier (SID) on Windows.
pub fn id() -> io::Result<String> {
    system::id()
}

/// The numeric user id this process runs as (the effective one), the single place that asks the
/// kernel for it.
#[cfg(unix)]
pub(crate) fn effective_id() -> u32 {
    // SAFETY: geteuid has no arguments or memory preconditions.
    unsafe { libc::geteuid() }
}

/// The name of the account this process runs as, as the system's user database gives it (Unix)
/// or as the session names it (Windows). `None` when the account has no entry, as a bare user
/// id in a container has none.
///
/// The lookup may reach a directory service: a caller under a lock asks once, before it.
///
/// # Errors
/// The error of the user database when it could not be read.
pub fn name() -> io::Result<Option<String>> {
    system::name()
}

/// The home folder the user database names for this account, whatever `HOME` says. `None` when
/// the account has no entry.
///
/// # Errors
/// The error of the user database when it could not be read; `Unsupported` on Windows, which
/// has no such database.
pub fn account_home() -> io::Result<Option<PathBuf>> {
    system::account_home()
}

/// The shell a person's terminals and shell probes start, chosen by one rule on every caller.
///
/// On Unix: `$SHELL` when it names an existing absolute file (the login sets it; a program a
/// desktop session or a service started may carry none, or a stale one), else the shell the
/// account's entry in the user database names, unless that shell exists to refuse a login
/// (`nologin`, `false`) or is not an existing absolute file, else the first `bash` there is,
/// else the POSIX `sh`. A path that is not UTF-8 is never chosen, so the result can always be an
/// argument of a command line. The user database is asked only when `$SHELL` is not usable, and its
/// answer is remembered for the life of the process, so a caller on a hot path or under a lock
/// asks it once at start (the lookup may reach a directory service) and never again.
///
/// Windows has no login shell: it returns an `Unsupported` error.
///
/// # Errors
/// `Unsupported` on Windows; a `NotFound` error on a Unix host that has not even a `sh`.
pub fn preferred_shell() -> io::Result<PathBuf> {
    system::preferred_shell()
}

/// The environment block Windows builds anew from the registry for this process's account,
/// skipping the hidden entries whose names begin with `=`.
///
/// # Errors
/// The system's error when the process token or environment block cannot be opened.
#[cfg(windows)]
pub fn environment() -> io::Result<Vec<(std::ffi::OsString, std::ffi::OsString)>> {
    system::environment()
}

#[cfg(unix)]
mod system {
    use std::{
        ffi::{CStr, OsStr, OsString},
        io,
        os::unix::ffi::OsStrExt as _,
        path::{Path, PathBuf},
        ptr,
        sync::OnceLock,
    };

    /// The largest buffer `getpwuid_r` is offered: a record is a few hundred bytes.
    const MAX_RECORD: usize = 1 << 20;

    pub(super) fn preferred_shell() -> io::Result<PathBuf> {
        choose_shell(std::env::var_os("SHELL"), account_shell, LAST_RESORTS)
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    /// The shells tried, in this order, when neither `$SHELL` nor the account names a usable one.
    const LAST_RESORTS: &[&str] = &["/bin/bash", "/usr/bin/bash", "/bin/sh"];

    /// The shell the user database names for this account, read once per process. A failed
    /// lookup is logged by kind and names none, which is correct here: the fallbacks after it
    /// start a shell all the same.
    fn account_shell() -> Option<PathBuf> {
        static ACCOUNT: OnceLock<Option<PathBuf>> = OnceLock::new();
        ACCOUNT
            .get_or_init(|| match login_shell() {
                Ok(shell) => shell,
                Err(error) => {
                    crate::log::failure("platform.login_shell_lookup_failed", &error);
                    None
                }
            })
            .clone()
    }

    /// An account shell that exists to refuse a login: starting it ends the terminal at once.
    fn refuses_login(shell: &Path) -> bool {
        matches!(
            shell.file_name().and_then(|name| name.to_str()),
            Some("nologin" | "false")
        )
    }

    /// `environment`, else `account()` (asked only when `environment` is not usable), each only
    /// when it names an existing absolute file with a UTF-8 path, else the first of `last_resorts`
    /// that is a file; `None` when there is none.
    fn choose_shell(
        environment: Option<OsString>,
        account: impl FnOnce() -> Option<PathBuf>,
        last_resorts: &[&str],
    ) -> Option<PathBuf> {
        let usable = |shell: PathBuf| {
            (shell.is_absolute() && shell.to_str().is_some() && shell.is_file()).then_some(shell)
        };
        environment
            .map(PathBuf::from)
            .and_then(usable)
            .or_else(|| {
                account()
                    .filter(|shell| !refuses_login(shell))
                    .and_then(usable)
            })
            .or_else(|| {
                last_resorts
                    .iter()
                    .map(PathBuf::from)
                    .find(|candidate| candidate.is_file())
            })
    }

    fn login_shell() -> io::Result<Option<PathBuf>> {
        Ok(account_field(|record| record.pw_shell)?
            .map(|shell| PathBuf::from(OsStr::from_bytes(&shell))))
    }

    pub(super) fn account_home() -> io::Result<Option<PathBuf>> {
        Ok(account_field(|record| record.pw_dir)?
            .map(|home| PathBuf::from(OsStr::from_bytes(&home))))
    }

    pub(super) fn name() -> io::Result<Option<String>> {
        Ok(account_field(|record| record.pw_name)?
            .map(|name| String::from_utf8_lossy(&name).into_owned()))
    }

    /// One text field of this account's entry in the user database: `None` when the account has
    /// no entry, or the field is absent or empty.
    fn account_field(
        field: impl Fn(&libc::passwd) -> *mut libc::c_char,
    ) -> io::Result<Option<Vec<u8>>> {
        // SAFETY: sysconf only reads a limit.
        let hint = unsafe { libc::sysconf(libc::_SC_GETPW_R_SIZE_MAX) };
        // -1 (no limit known) or 0 asks for the usual size.
        let mut size = match usize::try_from(hint) {
            Ok(size) if size > 0 => size,
            _ => 1024,
        };
        let user = super::effective_id();
        loop {
            let mut buffer = vec![0_u8; size];
            // SAFETY: an all-zero passwd is a valid value to be overwritten (null pointers).
            let mut record: libc::passwd = unsafe { std::mem::zeroed() };
            let mut found: *mut libc::passwd = ptr::null_mut();
            // SAFETY: `record` and `buffer` outlive the call, `buffer.len()` is the size given,
            // and `found` is an out pointer.
            let status = unsafe {
                libc::getpwuid_r(
                    user,
                    &mut record,
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                    &mut found,
                )
            };
            match status {
                0 if found.is_null() => return Ok(None),
                0 => {
                    let text = field(&record);
                    if text.is_null() {
                        return Ok(None);
                    }
                    // SAFETY: on success a field of the record is a NUL-terminated string inside
                    // `buffer`, which is alive here; it is copied before the buffer is dropped.
                    let text = unsafe { CStr::from_ptr(text) }.to_bytes();
                    return Ok((!text.is_empty()).then(|| text.to_vec()));
                }
                libc::ERANGE if size < MAX_RECORD => size *= 2,
                code => return Err(io::Error::from_raw_os_error(code)),
            }
        }
    }

    pub(super) fn id() -> io::Result<String> {
        Ok(super::effective_id().to_string())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::testing::scratch_dir;
        use std::{ffi::OsStr, fs};

        /// A file named `name` in `directory`, standing for a shell.
        fn shell_named(directory: &Path, name: &str) -> PathBuf {
            let path = directory.join(name);
            fs::write(&path, "#!/bin/sh\n").unwrap();
            path
        }

        fn text(path: &Path) -> &str {
            path.to_str().unwrap()
        }

        fn must_not_be_asked() -> Option<PathBuf> {
            panic!("the lookup reads a directory service")
        }

        #[test]
        fn the_account_login_shell_is_read_from_the_user_database_not_the_environment() {
            // A CI container may run as a user with no entry or no shell; an entry names a program.
            if let Some(shell) = login_shell().unwrap() {
                assert!(shell.is_absolute(), "{shell:?}");
            }
        }

        #[test]
        fn the_account_name_is_read_from_the_user_database() {
            // A CI container may run as a user with no entry; an entry has a name of one line.
            if let Some(name) = name().unwrap() {
                assert!(
                    !name.is_empty() && !name.contains(['\n', '\0', '/']),
                    "{name:?}"
                );
            }
        }

        #[test]
        fn the_shell_variable_beats_the_account_and_the_account_is_not_asked() {
            let directory = scratch_dir("shell-variable");
            let mine = shell_named(&directory, "fish");
            assert_eq!(
                choose_shell(Some(mine.clone().into()), must_not_be_asked, &[]),
                Some(mine)
            );
            fs::remove_dir_all(directory).unwrap();
        }

        #[test]
        fn a_stale_shell_variable_falls_back_to_the_account_shell() {
            let directory = scratch_dir("stale-variable");
            let account = shell_named(&directory, "zsh");
            for stale in [
                None,
                Some(OsString::new()),
                Some("zsh".into()),
                Some("/nowhere/at/all/zsh".into()),
                // A directory is not a shell.
                Some(directory.as_os_str().to_owned()),
            ] {
                assert_eq!(
                    choose_shell(stale.clone(), || Some(account.clone()), &[]),
                    Some(account.clone()),
                    "{stale:?}"
                );
            }
            fs::remove_dir_all(directory).unwrap();
        }

        #[test]
        fn a_shell_whose_path_is_not_text_is_never_chosen() {
            let directory = scratch_dir("not-utf8");
            let name = OsStr::from_bytes(b"sh-\xff\xfe");
            let odd = directory.join(name);
            // Some file systems (APFS) refuse a name that is not UTF-8; there is nothing to test.
            if fs::write(&odd, "#!/bin/sh\n").is_err() {
                fs::remove_dir_all(directory).unwrap();
                return;
            }
            assert!(odd.is_file() && odd.to_str().is_none());
            let account = shell_named(&directory, "zsh");
            // As `$SHELL`, it is passed over for the account's shell.
            assert_eq!(
                choose_shell(Some(odd.clone().into()), || Some(account.clone()), &[]),
                Some(account.clone())
            );
            // As the account's shell, for the last resorts.
            let resort = shell_named(&directory, "bash");
            assert_eq!(
                choose_shell(None, || Some(odd.clone()), &[text(&resort)]),
                Some(resort)
            );
            fs::remove_dir_all(directory).unwrap();
        }

        #[test]
        fn an_account_shell_that_refuses_logins_is_not_started() {
            assert!(refuses_login(Path::new("/usr/sbin/nologin")));
            assert!(refuses_login(Path::new("/sbin/nologin")));
            assert!(refuses_login(Path::new("/bin/false")));
            assert!(!refuses_login(Path::new("/bin/bash")));
            // The same through the choice, with files that exist under those names.
            let directory = scratch_dir("refusing");
            let resort = shell_named(&directory, "bash");
            for name in ["nologin", "false"] {
                let refusing = shell_named(&directory, name);
                assert_eq!(
                    choose_shell(None, || Some(refusing.clone()), &[text(&resort)]),
                    Some(resort.clone()),
                    "{name}"
                );
            }
            fs::remove_dir_all(directory).unwrap();
        }

        #[test]
        fn no_usable_shell_falls_back_to_the_first_last_resort_that_exists() {
            let directory = scratch_dir("fallbacks");
            let missing = directory.join("missing");
            let bash = shell_named(&directory, "bash");
            let sh = shell_named(&directory, "sh");
            let order = [text(&missing), text(&bash), text(&sh)];
            for account in [None, Some(missing.clone())] {
                let chosen = choose_shell(None, || account.clone(), &order);
                assert_eq!(chosen, Some(bash.clone()));
            }
            // Bash gone: the POSIX shell. Nothing at all: no shell, not a made-up one.
            assert_eq!(
                choose_shell(None, || None, &[text(&missing), text(&sh)]),
                Some(sh)
            );
            assert_eq!(choose_shell(None, || None, &[text(&missing)]), None);
            fs::remove_dir_all(directory).unwrap();
        }

        #[test]
        fn the_account_is_looked_up_once_per_process() {
            // The same value is returned from the cell on every call; a changed user database is
            // not read again.
            assert_eq!(account_shell(), account_shell());
        }

        #[test]
        fn the_preferred_shell_exists_and_is_text_on_a_unix_host() {
            let shell = preferred_shell().unwrap();
            assert!(shell.is_file() && shell.to_str().is_some(), "{shell:?}");
        }
    }
}

#[cfg(windows)]
mod system {
    use std::{
        ffi::{OsString, c_void},
        io,
        os::windows::{
            ffi::OsStringExt as _,
            io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
        },
        path::PathBuf,
        ptr,
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, LocalFree},
        Security::{
            Authorization::ConvertSidToStringSidW, GetTokenInformation, TOKEN_DUPLICATE,
            TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        System::{
            Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock},
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    };

    pub(super) fn preferred_shell() -> io::Result<PathBuf> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(super) fn account_home() -> io::Result<Option<PathBuf>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(super) fn name() -> io::Result<Option<String>> {
        Ok(std::env::var_os("USERNAME")
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty()))
    }

    pub(super) fn id() -> io::Result<String> {
        let mut token: HANDLE = ptr::null_mut();
        // SAFETY: the pseudo-handle of the current process is always valid and `token` is an
        // out pointer that lives for the call.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = sid_of(token);
        // SAFETY: `token` was opened above and is closed once.
        unsafe { CloseHandle(token) };
        result
    }

    fn sid_of(token: HANDLE) -> io::Result<String> {
        let mut size = 0;
        // SAFETY: a null buffer with size 0 only asks for the size needed.
        unsafe { GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut size) };
        let mut buffer = vec![0_u64; (size as usize).div_ceil(8).max(1)];
        // SAFETY: `buffer` holds at least `size` bytes, 8-byte aligned, and the call fills it.
        if unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buffer.as_mut_ptr().cast(),
                size,
                &mut size,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a successful TokenUser query wrote a TOKEN_USER at the start of the buffer.
        let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
        let mut text = ptr::null_mut();
        // SAFETY: the SID belongs to the buffer, which outlives the call; `text` is an out
        // pointer.
        if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the call returned a NUL-terminated wide string that this code frees once.
        let sid = unsafe {
            let mut length = 0;
            while *text.add(length) != 0 {
                length += 1;
            }
            let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
            LocalFree(text.cast());
            sid
        };
        Ok(sid)
    }

    struct EnvironmentBlock(*mut c_void);

    impl Drop for EnvironmentBlock {
        fn drop(&mut self) {
            // SAFETY: the block was allocated by CreateEnvironmentBlock and is freed once.
            unsafe { DestroyEnvironmentBlock(self.0.cast()) };
        }
    }

    pub(super) fn environment() -> io::Result<Vec<(OsString, OsString)>> {
        let mut raw_token: HANDLE = ptr::null_mut();
        // SAFETY: the pseudo-handle of the current process is always valid and `raw_token` is an
        // out pointer that lives for the call.
        if unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE,
                &mut raw_token,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: OpenProcessToken succeeded and returned a new handle that nothing else owns.
        let token = unsafe { OwnedHandle::from_raw_handle(raw_token) };
        let mut raw_block: *mut c_void = ptr::null_mut();
        // SAFETY: `token` stays open for the call and `raw_block` is an out pointer.
        if unsafe { CreateEnvironmentBlock(&mut raw_block, token.as_raw_handle(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if raw_block.is_null() {
            return Ok(Vec::new());
        }
        let block = EnvironmentBlock(raw_block);
        let cursor = block.0.cast::<u16>();
        // SAFETY: CreateEnvironmentBlock returns a double-NUL-terminated UTF-16 block that stays
        // allocated until `block` is dropped at the end of this function.
        let units = unsafe {
            let mut end = 0;
            while *cursor.add(end) != 0 {
                while *cursor.add(end) != 0 {
                    end += 1;
                }
                end += 1;
            }
            std::slice::from_raw_parts(cursor, end)
        };
        Ok(parse_environment_block(units))
    }

    fn parse_environment_block(units: &[u16]) -> Vec<(OsString, OsString)> {
        units
            .split(|&unit| unit == 0)
            .filter(|entry| !entry.is_empty() && entry[0] != u16::from(b'='))
            .filter_map(|entry| {
                let eq = entry.iter().position(|&unit| unit == u16::from(b'='))?;
                Some((
                    OsString::from_wide(&entry[..eq]),
                    OsString::from_wide(&entry[eq + 1..]),
                ))
            })
            .collect()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn environment_block_skips_hidden_entries_and_splits_on_first_equals() {
            let raw: Vec<u16> = "=C:=C:\\\0=::=::\\\0FOO=a=b\0EMPTY=\0Path=C:\\bin\0\0"
                .encode_utf16()
                .collect();
            let parsed = parse_environment_block(&raw);
            assert_eq!(
                parsed,
                vec![
                    (OsString::from("FOO"), OsString::from("a=b")),
                    (OsString::from("EMPTY"), OsString::from("")),
                    (OsString::from("Path"), OsString::from("C:\\bin")),
                ]
            );
        }

        #[test]
        fn environment_reads_the_account_block_without_hidden_names() {
            let entries = environment().unwrap();
            assert!(!entries.is_empty());
            assert!(
                entries
                    .iter()
                    .all(|(name, _)| !name.to_string_lossy().starts_with('='))
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_user_has_an_identity() {
        assert!(!super::id().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn the_account_home_of_the_user_database_is_a_full_path() {
        let home = super::account_home().unwrap();
        assert!(home.is_none_or(|home| home.is_absolute()));
    }

    #[cfg(windows)]
    #[test]
    fn windows_has_no_preferred_shell() {
        assert_eq!(
            super::preferred_shell().unwrap_err().kind(),
            std::io::ErrorKind::Unsupported
        );
    }
}
