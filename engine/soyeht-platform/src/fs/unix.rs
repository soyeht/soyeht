use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};

pub(super) fn set_private(path: &Path, directory: bool) -> io::Result<()> {
    let mode = if directory { 0o700 } else { 0o600 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

/// Makes the directory at `path` owner-only through an open handle that refused a link: the
/// directory is opened with `O_NOFOLLOW | O_DIRECTORY` and the mode is set on that handle, so a
/// link swapped in for the directory after a check is never followed and its target never
/// changed.
pub(super) fn set_private_dir_no_follow(path: &Path) -> io::Result<()> {
    let directory = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(path)?;
    directory.set_permissions(fs::Permissions::from_mode(0o700))
}

/// Whether `error` is the refusal of [`set_private_dir_no_follow`] for a link or a non-directory
/// in the place of the directory.
pub(super) fn is_link_or_not_directory(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR))
}

pub(super) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both pointers are NUL-terminated strings that outlive the call.
    let status = unsafe { kernel_rename_no_replace(from.as_ptr(), to.as_ptr()) };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// The system's rename that fails instead of replacing.
///
/// # Safety
///
/// Both pointers are NUL-terminated strings that outlive the call.
#[cfg(target_os = "macos")]
unsafe fn kernel_rename_no_replace(
    from: *const libc::c_char,
    to: *const libc::c_char,
) -> libc::c_int {
    // SAFETY: the caller's guarantee.
    unsafe { libc::renamex_np(from, to, libc::RENAME_EXCL) }
}

/// The system's rename that fails instead of replacing. Android's C library exports `renameat2` only
/// from API 30 and the phone's `minSdk` is 26, so there the kernel call is made directly (ADR 0134).
///
/// # Safety
///
/// Both pointers are NUL-terminated strings that outlive the call.
#[cfg(any(target_os = "linux", target_os = "android"))]
unsafe fn kernel_rename_no_replace(
    from: *const libc::c_char,
    to: *const libc::c_char,
) -> libc::c_int {
    // SAFETY: the caller's guarantee, and AT_FDCWD resolves the paths as ordinary ones.
    #[cfg(target_os = "linux")]
    let status = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from,
            libc::AT_FDCWD,
            to,
            libc::RENAME_NOREPLACE,
        )
    };
    // SAFETY: as above; the system call has the arguments of `renameat2`.
    #[cfg(target_os = "android")]
    let status = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from,
            libc::AT_FDCWD,
            to,
            libc::RENAME_NOREPLACE as libc::c_uint,
        )
    };
    libc::c_int::try_from(status).unwrap_or(-1)
}

pub(super) fn create_private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(path)
}

/// Whether `metadata` is of something `user` owns.
fn owned_by(metadata: &fs::Metadata, user: u32) -> bool {
    metadata.uid() == user
}

/// Whether `metadata` is of something only `user` can reach: owned by `user`, and with no mode
/// bit for the group or others. Someone else's directory with mode 0700 is theirs, not ours.
fn private_to(metadata: &fs::Metadata, user: u32) -> bool {
    owned_by(metadata, user) && metadata.permissions().mode() & 0o077 == 0
}

/// Whether the current user owns what `metadata` describes.
pub(super) fn is_owned_by_current_user(metadata: &fs::Metadata) -> bool {
    owned_by(metadata, crate::user::effective_id())
}

pub(super) fn dir_is_owner_only(path: &Path) -> io::Result<bool> {
    dir_metadata_is_owner_only(path, &fs::symlink_metadata(path)?)
}

/// [`dir_is_owner_only`] judged from `metadata`, which the caller read from `path` already, so a
/// caller that checked the owner of the same `metadata` reads the directory once. The mode is
/// all there is to read, so `path` is not touched.
pub(super) fn dir_metadata_is_owner_only(
    _path: &Path,
    metadata: &fs::Metadata,
) -> io::Result<bool> {
    Ok(private_to(metadata, crate::user::effective_id()))
}

pub(super) fn file_is_owner_only(file: &File) -> io::Result<bool> {
    Ok(private_to(&file.metadata()?, crate::user::effective_id()))
}

pub(super) fn sync_directory(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

pub(super) fn available_space(path: &Path) -> io::Result<u64> {
    use std::os::unix::ffi::OsStrExt as _;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` is NUL-terminated and outlives the call, and `stat` is a buffer the size of the
    // structure the call fills.
    let result = unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call succeeded, so it filled the structure.
    let stat = unsafe { stat.assume_init() };
    // The two fields are `u32` and `u64` on some systems and `u64` on others: widening either way.
    #[allow(clippy::unnecessary_cast, clippy::cast_lossless)]
    Ok((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

pub(super) fn readable(canonical: std::path::PathBuf) -> std::path::PathBuf {
    canonical
}

/// One root, `/`, holds every file system.
pub(super) fn roots() -> io::Result<Vec<std::path::PathBuf>> {
    Ok(Vec::new())
}

/// What tells the entry at `path` from every other; a link is asked about itself.
pub(super) fn entry(path: &Path) -> io::Result<(u64, u64)> {
    let found = std::fs::symlink_metadata(path)?;
    Ok((found.dev(), found.ino()))
}

pub(super) fn remove_link(path: &Path, _: &fs::Metadata) -> io::Result<()> {
    fs::remove_file(path)
}

pub(super) fn symlink(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

pub(super) fn replace_dir_link(path: &Path, target: &Path) -> io::Result<()> {
    match fs::read_link(path) {
        Ok(current) if current == target => return Ok(()),
        Ok(_) => fs::remove_file(path)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    std::os::unix::fs::symlink(target, path)
}

pub(super) fn owner_only(options: &mut OpenOptions) -> &mut OpenOptions {
    options.mode(0o600)
}

/// Whether `metadata` is a link (judged from `symlink_metadata`).
pub(super) fn is_link(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

/// Whether another name leads to the file `file` is open on.
pub(super) fn has_other_links(file: &File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt as _;
    Ok(file.metadata()?.nlink() > 1)
}

/// Opens `path` for reading without following a link, and without waiting for a writer when it is
/// a pipe (the caller then sees that it is not a regular file).
pub(super) fn open_regular(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

/// [`open_regular`]; the open file is the inode that is read, whatever happens to its name.
pub(super) fn open_regular_held(path: &Path) -> io::Result<File> {
    open_regular(path)
}

pub(super) fn open_no_follow(options: &OpenOptions, path: &Path) -> io::Result<File> {
    // Never waits for the other end of a pipe: a path that names one opens at once, and the caller
    // that wants a regular file finds it is not one.
    options
        .clone()
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

/// Takes the exclusive lock of `file`; `false` when another process holds it.
pub(super) fn try_lock(file: &File) -> io::Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => Ok(false),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::scratch_dir as scratch;

    #[test]
    fn opening_a_pipe_without_a_link_or_a_wait_gives_a_handle_that_is_not_a_file() {
        use std::os::unix::ffi::OsStrExt;
        let directory = scratch("open-no-follow-pipe");
        fs::create_dir_all(&directory).unwrap();
        let pipe = directory.join("pipe");
        let name = std::ffi::CString::new(pipe.as_os_str().as_bytes()).unwrap();
        // SAFETY: `name` is a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        // A read open of a pipe nobody writes to would wait for ever without the flag.
        let opened = open_no_follow(OpenOptions::new().read(true), &pipe).unwrap();
        assert!(!opened.metadata().unwrap().is_file());
        let link = directory.join("link");
        std::os::unix::fs::symlink(&pipe, &link).unwrap();
        assert!(open_no_follow(OpenOptions::new().read(true), &link).is_err());
    }

    #[test]
    fn a_file_is_private_to_its_owner_with_no_mode_bit_for_others_and_to_no_one_else() {
        let directory = scratch("file-private-to");
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("key");
        fs::write(&path, "x").unwrap();
        set_private(&path, false).unwrap();
        let file = File::open(&path).unwrap();
        let metadata = file.metadata().unwrap();
        assert!(file_is_owner_only(&file).unwrap());
        assert!(is_owned_by_current_user(&metadata));
        assert!(!private_to(&metadata, metadata.uid().wrapping_add(1)));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        assert!(!file_is_owner_only(&File::open(&path).unwrap()).unwrap());
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_directory_is_private_to_its_owner_with_no_mode_bit_for_others_and_to_no_one_else() {
        let directory = scratch("private-to");
        fs::create_dir_all(&directory).unwrap();
        set_private(&directory, true).unwrap();
        let metadata = fs::symlink_metadata(&directory).unwrap();
        let me = metadata.uid();
        assert!(private_to(&metadata, me));
        assert!(
            !private_to(&metadata, me.wrapping_add(1)),
            "another user's is not ours"
        );
        assert!(dir_is_owner_only(&directory).unwrap());
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o750)).unwrap();
        assert!(!dir_is_owner_only(&directory).unwrap());
        fs::remove_dir_all(&directory).unwrap();
    }
}
