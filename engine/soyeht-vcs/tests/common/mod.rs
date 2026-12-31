//! Real git in temporary folders: an origin, a source and a target, and the steps of a move.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_vcs::carry::{
    self, Author, Capture, CaptureRequest, Error, Limits, Received, Rules, capture, receive,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

pub const MOVE_ID: &str = "0123456789abcdef";
pub const SECRET_NAMES: [&str; 14] = [
    ".env",
    ".env.*",
    ".envrc",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    "id_*",
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
    "*.jks",
    "*.tfvars",
];

static LABS: AtomicU64 = AtomicU64::new(0);

/// A folder for one test, removed when it ends.
pub struct Lab {
    pub root: PathBuf,
}

impl Lab {
    pub fn new() -> Self {
        let number = LABS.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("soyeht-carry-{}-{number}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self {
            root: soyeht_platform::fs::canonicalize(&root).unwrap(),
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub fn rules() -> Rules {
    let limits = Limits {
        file_bytes: 2000,
        git_bytes: 4 * 1024 * 1024,
        listed_files: 3,
        listed_name_bytes: 40,
        command: soyeht_process::Limits::new(Duration::from_secs(60), 64 * 1024 * 1024),
        fetch_timeout: Duration::from_secs(10),
    };
    let author = Author {
        name: "Soyeht Move".to_owned(),
        email: "move@example.invalid".to_owned(),
    };
    Rules::new(
        limits,
        author,
        SECRET_NAMES,
        Some(false),
        soyeht_platform::git::Probe::system,
    )
}

fn command(directory: &Path) -> Command {
    let mut command = Command::new("git");
    // The set-up must not run what the tests prove the move does not: no hook, no filter.
    command
        .current_dir(directory)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "protocol.file.allow=always",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "filter.probe.clean=",
            "-c",
            "filter.probe.smudge=",
            "-c",
            "filter.probe.process=",
            "-c",
            "filter.probe.required=false",
        ])
        .env("GIT_AUTHOR_NAME", "Person")
        .env("GIT_AUTHOR_EMAIL", "person@example.invalid")
        .env("GIT_COMMITTER_NAME", "Person")
        .env("GIT_COMMITTER_EMAIL", "person@example.invalid")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null");
    command
}

/// Runs git for the set-up and returns its output, trimmed. A failure fails the test.
pub fn git(directory: &Path, arguments: &[&str]) -> String {
    let output = command(directory).args(arguments).output().unwrap();
    assert!(
        output.status.success(),
        "git {arguments:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// Whether git for the set-up succeeds.
pub fn git_ok(directory: &Path, arguments: &[&str]) -> bool {
    command(directory)
        .args(arguments)
        .output()
        .unwrap()
        .status
        .success()
}

pub fn write(directory: &Path, name: &str, content: &str) {
    let path = directory.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

pub fn commit_all(directory: &Path, message: &str) {
    git(directory, &["add", "-A"]);
    git(directory, &["commit", "-q", "-m", message]);
}

pub struct Pair {
    pub lab: Lab,
    pub origin: PathBuf,
    pub source: PathBuf,
    pub target: PathBuf,
}

/// An origin with a first commit, and two clones of it: the source and the target.
pub fn pair() -> Pair {
    let lab = Lab::new();
    let origin = lab.path("origin.git");
    fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    let seed = lab.path("seed");
    fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "-q", "-b", "main"]);
    write(&seed, "a.txt", "one\ntwo\nthree\n");
    write(&seed, "dir/b.txt", "bee\n");
    write(&seed, "run.sh", "#!/bin/sh\necho hi\n");
    write(&seed, ".gitignore", "build/\n*.log\n");
    git(&seed, &["update-index", "--add", "--chmod=+x", "run.sh"]);
    commit_all(&seed, "first");
    git(
        &seed,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&seed, &["push", "-q", "origin", "main"]);
    let source = lab.path("source");
    let target = lab.path("target");
    for folder in [&source, &target] {
        git(
            &lab.root,
            &[
                "clone",
                "-q",
                origin.to_str().unwrap(),
                folder.to_str().unwrap(),
            ],
        );
    }
    Pair {
        lab,
        origin,
        source,
        target,
    }
}

pub struct Arrival {
    pub capture: Capture,
    pub received: Received,
    pub worktree: PathBuf,
}

/// Adds a published library to the source as the submodule `vendor/library`, pushes that, and
/// returns the submodule's folder.
pub fn add_library(pair: &Pair) -> PathBuf {
    let source = &pair.source;
    let upstream = pair.lab.path("library.git");
    let seed = pair.lab.path("library");
    fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "-q", "-b", "main"]);
    write(&seed, "lib.txt", "lib\n");
    commit_all(&seed, "lib");
    git(
        &pair.lab.root,
        &[
            "clone",
            "-q",
            "--bare",
            seed.to_str().unwrap(),
            upstream.to_str().unwrap(),
        ],
    );
    git(
        source,
        &[
            "submodule",
            "add",
            "-q",
            upstream.to_str().unwrap(),
            "vendor/library",
        ],
    );
    git(source, &["commit", "-q", "-m", "add the library"]);
    git(source, &["push", "-q", "origin", "main"]);
    source.join("vendor/library")
}

/// The capture of `pair`'s source folder as it is now, its bundle beside the lab.
pub fn capture_now(pair: &Pair) -> Capture {
    let bundle = pair.lab.path("move.bundle");
    let request = CaptureRequest {
        folder: &pair.source,
        move_id: MOVE_ID,
        bundle: &bundle,
    };
    capture(&request, &rules()).unwrap()
}

/// The whole git side of a move, step by step, ending with the arrival's worktree.
pub fn carry_over(pair: &Pair, rules: &Rules) -> Arrival {
    let bundle = pair.lab.path("move.bundle");
    let request = CaptureRequest {
        folder: &pair.source,
        move_id: MOVE_ID,
        bundle: &bundle,
    };
    let captured = capture(&request, rules).unwrap();
    assert_eq!(captured.bundle_bytes.is_some(), bundle.exists());
    let manifest = captured.manifest();
    let path = captured.bundle_bytes.map(|_| bundle.as_path());
    let received = receive(&pair.target, rules, MOVE_ID, &manifest, path).unwrap();
    carry::check_paths(&pair.target, rules, &received).unwrap();
    let plan = carry::plan_branch(&pair.target, rules, &received).unwrap();
    plan.create(&pair.target, rules, &received).unwrap();
    let worktree = pair.lab.path("arrival");
    git(
        &pair.target,
        &[
            "worktree",
            "add",
            "-q",
            worktree.to_str().unwrap(),
            &plan.name,
        ],
    );
    carry::apply(&worktree, rules, &received).unwrap();
    Arrival {
        capture: captured,
        received,
        worktree,
    }
}

/// Every file of a folder outside `.git`, with its bytes, its link target or its mode.
pub fn files_of(directory: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    walk(directory, directory, &mut found);
    found.sort();
    found
}

fn walk(root: &Path, directory: &Path, found: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let name = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        if name == ".git" {
            continue;
        }
        let meta = fs::symlink_metadata(&path).unwrap();
        if meta.is_dir() {
            walk(root, &path, found);
        } else if meta.is_symlink() {
            found.push((
                name,
                format!("link {}", fs::read_link(&path).unwrap().display()),
            ));
        } else {
            found.push((
                name,
                format!("{} {}", mode_of(&meta), fs::read_to_string(&path).unwrap()),
            ));
        }
    }
}

#[cfg(unix)]
fn mode_of(meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111
}

#[cfg(not(unix))]
fn mode_of(_: &fs::Metadata) -> u32 {
    0
}

/// The files git would show (tracked, or untracked and not ignored), with their content.
pub fn visible_files(directory: &Path) -> Vec<(String, String)> {
    let listed = git(
        directory,
        &["ls-files", "--cached", "--others", "--exclude-standard"],
    );
    let names: Vec<&str> = listed.lines().collect();
    let mut files = files_of(directory);
    files.retain(|(name, _)| names.contains(&name.as_str()));
    files
}

/// What the person's repository holds that a move must leave alone: files, the index file, the
/// head and the branches that were there (a branch the move adds is not a change of the old
/// checkout), as one digest so a failure does not print a whole index.
pub fn fingerprint(directory: &Path) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let located = |name: &str| directory.join(git(directory, &["rev-parse", "--git-path", name]));
    let index = fs::read(located("index")).unwrap_or_default();
    let head = fs::read_to_string(located("HEAD")).unwrap();
    let refs = git(
        directory,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            "refs/heads",
            "refs/remotes",
            "refs/stash",
        ],
    );
    let refs: Vec<&str> = refs
        .lines()
        .filter(|line| !line.starts_with("refs/heads/soyeht/move/"))
        .collect();
    let mut hasher = DefaultHasher::new();
    (files_of(directory), index, head, refs).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

pub fn index_of(directory: &Path) -> String {
    git(directory, &["ls-files", "-s"])
}

pub fn status_of(directory: &Path) -> String {
    git(directory, &["status", "--porcelain=v1", "-uall"])
}

/// Runs git with `input` on its standard input.
pub fn git_input(directory: &Path, arguments: &[&str], input: &[u8]) -> String {
    use std::io::Write;
    let mut child = command(directory)
        .args(arguments)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A tree to write with no check of its names, as a hostile sender would.
pub enum Node {
    File(&'static str),
    Link(&'static str),
    Dir(Vec<(&'static str, Node)>),
}

fn write_tree(repo: &Path, entries: &[(&'static str, Node)]) -> String {
    let mut sorted: Vec<&(&'static str, Node)> = entries.iter().collect();
    sorted.sort_by_key(|(name, _)| *name);
    let mut raw = Vec::new();
    for (name, node) in sorted {
        let (mode, id) = match node {
            Node::File(content) => (
                "100644",
                git_input(repo, &["hash-object", "-w", "--stdin"], content.as_bytes()),
            ),
            Node::Link(target) => (
                "120000",
                git_input(repo, &["hash-object", "-w", "--stdin"], target.as_bytes()),
            ),
            Node::Dir(inner) => ("40000", write_tree(repo, inner)),
        };
        raw.extend_from_slice(format!("{mode} {name}\0").as_bytes());
        for pair in id.as_bytes().chunks(2) {
            raw.push(u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap());
        }
    }
    git_input(
        repo,
        &["hash-object", "-w", "-t", "tree", "--literally", "--stdin"],
        &raw,
    )
}

/// A commit on `parent` whose tree is `entries`, written straight into the repository.
pub fn craft_commit(repo: &Path, parent: &str, entries: &[(&'static str, Node)]) -> String {
    let tree = write_tree(repo, entries);
    git(repo, &["commit-tree", &tree, "-p", parent, "-m", "crafted"])
}

pub fn received_with(head: &str, work: &str) -> Received {
    Received {
        move_id: MOVE_ID.to_owned(),
        branch: "main".to_owned(),
        head: head.to_owned(),
        staged: None,
        work: Some(work.to_owned()),
    }
}

/// The names in a folder, sorted.
pub fn names_in(directory: &Path) -> Vec<String> {
    let mut names = Vec::new();
    for entry in fs::read_dir(directory).unwrap() {
        names.push(entry.unwrap().file_name().to_string_lossy().into_owned());
    }
    names.sort();
    names
}

/// Git run as a person would, with no care and nothing but an identity: no override of the
/// repository's own configuration, so what the repository names is what starts.
pub fn plain_git(directory: &Path, arguments: &[&str]) {
    Command::new("git")
        .current_dir(directory)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_NAME", "x")
        .env("GIT_AUTHOR_EMAIL", "x@example.invalid")
        .env("GIT_COMMITTER_NAME", "x")
        .env("GIT_COMMITTER_EMAIL", "x@example.invalid")
        .args(arguments)
        .output()
        .unwrap();
}

/// A commit on the target's head with the given entries, as a received move.
pub fn crafted(pair: &Pair, entries: &[(&'static str, Node)]) -> carry::Received {
    let head = git(&pair.target, &["rev-parse", "HEAD"]);
    let work = craft_commit(&pair.target, &head, entries);
    received_with(&head, &work)
}

pub fn unsafe_name(
    pair: &Pair,
    rules: &carry::Rules,
    entries: &[(&'static str, Node)],
) -> Option<String> {
    let received = crafted(pair, entries);
    match carry::check_paths(&pair.target, rules, &received) {
        Ok(()) => None,
        Err(Error::UnsafePath(name)) => Some(name),
        Err(other) => panic!("{other:?}"),
    }
}

/// A git probe that prepends `dir` to the system PATH, for tests wrapping git.
pub fn probe_prepending(dir: &Path) -> soyeht_platform::git::Probe {
    let base = soyeht_platform::git::Probe::system();
    let paths = std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&base.path));
    soyeht_platform::git::Probe {
        path: std::env::join_paths(paths).unwrap(),
        ..base
    }
}

/// The real `git` of the current PATH.
pub fn real_git_path() -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|d| d.join("git"))
        .find(|p| p.is_file())
        .unwrap()
}

/// Puts a `git` in the new folder `bin` that runs the shell text `first` and then the real one.
#[cfg(unix)]
pub fn wrap_git(bin: &Path, first: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(bin).unwrap();
    let wrapper = bin.join("git");
    let real = real_git_path();
    let text = format!("#!/bin/sh\n{first}\nexec '{}' \"$@\"\n", real.display());
    fs::write(&wrapper, text).unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
}
