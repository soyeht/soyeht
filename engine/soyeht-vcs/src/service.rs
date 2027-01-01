use crate::{Blame, CommandPort, Diff, Error, Result, diff};
use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
};

/// Clones share one command port, so a clone can inspect on a worker thread.
#[derive(Clone)]
pub struct Service {
    commands: Arc<dyn CommandPort>,
}

impl Service {
    pub fn new(commands: Box<dyn CommandPort>) -> Self {
        Self {
            commands: Arc::from(commands),
        }
    }

    /// Runs git, so the engine calls it off its Core lock.
    pub fn inspect(&self, workspace: &Path, path: &Path, current: &str) -> Result<Diff> {
        // Once: every command of this inspection runs the same git on the same search path, also
        // when the answer changes meanwhile.
        let git = self.commands.probe();
        let (target, full) = lookup_target(workspace, path)?;
        let root = match self.commands.repository_root(&git, &target) {
            Ok(root) => root,
            // A folder that is not a repository has no baseline to compare with: no hunks.
            Err(Error::InvalidRepository) => {
                return Ok(Diff {
                    hunks: Vec::new(),
                    blame: Vec::new(),
                });
            }
            Err(error) => return Err(error),
        };
        let path = full
            .strip_prefix(&root)
            .map(Path::to_path_buf)
            .map_err(|_| Error::InvalidRepository)?;
        let Some(commit) = self.commands.head_commit(&git, &root)? else {
            return diff::build(current, "", vec![]);
        };
        let Some(baseline) = self.commands.head_file(&git, &root, &commit, &path)? else {
            return diff::build(current, "", vec![]);
        };
        let blame = parse_blame(&self.commands.blame(&git, &root, &commit, &path)?)?;
        diff::build(current, &baseline, blame)
    }

    pub fn review(&self, current: &str, baseline: &str) -> Result<Diff> {
        diff::build(current, baseline, Vec::new())
    }

    pub fn accept_hunk(&self, current: &str, baseline: &str, hunk_id: &str) -> Result<String> {
        diff::accept(current, baseline, hunk_id)
    }

    pub fn reject_hunk(&self, current: &str, baseline: &str, hunk_id: &str) -> Result<String> {
        diff::reject(current, baseline, hunk_id)
    }
}

/// The deepest folder on the way to `file` that exists inside `workspace`, whose repository is
/// the file's own, and the file's full path. A link that leaves the workspace is not followed.
fn lookup_target(workspace: &Path, file: &Path) -> Result<(PathBuf, PathBuf)> {
    let mut segments = Vec::new();
    for part in file.components() {
        match part {
            Component::Normal(segment) => segments.push(segment),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(Error::InvalidPath);
            }
        }
    }
    if segments.is_empty() {
        return Err(Error::InvalidPath);
    }
    let Ok(base) = soyeht_platform::fs::canonicalize(workspace) else {
        return Ok((workspace.to_path_buf(), PathBuf::new()));
    };
    let mut target = base.clone();
    let mut matched = 0;
    for segment in &segments[..segments.len() - 1] {
        // Git answers nothing about files from inside its own folder.
        if segment.eq_ignore_ascii_case(".git") {
            break;
        }
        let next = target.join(segment);
        let Ok(canonical) = soyeht_platform::fs::canonicalize(&next) else {
            break;
        };
        if !canonical.is_dir() || !canonical.starts_with(&base) {
            break;
        }
        target = canonical;
        matched += 1;
    }
    let mut full = target.clone();
    for segment in &segments[matched..] {
        full.push(segment);
    }
    Ok((target, full))
}

fn parse_blame(source: &str) -> Result<Vec<Blame>> {
    let mut result = Vec::new();
    let mut record: Option<BlameRecord> = None;
    for line in source.lines() {
        if let Some(current) = record.as_mut() {
            if let Some(author) = line.strip_prefix("author ") {
                current.author = bounded(author, 256);
            } else if let Some(summary) = line.strip_prefix("summary ") {
                current.summary = bounded(summary, 1024);
            } else if line.starts_with('\t') {
                result.push(current.finish()?);
                record = None;
            }
        } else if let Some(header) = header(line) {
            record = Some(header?);
        }
    }
    if record.is_some() {
        return Err(Error::MalformedBlame);
    }
    Ok(result)
}

fn header(line: &str) -> Option<Result<BlameRecord>> {
    let mut parts = line.split_ascii_whitespace();
    let commit = parts.next()?;
    let original = parts.next()?.parse::<u32>().ok()?;
    let final_line = parts.next()?.parse::<u32>().ok()?;
    let count = parts
        .next()
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(1);
    if !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) || commit.len() > 128 {
        return Some(Err(Error::MalformedBlame));
    }
    Some(Ok(BlameRecord {
        commit: commit.into(),
        original,
        final_line,
        count,
        author: String::new(),
        summary: String::new(),
    }))
}

fn bounded(value: &str, limit: usize) -> String {
    let end = value
        .char_indices()
        .map(|(index, _)| index)
        .take_while(|index| *index <= limit)
        .last()
        .unwrap_or(0);
    value[..if value.len() <= limit {
        value.len()
    } else {
        end
    }]
        .to_owned()
}

struct BlameRecord {
    commit: String,
    original: u32,
    final_line: u32,
    count: u32,
    author: String,
    summary: String,
}

impl BlameRecord {
    fn finish(&self) -> Result<Blame> {
        if self.original == 0 || self.final_line == 0 || self.count == 0 || self.author.is_empty() {
            return Err(Error::MalformedBlame);
        }
        Ok(Blame {
            line: self.final_line - 1,
            commit: self.commit.clone(),
            author: self.author.clone(),
            summary: self.summary.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LineKind, SystemGit};
    use soyeht_platform::git::Probe;
    use std::{
        collections::VecDeque,
        fs,
        process::Command,
        sync::{
            Mutex,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
    };

    struct FakeCommands {
        root: PathBuf,
        baseline: Option<String>,
        blame: String,
        calls: Mutex<VecDeque<&'static str>>,
    }

    impl CommandPort for FakeCommands {
        fn probe(&self) -> Probe {
            Probe::system()
        }

        fn repository_root(&self, _: &Probe, _: &Path) -> Result<PathBuf> {
            self.calls.lock().unwrap().push_back("root");
            Ok(self.root.clone())
        }

        fn head_commit(&self, _: &Probe, _: &Path) -> Result<Option<String>> {
            self.calls.lock().unwrap().push_back("commit");
            Ok(Some("a".repeat(40)))
        }

        fn head_file(
            &self,
            _: &Probe,
            _: &Path,
            commit: &str,
            path: &Path,
        ) -> Result<Option<String>> {
            assert_eq!(commit, "a".repeat(40));
            assert_eq!(path, Path::new("nested/src/lib.rs"));
            self.calls.lock().unwrap().push_back("head");
            Ok(self.baseline.clone())
        }

        fn blame(&self, _: &Probe, _: &Path, commit: &str, path: &Path) -> Result<String> {
            assert_eq!(commit, "a".repeat(40));
            assert_eq!(path, Path::new("nested/src/lib.rs"));
            self.calls.lock().unwrap().push_back("blame");
            Ok(self.blame.clone())
        }
    }

    #[test]
    fn fake_command_port_proves_subdirectory_mapping_and_blame() {
        let root = temporary("fake");
        let workspace = root.join("nested");
        fs::create_dir_all(&workspace).unwrap();
        let canonical_root = soyeht_platform::fs::canonicalize(&root).unwrap();
        let commands = FakeCommands {
            root: canonical_root,
            baseline: Some("one\ntwo\n".into()),
            blame: blame_fixture(),
            calls: Mutex::new(VecDeque::new()),
        };
        let service = Service::new(Box::new(commands));
        let result = service
            .inspect(&workspace, Path::new("src/lib.rs"), "one\nchanged\n")
            .unwrap();
        assert_eq!(result.hunks.len(), 1);
        assert_eq!(result.blame.len(), 1);
        assert_eq!(result.blame[0].line, 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn concurrent_inspections_of_different_repositories_do_not_serialize() {
        use std::sync::mpsc;
        use std::time::Duration;

        struct BlockingPort {
            slow: PathBuf,
            entered: mpsc::Sender<()>,
            release: Mutex<mpsc::Receiver<()>>,
        }

        impl CommandPort for BlockingPort {
            fn probe(&self) -> Probe {
                Probe::system()
            }

            fn repository_root(&self, _: &Probe, workspace: &Path) -> Result<PathBuf> {
                if workspace == self.slow {
                    let _ = self.entered.send(());
                    let _ = self
                        .release
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(2));
                }
                Ok(workspace.to_path_buf())
            }

            fn head_commit(&self, _: &Probe, _: &Path) -> Result<Option<String>> {
                Ok(None)
            }

            fn head_file(&self, _: &Probe, _: &Path, _: &str, _: &Path) -> Result<Option<String>> {
                Ok(None)
            }

            fn blame(&self, _: &Probe, _: &Path, _: &str, _: &Path) -> Result<String> {
                Ok(String::new())
            }
        }

        let root = temporary("concurrent");
        let slow = root.join("slow");
        let fast = root.join("fast");
        fs::create_dir_all(&slow).unwrap();
        fs::create_dir_all(&fast).unwrap();
        let slow_canon = soyeht_platform::fs::canonicalize(&slow).unwrap();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let service = Service::new(Box::new(BlockingPort {
            slow: slow_canon,
            entered: entered_tx,
            release: Mutex::new(release_rx),
        }));
        let slow_service = service.clone();
        let slow_path = slow.clone();
        let slow_thread = std::thread::spawn(move || {
            slow_service
                .inspect(&slow_path, Path::new("a.txt"), "x\n")
                .unwrap()
        });
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let (fast_tx, fast_rx) = mpsc::channel();
        let fast_service = service.clone();
        let fast_path = fast.clone();
        let fast_thread = std::thread::spawn(move || {
            let diff = fast_service
                .inspect(&fast_path, Path::new("b.txt"), "y\n")
                .unwrap();
            let _ = fast_tx.send(diff);
        });
        let fast_done = fast_rx.recv_timeout(Duration::from_millis(500));
        let _ = release_tx.send(());
        slow_thread.join().unwrap();
        fast_thread.join().unwrap();
        fs::remove_dir_all(root).unwrap();
        assert!(
            fast_done.is_ok(),
            "healthy repository blocked behind slow repository"
        );
    }

    /// A rescan of the login shell can land between two commands of one inspection.
    #[test]
    fn an_inspection_asks_for_its_git_once() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn counted() -> Probe {
            ASKED.fetch_add(1, Ordering::SeqCst);
            Probe::system()
        }
        let root = temporary("once");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.txt"), "one\n").unwrap();
        commit_baseline(&root);
        let service = Service::new(Box::new(SystemGit(counted)));
        // A line is added: the line that stays is blamed, so all three commands run.
        let result = service
            .inspect(&root, Path::new("a.txt"), "one\ntwo\n")
            .unwrap();
        assert_eq!(result.blame.len(), 1);
        assert_eq!(ASKED.load(Ordering::SeqCst), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn real_repository_returns_buffer_diff_and_head_blame() {
        let root = temporary("real");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/lib.rs"), "one\ntwo\nthree\n").unwrap();
        commit_baseline(&root);
        let service = Service::new(Box::new(SystemGit(Probe::system)));
        let result = service
            .inspect(
                &root,
                Path::new("src/lib.rs"),
                "one\nchanged\nthree\nfour\n",
            )
            .unwrap();
        assert_eq!(result.hunks.len(), 1);
        assert_eq!(
            result
                .blame
                .iter()
                .map(|item| item.line)
                .collect::<Vec<_>>(),
            vec![0, 2]
        );
        assert!(result.blame.iter().all(|item| item.author == "Writer"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_the_commit_does_not_have_is_an_all_added_diff_without_blame() {
        let root = temporary("untracked");
        fs::create_dir_all(root.join("notes")).unwrap();
        fs::write(root.join("notes/a.txt"), "one\n").unwrap();
        let service = Service::new(Box::new(SystemGit(Probe::system)));
        let all_added = |file: &str| {
            let result = service.inspect(&root, Path::new(file), "new\n").unwrap();
            assert_eq!(result.hunks[0].lines[0].kind, LineKind::Added, "{file}");
            assert!(result.blame.is_empty(), "{file}");
        };
        command(&root, &["init", "-q"]);
        all_added("new.rs");
        #[cfg(unix)]
        std::os::unix::fs::symlink("notes/a.txt", root.join("link")).unwrap();
        // The commit has a folder where the file is now.
        commit_baseline(&root);
        #[cfg(unix)]
        all_added("link");
        fs::remove_dir_all(root.join("notes")).unwrap();
        fs::write(root.join("notes"), "new\n").unwrap();
        all_added("notes");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_that_is_not_a_repository_has_no_hunks_and_no_blame() {
        let root = temporary("no-repository");
        fs::create_dir_all(&root).unwrap();
        let service = Service::new(Box::new(SystemGit(Probe::system)));
        let result = service
            .inspect(&root, Path::new("note.txt"), "one\ntwo\n")
            .unwrap();
        assert!(result.hunks.is_empty());
        assert!(result.blame.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn submodule_and_nested_repository_files_diff_and_blame_against_their_own_head() {
        let root = temporary("nested-and-sub");
        let _ = fs::remove_dir_all(&root);
        let outer = root.join("outer");
        let sub_src = root.join("sub-src");
        fs::create_dir_all(&outer).unwrap();
        fs::create_dir_all(&sub_src).unwrap();
        fs::write(outer.join("outer.txt"), "outer\n").unwrap();
        commit_baseline(&outer);

        let nested = outer.join("nested");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("lib.rs"), "one\ntwo\n").unwrap();
        commit_baseline(&nested);

        fs::write(sub_src.join("mod.rs"), "alpha\nbeta\n").unwrap();
        commit_baseline(&sub_src);
        command(
            &outer,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "-q",
                sub_src.to_str().unwrap(),
                "sub",
            ],
        );
        command(
            &outer,
            &[
                "-c",
                "user.name=Writer",
                "-c",
                "user.email=writer@example.invalid",
                "commit",
                "-qm",
                "add sub",
            ],
        );

        let service = Service::new(Box::new(SystemGit(Probe::system)));
        let nested_clean = service
            .inspect(&outer, Path::new("nested/lib.rs"), "one\ntwo\n")
            .unwrap();
        assert!(nested_clean.hunks.is_empty());
        assert_eq!(nested_clean.blame.len(), 2);

        let sub_clean = service
            .inspect(&outer, Path::new("sub/mod.rs"), "alpha\nbeta\n")
            .unwrap();
        assert!(sub_clean.hunks.is_empty());
        let of_git = service.inspect(&outer, Path::new(".git/info/exclude"), "x\n");
        assert_eq!(of_git.unwrap().hunks.len(), 1);
        assert_eq!(sub_clean.blame.len(), 2);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn blame_lines_with_numbers_or_hex_tokens_are_not_mistaken_for_headers() {
        let sha = "a".repeat(40);
        let source = format!(
            "{sha} 1 1 1\nauthor Writer\nsummary 1 2\n\trgb 255 0 0\n\
             {sha} 2 2 1\nauthor Writer\nsummary baseline\n\t0 1 2\n\
             {sha} 3 3 1\nauthor Writer\nsummary baseline\n\tabc 1 2\n\
             {sha} 4 4 1\nauthor Writer\nsummary baseline\n\t// 1 2\n"
        );
        let blame = parse_blame(&source).unwrap();
        assert_eq!(
            blame.iter().map(|item| item.line).collect::<Vec<_>>(),
            vec![0, 1, 2, 3]
        );
        assert_eq!(blame[0].summary, "1 2");
    }

    #[test]
    fn inspect_head_move_keeps_baseline_and_blame_on_the_same_commit() {
        struct MovingHead {
            inner: SystemGit,
            root: PathBuf,
            branch: &'static str,
            moved: AtomicBool,
        }

        impl CommandPort for MovingHead {
            fn probe(&self) -> Probe {
                self.inner.probe()
            }

            fn repository_root(&self, git: &Probe, workspace: &Path) -> Result<PathBuf> {
                self.inner.repository_root(git, workspace)
            }

            fn head_commit(&self, git: &Probe, repository: &Path) -> Result<Option<String>> {
                self.inner.head_commit(git, repository)
            }

            fn head_file(
                &self,
                git: &Probe,
                repository: &Path,
                commit: &str,
                path: &Path,
            ) -> Result<Option<String>> {
                self.inner.head_file(git, repository, commit, path)
            }

            fn blame(
                &self,
                git: &Probe,
                repository: &Path,
                commit: &str,
                path: &Path,
            ) -> Result<String> {
                if !self.moved.swap(true, Ordering::SeqCst) {
                    command(&self.root, &["checkout", "-q", self.branch]);
                }
                self.inner.blame(git, repository, commit, path)
            }
        }

        let root = temporary("head-move");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
        commit_baseline(&root);
        command(&root, &["checkout", "-q", "-b", "other"]);
        fs::write(root.join("a.txt"), "other\nlines\n").unwrap();
        command(&root, &["add", "a.txt"]);
        commit_as(&root, "Other", "moved");
        command(&root, &["checkout", "-q", "-"]);
        command(&root, &["checkout", "-q", "-b", "removed"]);
        command(&root, &["rm", "-q", "a.txt"]);
        commit_as(&root, "Other", "removed");
        command(&root, &["checkout", "-q", "-"]);

        for branch in ["other", "removed"] {
            let service = Service::new(Box::new(MovingHead {
                inner: SystemGit(Probe::system),
                root: root.clone(),
                branch,
                moved: AtomicBool::new(false),
            }));
            let diff = service
                .inspect(&root, Path::new("a.txt"), "one\nchanged\n")
                .unwrap();
            assert_eq!(diff.blame.len(), 1, "{branch}");
            assert_eq!(diff.blame[0].line, 0, "{branch}");
            assert_eq!(diff.blame[0].author, "Writer", "{branch}");
            assert_eq!(diff.blame[0].summary, "baseline", "{branch}");
            command(&root, &["checkout", "-q", "-"]);
        }
        fs::remove_dir_all(root).unwrap();
    }

    fn blame_fixture() -> String {
        format!(
            "{} 1 1 1\nauthor Writer\nsummary baseline\nfilename nested/src/lib.rs\n\tone\n{} 2 2 1\nauthor Writer\nsummary baseline\nfilename nested/src/lib.rs\n\ttwo\n",
            "a".repeat(40),
            "a".repeat(40)
        )
    }

    fn temporary(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("soyeht-vcs-{label}-{}", std::process::id()))
    }

    /// Makes `root` a repository whose one commit holds what is in it, by `Writer`.
    fn commit_baseline(root: &Path) {
        command(root, &["init", "-q"]);
        command(root, &["add", "."]);
        commit_as(root, "Writer", "baseline");
    }

    fn commit_as(root: &Path, author: &str, message: &str) {
        let name = format!("user.name={author}");
        let email = format!("user.email={author}@example.invalid");
        command(root, &["-c", &name, "-c", &email, "commit", "-qm", message]);
    }

    fn command(root: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    }
}
