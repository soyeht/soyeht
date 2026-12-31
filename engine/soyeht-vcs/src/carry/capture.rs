//! Reading a folder into commits, without touching it.

use super::{
    Error, Result, bundle,
    git::{Git, is_move_id, is_object_id, origin_of, text_of, tree_entries},
    plan::{FilePlan, LeftBehind, plan},
    rules::Rules,
    source::{Source, discover},
};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
};

/// Where the move keeps what it made, in the source's repository.
pub(super) const MOVE_REFERENCES: &str = "refs/soyeht/move";
const MOVED_REFERENCES: &str = "refs/soyeht/moved";

/// What travels to the target, and all of what it is told about the work: the carrier passes it
/// on, and the target treats it as what a stranger wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub branch: String,
    pub head: String,
    /// The commit of the staged state, when it differs from the head.
    pub staged: Option<String>,
    /// The commit of the files as they are on disk. There is none when nothing is uncommitted.
    pub work: Option<String>,
}

pub struct CaptureRequest<'a> {
    pub folder: &'a Path,
    pub move_id: &'a str,
    /// Where the bundle is written, when there is one.
    pub bundle: &'a Path,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Trees {
    staged: String,
    work: String,
}

#[derive(Clone, Debug)]
pub struct Capture {
    pub move_id: String,
    pub branch: String,
    pub head: String,
    /// The pane's folder relative to the repository root.
    pub subfolder: PathBuf,
    /// The URL of the `origin` remote, as the repository has it, which may hold credentials.
    pub origin: String,
    pub staged: Option<String>,
    pub work: Option<String>,
    /// The size of the bundle written at the request's path, when there is one.
    pub bundle_bytes: Option<u64>,
    pub left_behind: LeftBehind,
    root: PathBuf,
    trees: Trees,
}

impl Capture {
    pub fn manifest(&self) -> Manifest {
        Manifest {
            branch: self.branch.clone(),
            head: self.head.clone(),
            staged: self.staged.clone(),
            work: self.work.clone(),
        }
    }

    /// Whether the folder still holds what was captured: the same branch and head, and files and
    /// index that make the same trees. A folder that has since become one the move would refuse
    /// has changed too.
    pub fn unchanged(&self, folder: &Path, rules: &Rules) -> Result<bool> {
        let source = match Source::open(folder, rules) {
            Ok(source) => source,
            Err(Error::Refused(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        if source.branch != self.branch || source.head != self.head {
            return Ok(false);
        }
        let files = match plan(&source, rules, false) {
            Ok(files) => files,
            Err(Error::Refused(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        Ok(trees(&source, &files)? == self.trees)
    }

    /// The check of `move.commit`: when the folder still holds what was captured, writes the note
    /// that says these changes moved and answers `true`. Nothing else in the folder changes.
    pub fn confirm(&self, folder: &Path, rules: &Rules) -> Result<bool> {
        if !self.unchanged(folder, rules)? {
            return Ok(false);
        }
        self.record_moved(rules)?;
        Ok(true)
    }

    /// Writes the note that says these changes moved. It points at the commit of the work, which
    /// is one object: its tree is the work's, its parent the head. With no work there is no note.
    fn record_moved(&self, rules: &Rules) -> Result<()> {
        let Some(work) = &self.work else {
            return Ok(());
        };
        let git = Git::open(&self.root, rules)?;
        let name = format!("{MOVED_REFERENCES}/{}", self.move_id);
        git.call(["update-ref", &name, work]).run()?;
        Ok(())
    }
}

impl Capture {
    /// The capture a restarted engine made earlier, found again from the references it kept and
    /// the branch and head it recorded. Nothing is read from the files: what `unchanged` compares
    /// the folder with is the trees of those commits, so a folder that moved on is `changed`.
    pub fn restore(
        folder: &Path,
        move_id: &str,
        branch: &str,
        head: &str,
        rules: &Rules,
    ) -> Result<Self> {
        if !is_move_id(move_id) || !is_object_id(head) {
            return Err(Error::ManifestInvalid);
        }
        let (git, subfolder) = discover(folder, rules)?;
        let found = |part: &str| -> Result<Option<String>> {
            let name = reference(move_id, part);
            let printed = git
                .call(["rev-parse", "--verify", "--quiet", &name])
                .run_any()?;
            if !printed.status.success() {
                return Ok(None);
            }
            Ok(Some(text_of(printed)?.trim().to_owned()))
        };
        let origin = origin_of(&git)?;
        let staged = found("staged")?;
        let work = found("work")?;
        let head_tree = tree_of(&git, head)?;
        let tree = |commit: &Option<String>| -> Result<String> {
            commit
                .as_deref()
                .map_or_else(|| Ok(head_tree.clone()), |id| tree_of(&git, id))
        };
        let staged_tree = tree(&staged)?;
        let work_tree = if work.is_some() {
            tree(&work)?
        } else {
            staged_tree.clone()
        };
        Ok(Self {
            move_id: move_id.to_owned(),
            branch: branch.to_owned(),
            head: head.to_owned(),
            subfolder,
            origin,
            staged,
            work,
            bundle_bytes: None,
            left_behind: LeftBehind::default(),
            root: git.root().to_owned(),
            trees: Trees {
                staged: staged_tree,
                work: work_tree,
            },
        })
    }
}

/// Reads the folder into commits kept under `refs/soyeht/move/<move id>/`, and the bundle of what
/// the target needs. The folder's files, index and branch are never changed.
pub fn capture(request: &CaptureRequest<'_>, rules: &Rules) -> Result<Capture> {
    if !is_move_id(request.move_id) {
        return Err(Error::ManifestInvalid);
    }
    let source = Source::open(request.folder, rules)?;
    let files = plan(&source, rules, true)?;
    let made = trees(&source, &files)?;
    let head_tree = tree_of(&source.git, &source.head)?;
    let staged = (made.staged != head_tree)
        .then(|| commit(&source, rules, &made.staged, "staged"))
        .transpose()?;
    let work = (staged.is_some() || made.work != head_tree)
        .then(|| commit(&source, rules, &made.work, "work"))
        .transpose()?;
    let kept = keep(&source, request.move_id, staged.as_deref(), work.as_deref())?;
    let bundle_bytes = match bundle(&source, request, rules, &kept) {
        Ok(bytes) => bytes,
        Err(error) => {
            forget(&source, request, &kept);
            return Err(error);
        }
    };
    Ok(Capture {
        move_id: request.move_id.to_owned(),
        branch: source.branch.clone(),
        head: source.head.clone(),
        subfolder: source.subfolder.clone(),
        origin: source.origin.clone(),
        staged,
        work,
        bundle_bytes,
        left_behind: files.left_behind,
        root: source.git.root().to_owned(),
        trees: made,
    })
}

/// The names the references of a move take, so the bundle and the target agree on them.
pub(super) fn reference(move_id: &str, part: &str) -> String {
    format!("{MOVE_REFERENCES}/{move_id}/{part}")
}

fn keep(
    source: &Source,
    move_id: &str,
    staged: Option<&str>,
    work: Option<&str>,
) -> Result<Vec<String>> {
    let mut names: Vec<String> = Vec::new();
    for (part, commit) in [("staged", staged), ("work", work)] {
        if let Some(commit) = commit {
            let name = reference(move_id, part);
            if let Err(error) = source.git.call(["update-ref", &name, commit]).run() {
                drop_references(source, &names);
                return Err(error);
            }
            names.push(name);
        }
    }
    Ok(names)
}

fn tree_of(git: &Git, commit: &str) -> Result<String> {
    Ok(git
        .call(["rev-parse", &format!("{commit}^{{tree}}")])
        .text()?
        .trim()
        .to_owned())
}

fn commit(source: &Source, rules: &Rules, tree: &str, message: &str) -> Result<String> {
    let author = &rules.author;
    let made = source
        .git
        .call(["commit-tree", tree, "-p", &source.head, "-m", message])
        .env("GIT_AUTHOR_NAME", &author.name)
        .env("GIT_AUTHOR_EMAIL", &author.email)
        .env("GIT_COMMITTER_NAME", &author.name)
        .env("GIT_COMMITTER_EMAIL", &author.email)
        .text()?;
    Ok(made.trim().to_owned())
}

/// The trees of the index and of the files as they are, read through the copy of the index.
fn trees(source: &Source, files: &FilePlan) -> Result<Trees> {
    keep_head_versions(source, &files.tracked_secrets)?;
    let staged = write_tree(source)?;
    let on_disk: Vec<&String> = files.tracked.iter().chain(&files.untracked).collect();
    if !on_disk.is_empty() {
        let mut input = Vec::new();
        for name in on_disk {
            input.extend_from_slice(name.as_bytes());
            input.push(0);
        }
        source
            .git
            .call([
                "update-index",
                "--add",
                "--remove",
                "--replace",
                "--ignore-skip-worktree-entries",
                "-z",
                "--stdin",
            ])
            .index(source.index.path())
            .input(input)
            .run()?;
    }
    Ok(Trees {
        staged,
        work: write_tree(source)?,
    })
}

fn write_tree(source: &Source) -> Result<String> {
    let written = source
        .git
        .call(["write-tree"])
        .index(source.index.path())
        .text()?;
    Ok(written.trim().to_owned())
}

/// A tracked file with a secret name goes into the commits as the head has it, or not at all
/// when the head does not have it: what was changed there never leaves the machine.
fn keep_head_versions(source: &Source, secrets: &[String]) -> Result<()> {
    if secrets.is_empty() {
        return Ok(());
    }
    let listing = source
        .git
        .call(["ls-tree", "-r", "-z", &source.head])
        .run()?;
    let listing = text_of(listing)?;
    let entries = tree_entries(&listing);
    let head: HashMap<&str, (&str, &str)> = entries
        .iter()
        .map(|entry| (entry.path, (entry.mode, entry.id)))
        .collect();
    let absent = "0".repeat(source.head.len());
    let mut input = Vec::new();
    for name in secrets {
        let line = match head.get(name.as_str()) {
            Some((mode, id)) => format!("{mode} {id} 0\t{name}\0"),
            None => format!("0 {absent} 0\t{name}\0"),
        };
        input.extend_from_slice(line.as_bytes());
    }
    source
        .git
        .call(["update-index", "-z", "--index-info"])
        .index(source.index.path())
        .input(input)
        .run()?;
    Ok(())
}

/// Makes the bundle when the target needs one: the work, and the commits of the branch the
/// source's `origin` remote-tracking references do not have. Returns its size.
fn bundle(
    source: &Source,
    request: &CaptureRequest<'_>,
    rules: &Rules,
    kept: &[String],
) -> Result<Option<u64>> {
    let unpushed = source
        .git
        .call([
            "rev-list",
            "--count",
            &source.head,
            "--not",
            "--remotes=origin",
        ])
        .text()?;
    let unpushed = unpushed.trim() != "0";
    if !unpushed && kept.is_empty() {
        return Ok(None);
    }
    let mut arguments = vec![
        "bundle".to_owned(),
        "create".to_owned(),
        "--quiet".to_owned(),
    ];
    // An absolute path cannot be read as an option.
    arguments.push(
        std::path::absolute(request.bundle)?
            .to_string_lossy()
            .into_owned(),
    );
    let head_ref = unpushed.then(|| reference(request.move_id, "head"));
    if let Some(name) = &head_ref {
        source.git.call(["update-ref", name, &source.head]).run()?;
        arguments.push(name.clone());
    }
    arguments.extend(kept.iter().cloned());
    arguments.extend(["--not".to_owned(), "--remotes=origin".to_owned()]);
    let created = source.git.call(&arguments).run();
    if let Some(name) = &head_ref {
        let deleted = source.git.call(["update-ref", "-d", name]).run();
        created?;
        deleted?;
    } else {
        created?;
    }
    bundle::size(request.bundle, rules).map(Some)
}

/// Takes back what a refused capture made, as far as it goes: why it was refused is what counts.
fn forget(source: &Source, request: &CaptureRequest<'_>, kept: &[String]) {
    // ignored: a bundle that was never written is not there.
    let _ = fs::remove_file(request.bundle);
    drop_references(source, kept);
}

fn drop_references(source: &Source, names: &[String]) {
    for name in names {
        // ignored: the failure that brought us here is the one that is told.
        let _ = source.git.call(["update-ref", "-d", name.as_str()]).run();
    }
}

/// Deletes the references the moves of `move_ids` have in the repository of `folder`, under
/// `refs/soyeht/move/` and `refs/soyeht/moved/`, and returns how many. Which moves are old enough
/// is the caller's to say: no date of the repository is read.
pub fn delete_references(
    folder: &Path,
    rules: &Rules,
    move_ids: &BTreeSet<String>,
) -> Result<usize> {
    let (git, _) = discover(folder, rules)?;
    let listed = git
        .call([
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            MOVE_REFERENCES,
            MOVED_REFERENCES,
        ])
        .text()?;
    let mut removed = 0;
    for line in listed.lines() {
        let Some((name, object)) = line.split_once(' ') else {
            continue;
        };
        if !move_of(name).is_some_and(|move_id| move_ids.contains(move_id)) {
            continue;
        }
        // Not through a symbolic reference, which would delete the branch it names, and only
        // while the reference still names what was listed.
        git.call(["update-ref", "--no-deref", "-d", name, object])
            .run()?;
        removed += 1;
    }
    Ok(removed)
}

/// The move a reference under one of the two namespaces belongs to.
fn move_of(name: &str) -> Option<&str> {
    [MOVE_REFERENCES, MOVED_REFERENCES]
        .iter()
        .find_map(|space| name.strip_prefix(space)?.strip_prefix('/'))?
        .split('/')
        .next()
}
