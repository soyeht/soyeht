//! Deleting a profile's data: the one thing an uninstall keeps unless the person asks.
//!
//! The data directory holds the database (workspaces, transcripts), the sockets and the logs.
//! Deleting it is irreversible, so it is a plan first ([`plan_removal`], which changes nothing
//! and refuses whatever could be somebody else's) and an execution after ([`Removal::execute`]).
//!
//! The project folders Soyeht made inside it are the person's own files: they stay unless the
//! caller asks for them by name, and a `projects` folder with nothing in it goes with the rest.
//!
//! The only folder that is ever deleted is the profile's own: the one `contracts/profiles.json`
//! names below the system's folder for application data. A custom `--data-dir`, a folder that
//! merely has "next" in its name (`nextcloud`) and a link into the legacy app's folder are all
//! refused, since every check reads the canonical paths of both sides. A profile's directory can
//! hold another profile's (Dev is inside prod's), and that one is kept.

use crate::{
    error::{Error, Result},
    guard,
    layout::Layout,
};
use soyeht_platform::{
    fs::{canonicalize, remove_link},
    local::connect,
};
use soyeht_protocol::{
    data_directory::{PROJECTS_DIRECTORY, data_directory},
    profile::{ENGINE_SOCKET, PROFILES, PTYD_SOCKET},
};
use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// How often the endpoints are asked whether the programs have stopped.
const POLL: Duration = Duration::from_millis(100);

/// The file the Mac's file manager leaves in a folder a person looked into.
pub(crate) const FINDER_FILE: &str = ".DS_Store";

/// What a deletion does with the project folders Soyeht made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Projects {
    Keep,
    Delete,
}

/// The `projects` folder of a data directory, when something is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectFolders {
    pub path: PathBuf,
    /// The folders directly inside it.
    pub folders: usize,
}

/// What the `projects` folder of the data directory `data` holds, or `None` when it is not there
/// or holds nothing of the person's. A link in its place counts as something of theirs.
///
/// # Errors
/// [`Error::Io`] when a folder cannot be read.
pub fn project_folders(data: &Path) -> Result<Option<ProjectFolders>> {
    for name in projects_entries(data)? {
        let path = data.join(name);
        if !fs::symlink_metadata(&path)?.is_dir() {
            return Ok(Some(ProjectFolders { path, folders: 0 }));
        }
        let (mut entries, mut folders) = (0, 0);
        for entry in fs::read_dir(&path)? {
            let entry = entry?;
            if entry.file_name() != FINDER_FILE {
                entries += 1;
                folders += usize::from(entry.file_type()?.is_dir());
            }
        }
        if entries > 0 {
            return Ok(Some(ProjectFolders { path, folders }));
        }
    }
    Ok(None)
}

/// The names in `data` that are the `projects` folder, as the folder's own listing spells them,
/// the exact one first. A Mac's and a Windows folder may be spelled `Projects` on disk and still
/// be the one that answers to `projects`, so the case of ASCII letters does not count.
fn projects_entries(data: &Path) -> io::Result<Vec<OsString>> {
    let wanted = |name: &io::Result<OsString>| {
        name.as_ref()
            .map_or(true, |name| name.eq_ignore_ascii_case(PROJECTS_DIRECTORY))
    };
    let mut found = match fs::read_dir(data) {
        Ok(entries) => entries
            .map(|entry| entry.map(|entry| entry.file_name()))
            .filter(wanted)
            .collect::<io::Result<Vec<_>>>()?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    found.sort_by_key(|name| name != PROJECTS_DIRECTORY);
    Ok(found)
}

/// A deletion that was checked and is ready to run.
#[derive(Debug)]
pub struct Removal {
    /// The canonical path of the profile's data directory.
    data: PathBuf,
    /// The same folder as the person reads its path.
    spelled: PathBuf,
    /// What stays, each a path below the data directory: the data of other profiles inside it,
    /// and the project folders when they were not asked for.
    keep: Vec<PathBuf>,
    projects: Projects,
    /// The canonical system folder for application data, which the plan never removes.
    base: PathBuf,
}

fn refuse(reason: &str) -> Error {
    Error::DataRefused(reason.to_owned())
}

/// Checks that the data directory of `layout` may be deleted and returns what would go, or
/// `None` when there is no directory. Nothing is changed, no program is asked and no service is
/// touched, so it runs before anything else does.
///
/// `base` is the system's folder for application data, where the profile's own folder is.
///
/// # Errors
/// [`Error::Legacy`] for a place that is not the app's own or is the legacy app's,
/// [`Error::DataRefused`] when the directory is not the profile's own folder, is a link, or
/// holds the home folder, and [`Error::Io`] when a path cannot be resolved.
pub fn plan_removal(layout: &Layout, base: &Path, projects: Projects) -> Result<Option<Removal>> {
    guard::require_path("data directory", &layout.data)?;
    match fs::symlink_metadata(&layout.data) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(refuse("the data directory is a link or not a folder")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let data = canonicalize(&layout.data)?;
    let own = data_directory(layout.profile, Some(base.to_path_buf()))
        .map_err(|_| Error::Environment("the data folder"))?;
    // A folder of the profile that is not there is not this one.
    let own = canonicalize(&own).map_err(|_| refuse("it is not the profile's own folder"))?;
    if data != own {
        return Err(refuse(
            "it is not the profile's own folder; only that folder is deleted",
        ));
    }
    guard::require_path("data directory", &data)?;
    let home = canonicalize(&layout.home).map_err(|_| Error::Environment("the home folder"))?;
    if home.starts_with(&data) {
        return Err(refuse("it holds the home folder"));
    }
    let spelled = data_directory(layout.profile, Some(base.to_path_buf()))
        .map_err(|_| Error::Environment("the data folder"))?;
    let mut keep = Vec::new();
    for profile in PROFILES.iter().filter(|p| p.name != layout.profile.name) {
        let other = data_directory(profile, Some(base.to_path_buf()))
            .map_err(|_| Error::Environment("the data folder"))?;
        // Below this one by its name, and, when a link leads elsewhere inside it, there too.
        keep.extend(below(&other, &spelled));
        match canonicalize(&other) {
            Ok(other) => keep.extend(below(&other, &data)),
            // A profile with no data has nothing to keep.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    if projects == Projects::Keep {
        // Whether there is anything in it is asked only after the programs have stopped.
        keep.push(PathBuf::from(PROJECTS_DIRECTORY));
    }
    let base = canonicalize(base).map_err(|_| Error::Environment("the data folder"))?;
    Ok(Some(Removal {
        data,
        spelled: layout.data.clone(),
        keep,
        projects,
        base,
    }))
}

/// `path` below `folder`, when it is inside it and not the folder itself.
fn below(path: &Path, folder: &Path) -> Option<PathBuf> {
    path.strip_prefix(folder)
        .ok() // ignored: a path that is not inside has nothing below it.
        .filter(|rest| !rest.as_os_str().is_empty())
        .map(Path::to_owned)
}

impl Removal {
    /// Deletes what the plan names, once the engine and the supervisor have stopped answering
    /// on their endpoints. A program that was just unregistered takes a moment to end, so this
    /// waits up to `wait` for it. Returns the `projects` folder that stayed, when one did.
    ///
    /// # Errors
    /// [`Error::StillRunning`] when a program still answers after `wait`, and [`Error::Io`] when
    /// a file cannot be removed.
    pub fn execute(&self, wait: Duration) -> Result<Option<PathBuf>> {
        let deadline = Instant::now() + wait;
        while self.answers() {
            if Instant::now() >= deadline {
                return Err(Error::StillRunning);
            }
            std::thread::sleep(POLL);
        }
        empty_except(&self.data, &self.keep)?;
        let kept = match self.projects {
            Projects::Keep => settle_projects(&self.data)?.map(|name| self.spelled.join(name)),
            Projects::Delete => None,
        };
        match fs::remove_dir(&self.data) {
            Ok(()) => {}
            // Something of it stays.
            Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => {}
            Err(error) => return Err(error.into()),
        }
        remove_empty_parents(&self.data, &self.base)?;
        Ok(kept)
    }

    fn answers(&self) -> bool {
        [ENGINE_SOCKET, PTYD_SOCKET]
            .iter()
            .any(|socket| connect(&self.data.join(socket)).is_ok())
    }
}

/// Removes what is in `folder` except the paths of `keep`, each below it. The entries are those
/// of the folder's own listing, and their names are compared with the kept ones ignoring the case
/// of ASCII letters: a spelled path need not be how the disk spells it, and deciding by the path
/// would delete what was to stay. Where names differ by case only, as Linux allows, all stay.
fn empty_except(folder: &Path, keep: &[PathBuf]) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let inside: Vec<PathBuf> = keep
            .iter()
            .filter_map(|kept| {
                let mut parts = kept.components();
                let first = parts.next()?;
                first
                    .as_os_str()
                    .eq_ignore_ascii_case(&name)
                    .then(|| parts.as_path().to_owned())
            })
            .collect();
        if inside.iter().any(|rest| rest.as_os_str().is_empty()) {
            continue;
        }
        // A link is never looked into.
        if inside.is_empty() || !entry.file_type()?.is_dir() {
            remove_all(&entry.path())?;
        } else {
            empty_except(&entry.path(), &inside)?;
        }
    }
    Ok(())
}

/// Removes a `projects` folder with nothing of the person's in it, and names the one that stays.
/// The folder goes by `remove_dir`, which cannot take anything that is in it, so a project made
/// this very moment stays.
fn settle_projects(data: &Path) -> io::Result<Option<OsString>> {
    let mut kept = None;
    for name in projects_entries(data)? {
        let path = data.join(&name);
        if fs::symlink_metadata(&path)?.is_dir() {
            let names = fs::read_dir(&path)?
                .map(|entry| entry.map(|entry| entry.file_name()))
                .collect::<io::Result<Vec<_>>>()?;
            if names.iter().all(|name| name == FINDER_FILE) {
                for finder in names {
                    fs::remove_file(path.join(finder))?;
                }
            }
            match fs::remove_dir(&path) {
                Ok(()) => continue,
                Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => {}
                Err(error) => return Err(error),
            }
        }
        kept = kept.or(Some(name));
    }
    Ok(kept)
}

/// Removes the folders between a deleted one and `base` that are now empty: Dev's folder is inside
/// prod's, which the app made and which would stay behind with nothing in it.
fn remove_empty_parents(deleted: &Path, base: &Path) -> io::Result<()> {
    for parent in deleted.ancestors().skip(1) {
        if parent == base || !parent.starts_with(base) {
            break;
        }
        match fs::remove_dir(parent) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => break,
            // Already gone: its parent may still be empty.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Removes a file, a link (not what it points to) or a folder with everything in it.
fn remove_all(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        remove_link(path, &meta)
    } else if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{guard::legacy_values, layout::test_layout, system::System, testing::Scratch};
    use soyeht_protocol::profile::{DEV, PROD};

    fn base(scratch: &Scratch) -> PathBuf {
        scratch.0.join("base")
    }

    /// The layout of prod with its data where the profile keeps it below the scratch folder's
    /// `base`, made, and a home folder beside it.
    fn data_layout(scratch: &Scratch) -> Layout {
        let mut layout = test_layout(System::current(), &scratch.0);
        layout.data = data_directory(&PROD, Some(base(scratch))).unwrap();
        fs::create_dir_all(&layout.data).unwrap();
        fs::create_dir_all(&layout.home).unwrap();
        layout
    }

    fn fill(data: &Path) {
        fs::create_dir_all(data.join("logs")).unwrap();
        fs::write(data.join("logs/engine.log"), "line").unwrap();
        fs::write(data.join("soyeht.db"), "rows").unwrap();
    }

    /// Plans and runs, waiting for nothing; whether there was a directory to delete.
    fn remove(layout: &Layout, base: &Path) -> Result<bool> {
        match plan_removal(layout, base, Projects::Delete)? {
            Some(plan) => plan.execute(Duration::ZERO).map(|_| true),
            None => Ok(false),
        }
    }

    /// Plans and runs keeping the project folders, and names the one that stayed.
    fn keep_projects(layout: &Layout, base: &Path) -> Option<PathBuf> {
        let plan = plan_removal(layout, base, Projects::Keep).unwrap().unwrap();
        plan.execute(Duration::ZERO).unwrap()
    }

    /// A folder outside the data directory, with a file that must survive.
    #[cfg(any(unix, windows))]
    fn outside(scratch: &Scratch) -> PathBuf {
        let outside = scratch.0.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("precious"), "x").unwrap();
        outside
    }

    fn refused(result: Result<bool>) -> String {
        result.unwrap_err().to_string()
    }

    #[test]
    fn the_data_directory_is_deleted_with_everything_in_it() {
        let scratch = Scratch::short("all");
        let layout = data_layout(&scratch);
        fill(&layout.data);
        assert!(remove(&layout, &base(&scratch)).unwrap());
        assert!(!layout.data.exists());
        // The folders around it are not the seam's to remove.
        assert!(layout.data.parent().unwrap().is_dir());
    }

    #[test]
    fn the_project_folders_stay_unless_they_are_asked_for_and_an_empty_one_goes() {
        let scratch = Scratch::short("projects");
        let layout = data_layout(&scratch);
        fill(&layout.data);
        let projects = layout.data.join(PROJECTS_DIRECTORY);
        // Nothing of the person's in it, so it goes like the rest.
        fs::create_dir_all(&projects).unwrap();
        fs::write(projects.join(FINDER_FILE), "x").unwrap();
        assert_eq!(project_folders(&layout.data).unwrap(), None);
        assert_eq!(keep_projects(&layout, &base(&scratch)), None);
        assert!(!projects.exists());

        fill(&layout.data);
        fs::create_dir_all(projects.join("site")).unwrap();
        fs::write(projects.join("site/page"), "mine").unwrap();
        fs::write(projects.join("note"), "mine").unwrap();
        assert_eq!(
            project_folders(&layout.data).unwrap(),
            Some(ProjectFolders {
                path: projects.clone(),
                folders: 1
            })
        );
        assert_eq!(
            keep_projects(&layout, &base(&scratch)),
            Some(projects.clone())
        );
        assert!(!layout.data.join("soyeht.db").exists());
        assert!(projects.join("site/page").is_file());
        assert!(projects.join("note").is_file());

        assert!(remove(&layout, &base(&scratch)).unwrap());
        assert!(!layout.data.exists());
    }

    #[test]
    fn a_plan_changes_nothing() {
        let scratch = Scratch::short("plan");
        let layout = data_layout(&scratch);
        fill(&layout.data);
        assert!(
            plan_removal(&layout, &base(&scratch), Projects::Delete)
                .unwrap()
                .is_some()
        );
        assert!(layout.data.join("soyeht.db").is_file());
    }

    #[test]
    fn a_directory_that_is_not_there_is_nothing_to_delete() {
        let scratch = Scratch::short("none");
        let layout = data_layout(&scratch);
        fs::remove_dir_all(&layout.data).unwrap();
        assert!(!remove(&layout, &base(&scratch)).unwrap());
    }

    #[test]
    fn the_dev_profile_inside_prod_is_kept_when_prod_is_deleted() {
        let scratch = Scratch::short("nested");
        let layout = data_layout(&scratch);
        let dev = data_directory(&DEV, Some(base(&scratch))).unwrap();
        assert!(dev.starts_with(&layout.data), "dev data is inside prod's");
        fill(&layout.data);
        fill(&dev);
        assert!(remove(&layout, &base(&scratch)).unwrap());
        assert!(!layout.data.join("soyeht.db").exists());
        assert!(!layout.data.join("logs").exists());
        assert!(
            dev.join("soyeht.db").is_file(),
            "the other profile's data stays"
        );
        assert!(dev.join("logs/engine.log").is_file());
    }

    /// A folder renamed in the file manager, or restored by another tool, on a system whose names
    /// ignore case: it is still the one that answers to `projects`.
    #[test]
    fn project_folders_spelled_in_another_case_are_still_kept() {
        let scratch = Scratch::short("cased");
        let layout = data_layout(&scratch);
        fill(&layout.data);
        let projects = layout.data.join("Projects");
        fs::create_dir_all(projects.join("site")).unwrap();
        fs::write(projects.join("site/page"), "mine").unwrap();
        assert_eq!(project_folders(&layout.data).unwrap().unwrap().folders, 1);
        assert_eq!(
            keep_projects(&layout, &base(&scratch)),
            Some(projects.clone())
        );
        assert!(projects.join("site/page").is_file());
        assert!(!layout.data.join("soyeht.db").exists());
    }

    #[test]
    fn a_project_made_after_the_plan_is_kept() {
        let scratch = Scratch::short("race");
        let layout = data_layout(&scratch);
        fill(&layout.data);
        let projects = layout.data.join(PROJECTS_DIRECTORY);
        let plan = plan_removal(&layout, &base(&scratch), Projects::Keep)
            .unwrap()
            .unwrap();
        fs::create_dir_all(projects.join("first")).unwrap();
        assert_eq!(
            plan.execute(Duration::ZERO).unwrap(),
            Some(projects.clone())
        );
        assert!(projects.join("first").is_dir());
        assert!(!layout.data.join("soyeht.db").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_named_projects_stays_with_them_and_goes_with_them_and_is_never_followed() {
        let scratch = Scratch::short("projlink");
        let layout = data_layout(&scratch);
        fill(&layout.data);
        let outside = outside(&scratch);
        let link = layout.data.join(PROJECTS_DIRECTORY);
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert_eq!(keep_projects(&layout, &base(&scratch)), Some(link.clone()));
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert!(remove(&layout, &base(&scratch)).unwrap());
        assert!(!layout.data.exists());
        assert!(outside.join("precious").is_file());
    }

    #[test]
    fn the_dev_profile_inside_prod_is_kept_whatever_case_its_folder_has() {
        let scratch = Scratch::short("devcase");
        let layout = data_layout(&scratch);
        let dev = data_directory(&DEV, Some(base(&scratch))).unwrap();
        // As `Dev` on disk, which a system that ignores case answers to as `dev` too.
        let renamed = layout.data.join("Dev");
        assert_eq!(dev, layout.data.join("dev"));
        fill(&layout.data);
        fill(&renamed);
        assert!(remove(&layout, &base(&scratch)).unwrap());
        assert!(!layout.data.join("soyeht.db").exists());
        assert!(renamed.join("soyeht.db").is_file());
        assert!(renamed.join("logs/engine.log").is_file());
    }

    /// Dev's layout with its data filled in, and prod's folder, which holds Dev's.
    fn dev_layout(scratch: &Scratch) -> (Layout, PathBuf) {
        let mut layout = data_layout(scratch);
        let prod = layout.data.clone();
        layout.profile = &DEV;
        layout.data = data_directory(&DEV, Some(base(scratch))).unwrap();
        fs::create_dir_all(&layout.data).unwrap();
        fill(&layout.data);
        (layout, prod)
    }

    #[test]
    fn deleting_dev_leaves_prod_alone() {
        let scratch = Scratch::short("dev");
        let (layout, prod) = dev_layout(&scratch);
        fill(&prod);
        assert!(remove(&layout, &base(&scratch)).unwrap());
        assert!(!layout.data.exists());
        assert!(prod.join("soyeht.db").is_file());
    }

    #[test]
    fn a_dev_install_alone_leaves_no_empty_folder_and_the_base_stays() {
        let scratch = Scratch::short("devalone");
        let (layout, prod) = dev_layout(&scratch);
        assert!(remove(&layout, &base(&scratch)).unwrap());
        assert!(!prod.exists(), "the folder that only held Dev's is gone");
        assert!(base(&scratch).is_dir());
    }

    #[test]
    fn only_the_profiles_own_folder_is_deleted_whatever_its_name_holds() {
        let scratch = Scratch::short("own");
        let mut layout = data_layout(&scratch);
        let places = [
            base(&scratch).join("nextcloud"),
            scratch.0.join("home/Documents/nextjs-app"),
            scratch.0.join("Users/nextdoor/Documents"),
            scratch.0.join("next"),
            layout.data.join("logs"),
        ];
        for place in places {
            fs::create_dir_all(&place).unwrap();
            fs::write(place.join("mine"), "x").unwrap();
            layout.data = place.clone();
            let message = refused(remove(&layout, &base(&scratch)));
            assert!(
                message.contains("nothing was deleted"),
                "{place:?}: {message}"
            );
            assert!(place.join("mine").is_file(), "{place:?} was kept");
        }
    }

    #[test]
    fn a_place_without_next_or_the_legacy_apps_data_is_refused() {
        let scratch = Scratch::short("legacy");
        let mut layout = data_layout(&scratch);
        let legacy = legacy_values::data(&scratch.0);
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join("keep"), "x").unwrap();
        layout.data = legacy.clone();
        let message = refused(remove(&layout, &base(&scratch)));
        assert!(message.contains("legacy"), "{message}");
        assert!(legacy.join("keep").is_file());

        // The scratch folder itself carries "next", so a place without it is made beside it.
        let plain = std::env::temp_dir().join(format!("plain-folder-{}", std::process::id()));
        fs::create_dir_all(&plain).unwrap();
        layout.data = plain.clone();
        let result = remove(&layout, &base(&scratch));
        let kept = plain.is_dir();
        fs::remove_dir_all(&plain).unwrap();
        assert!(result.is_err());
        assert!(kept);
    }

    #[test]
    fn the_home_folder_and_a_relative_or_dotted_place_are_refused() {
        let scratch = Scratch::short("home");
        let mut layout = data_layout(&scratch);
        layout.home = layout.data.join("home");
        fs::create_dir_all(&layout.home).unwrap();
        let message = refused(remove(&layout, &base(&scratch)));
        assert!(message.contains("home folder"), "{message}");
        assert!(layout.home.is_dir());

        let mut layout = data_layout(&scratch);
        layout.data = layout.data.join("..").join("next");
        assert!(remove(&layout, &base(&scratch)).is_err());
        layout.data = PathBuf::from("next/relative");
        assert!(remove(&layout, &base(&scratch)).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_home_spelled_through_a_link_is_still_the_home() {
        let scratch = Scratch::short("homelink");
        let mut layout = data_layout(&scratch);
        let inside = layout.data.join("person");
        fs::create_dir_all(&inside).unwrap();
        layout.home = scratch.0.join("alias");
        std::os::unix::fs::symlink(&inside, &layout.home).unwrap();
        let message = refused(remove(&layout, &base(&scratch)));
        assert!(message.contains("home folder"), "{message}");
        assert!(inside.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_path_cannot_lead_to_the_legacy_apps_data() {
        let scratch = Scratch::short("link");
        let mut layout = data_layout(&scratch);
        let legacy = legacy_values::data(&scratch.0);
        fs::create_dir_all(legacy.join("sub")).unwrap();
        fs::write(legacy.join("sub/keep"), "x").unwrap();
        let link = scratch.0.join("next-link");
        std::os::unix::fs::symlink(&legacy, &link).unwrap();
        for place in [link.join("sub"), link.clone()] {
            layout.data = place;
            assert!(remove(&layout, &base(&scratch)).is_err());
            assert!(legacy.join("sub/keep").is_file());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_reached_through_a_link_is_the_same_folder_and_a_link_inside_is_not_followed() {
        let scratch = Scratch::short("alias");
        let mut layout = data_layout(&scratch);
        fill(&layout.data);
        let outside = outside(&scratch);
        std::os::unix::fs::symlink(&outside, layout.data.join("inside")).unwrap();
        // The profile's folder named through another spelling of its parent.
        let alias = scratch.0.join("alias-base");
        std::os::unix::fs::symlink(base(&scratch), &alias).unwrap();
        layout.data = data_directory(&PROD, Some(alias)).unwrap();
        assert!(remove(&layout, &base(&scratch)).unwrap());
        assert!(
            !data_directory(&PROD, Some(base(&scratch)))
                .unwrap()
                .exists()
        );
        assert!(outside.join("precious").is_file(), "a link is not followed");
    }

    #[cfg(unix)]
    #[test]
    fn a_data_directory_that_is_itself_a_link_is_refused() {
        let scratch = Scratch::short("toplink");
        let layout = data_layout(&scratch);
        let moved = scratch.0.join("moved");
        fs::rename(&layout.data, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &layout.data).unwrap();
        assert!(remove(&layout, &base(&scratch)).is_err());
        assert!(moved.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn data_whose_engine_still_answers_is_kept_until_it_stops() {
        let scratch = Scratch::short("running");
        let layout = data_layout(&scratch);
        fill(&layout.data);
        let socket = layout.data.join(ENGINE_SOCKET);
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let plan = plan_removal(&layout, &base(&scratch), Projects::Delete)
            .unwrap()
            .unwrap();
        assert!(matches!(
            plan.execute(Duration::ZERO),
            Err(Error::StillRunning)
        ));
        assert!(layout.data.join("soyeht.db").is_file());
        // A program that is ending is waited for.
        let ending = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(listener);
        });
        plan.execute(Duration::from_secs(10)).unwrap();
        ending.join().unwrap();
        assert!(!layout.data.exists());
    }

    #[cfg(windows)]
    #[test]
    fn a_link_to_a_folder_inside_is_removed_without_following_it() {
        let scratch = Scratch::short("winlink");
        let layout = data_layout(&scratch);
        let outside = outside(&scratch);
        // A link needs a privilege or developer mode; without one there is nothing to test.
        if std::os::windows::fs::symlink_dir(&outside, layout.data.join("inside")).is_err() {
            return;
        }
        assert!(remove(&layout, &base(&scratch)).unwrap());
        assert!(outside.join("precious").is_file());
    }
}
