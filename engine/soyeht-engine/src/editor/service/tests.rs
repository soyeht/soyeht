use crate::editor::SystemFiles;
use soyeht_protocol::EditorLanguage;
use std::{
    fs,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use uuid::Uuid;
use {super::*, soyeht_platform::testing::rooted};

#[derive(Default)]
struct FakeFiles {
    canonical: BTreeMap<PathBuf, PathBuf>,
    contents: BTreeMap<PathBuf, String>,
    writes: Arc<Mutex<Vec<(PathBuf, String)>>>,
}

impl FileSystemPort for FakeFiles {
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.canonical
            .get(path)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "fixture path"))
    }
    fn project_files(&self, _root: &Path) -> io::Result<Vec<ProjectFile>> {
        Ok(Vec::new())
    }
    fn read_text(&self, path: &Path, limit: usize) -> io::Result<String> {
        let text = self
            .contents
            .get(path)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "fixture file"))?;
        (text.len() <= limit)
            .then_some(text)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "fixture too large"))
    }
    fn read_binary(&self, path: &Path, limit: usize) -> io::Result<Vec<u8>> {
        let bytes = self
            .contents
            .get(path)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "fixture file"))?
            .as_bytes()
            .to_vec();
        (bytes.len() <= limit)
            .then_some(bytes)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "fixture too large"))
    }
    fn write_text_if_unchanged(
        &self,
        path: &Path,
        _expected: &str,
        text: &str,
        _read_only: ReadOnly,
    ) -> io::Result<bool> {
        self.writes
            .lock()
            .map_err(|_| io::Error::other("fixture lock"))?
            .push((path.into(), text.into()));
        Ok(true)
    }
    fn create_text_if_absent(
        &self,
        root: &Path,
        relative: &Path,
        _text: &str,
    ) -> io::Result<PathBuf> {
        Ok(root.join(relative))
    }
    fn creation_target_exists(&self, _root: &Path, relative: &Path) -> io::Result<bool> {
        Ok(self.contents.contains_key(relative))
    }
    fn create_empty_text(&self, root: &Path, relative: &Path) -> io::Result<PathBuf> {
        Ok(root.join(relative))
    }
    fn create_binary_if_absent_or_matching(
        &self,
        root: &Path,
        relative: &Path,
        _bytes: &[u8],
    ) -> io::Result<PathBuf> {
        Ok(root.join(relative))
    }
}

struct SwappingFiles {
    root: PathBuf,
    target: PathBuf,
    outside: PathBuf,
    target_resolutions: AtomicUsize,
    wrote: Arc<AtomicBool>,
}

impl FileSystemPort for SwappingFiles {
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        if path == self.root {
            return Ok(self.root.clone());
        }
        if path == self.root.join("note.txt") {
            let call = self.target_resolutions.fetch_add(1, Ordering::SeqCst);
            return Ok(if call == 0 {
                self.target.clone()
            } else {
                self.outside.clone()
            });
        }
        Err(io::Error::new(io::ErrorKind::NotFound, "fixture path"))
    }

    fn project_files(&self, _root: &Path) -> io::Result<Vec<ProjectFile>> {
        Ok(Vec::new())
    }

    fn read_text(&self, _path: &Path, _limit: usize) -> io::Result<String> {
        Ok("before".into())
    }

    fn read_binary(&self, _path: &Path, _limit: usize) -> io::Result<Vec<u8>> {
        Ok(b"before".to_vec())
    }

    fn write_text_if_unchanged(
        &self,
        _path: &Path,
        _expected: &str,
        _text: &str,
        _overwrite: ReadOnly,
    ) -> io::Result<bool> {
        self.wrote.store(true, Ordering::SeqCst);
        Ok(true)
    }
    fn create_text_if_absent(&self, _root: &Path, _rel: &Path, _text: &str) -> io::Result<PathBuf> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn creation_target_exists(&self, _root: &Path, _relative: &Path) -> io::Result<bool> {
        Ok(false)
    }
    fn create_empty_text(&self, root: &Path, relative: &Path) -> io::Result<PathBuf> {
        Ok(root.join(relative))
    }
    fn create_binary_if_absent_or_matching(
        &self,
        root: &Path,
        relative: &Path,
        _bytes: &[u8],
    ) -> io::Result<PathBuf> {
        Ok(root.join(relative))
    }
}

#[test]
fn resolver_rejects_absolute_parent_and_symlink_escape_before_opening() {
    let root = rooted("/repo");
    let mut files = FakeFiles::default();
    files.canonical.insert(root.clone(), root.clone());
    files
        .canonical
        .insert(root.join("src/main.rs"), root.join("src/main.rs"));
    files
        .canonical
        .insert(root.join("link.rs"), rooted("/outside/secret.rs"));
    let service = Service::new(Box::new(files));

    let resolved = service.resolve(&root, "src/main.rs").unwrap();
    assert_eq!(resolved.canonical, root.join("src/main.rs"));
    assert_eq!(resolved.relative, "src/main.rs");
    let absolute = service
        .resolve_absolute(&root, &root.join("src/main.rs"))
        .unwrap();
    assert_eq!(absolute.relative, "src/main.rs");
    assert!(service.resolve(&root, "/outside/secret.rs").is_err());
    assert!(service.resolve(&root, "../secret.rs").is_err());
    assert!(service.resolve(&root, "link.rs").is_err());
    assert!(
        service
            .resolve_absolute(&root, &rooted("/outside/secret.rs"))
            .is_err()
    );
    assert!(
        service
            .resolve_absolute(&root, &root.join("link.rs"))
            .is_err()
    );
}

#[test]
fn conditional_write_re_resolves_and_rejects_a_swapped_symlink_target() {
    let root = rooted("/repo");
    let wrote = Arc::new(AtomicBool::new(false));
    let service = Service::new(Box::new(SwappingFiles {
        root: root.clone(),
        target: root.join("note.txt"),
        outside: rooted("/outside/secret.txt"),
        target_resolutions: AtomicUsize::new(0),
        wrote: wrote.clone(),
    }));
    let file = EditorFile {
        file_id: "file-1".into(),
        pane_id: None,
        workspace_id: "workspace-1".into(),
        relative_path: "note.txt".into(),
        language: EditorLanguage::PlainText,
        revision: 0,
        disk_revision: 0,
        disk_text: "before".into(),
        draft_text: None,
        draft_author: None,
        conflict_text: None,
        watching: false,
        updated_ms: 0,
    };

    assert_eq!(service.current_disk(&root, &file).unwrap(), "before");
    assert!(service.save_disk(&root, &file, "before", "after").is_err());
    assert!(!wrote.load(Ordering::SeqCst));
}

#[test]
fn document_creation_is_exclusive_recoverable_and_symlink_safe() {
    let root = std::env::temp_dir().join(format!("sn-create-{}", Uuid::new_v4()));
    let outside = std::env::temp_dir().join(format!("sn-create-outside-{}", Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(&outside).unwrap();
    let files = SystemFiles;
    let relative = Path::new("Writing/Texts/field-notes.md");

    assert!(!files.creation_target_exists(&root, relative).unwrap());
    let canonical = files.create_empty_text(&root, relative).unwrap();
    let expected = soyeht_platform::fs::canonicalize(&root.join(relative)).unwrap();
    assert_eq!(canonical, expected);
    assert_eq!(fs::read(&canonical).unwrap(), Vec::<u8>::new());
    assert!(files.creation_target_exists(&root, relative).unwrap());
    assert_eq!(files.create_empty_text(&root, relative).unwrap(), canonical);

    fs::write(&canonical, "existing work").unwrap();
    assert_eq!(
        files.create_empty_text(&root, relative).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    fs::create_dir(root.join("Writing/Screenplays")).unwrap();
    soyeht_platform::fs::symlink(&outside, root.join("Writing/Screenplays/linked")).unwrap();
    assert!(
        files
            .create_empty_text(
                &root,
                Path::new("Writing/Screenplays/linked/scene.fountain")
            )
            .is_err()
    );
    assert!(!outside.join("scene.fountain").exists());

    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(outside).unwrap();
}

#[test]
fn binary_creation_publishes_exact_content_once_and_never_clobbers() {
    let root = std::env::temp_dir().join(format!("sn-binary-{}", Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let files = SystemFiles;
    let relative = Path::new("Writing/Presentations/assets/digest.png");
    let bytes = b"\x89PNG\r\n\x1a\nfirst";

    let canonical = files
        .create_binary_if_absent_or_matching(&root, relative, bytes)
        .unwrap();
    assert_eq!(fs::read(&canonical).unwrap(), bytes);
    assert_eq!(
        files
            .create_binary_if_absent_or_matching(&root, relative, bytes)
            .unwrap(),
        canonical
    );
    assert_eq!(
        files
            .create_binary_if_absent_or_matching(&root, relative, b"\x89PNG\r\n\x1a\ndifferent")
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&canonical).unwrap(), bytes);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_file_that_cannot_be_text_is_refused_with_its_own_code() {
    use soyeht_protocol::ErrorKind;
    let root = std::env::temp_dir().join(format!("sn-refusal-{}", Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let binary = root.join("blob.bin");
    fs::write(&binary, [0xff, 0xfe, 0x00, 0x9f]).unwrap();
    let nul = root.join("nul.txt");
    fs::write(&nul, b"h\0i\0").unwrap();
    let large = root.join("large.txt");
    fs::write(
        &large,
        vec![b'a'; soyeht_protocol::limits::EDITOR_HISTORY_BYTES + 1],
    )
    .unwrap();
    let service = Service::new(Box::new(SystemFiles));
    let kind = |path: &Path| match service.read_disk(path) {
        Ok(_) => None,
        Err(error) => Some(errors::wire(error).data.kind),
    };
    assert_eq!(kind(&binary), Some(ErrorKind::FileNotText));
    assert_eq!(kind(&nul), Some(ErrorKind::FileNotText));
    assert_eq!(kind(&large), Some(ErrorKind::FileTooLarge));
    assert_eq!(kind(&root), Some(ErrorKind::InvalidParams));
    fs::remove_dir_all(root).unwrap();
}

fn temporary_note(text: &str) -> (PathBuf, PathBuf) {
    let directory = std::env::temp_dir().join(format!("soyeht-read-only-{}", Uuid::new_v4()));
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join("note.txt");
    fs::write(&path, text).unwrap();
    (directory, path)
}

fn set_read_only(path: &Path, read_only: bool) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(read_only);
    fs::set_permissions(path, permissions).unwrap();
}

/// Putting a new file over the old one, which is how a write replaces a file, does not care for a
/// read-only bit on Unix, so a caller says whether the bit holds. Windows refuses to rename over
/// a read-only file, so there the bit holds for both and `Replace` is refused as `Refuse` is.
#[cfg(windows)]
#[test]
fn the_system_disk_never_replaces_a_read_only_file_on_windows() {
    let (directory, path) = temporary_note("before");
    set_read_only(&path, true);
    for read_only in [ReadOnly::Refuse, ReadOnly::Replace] {
        let refused = SystemFiles
            .write_text_if_unchanged(&path, "before", "lost", read_only)
            .unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read_to_string(&path).unwrap(), "before");
    }
    // The refused write leaves no temporary file beside the note.
    let leftovers: Vec<_> = fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(soyeht_platform::fs::TEMPORARY_PREFIX))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    set_read_only(&path, false);
    fs::remove_dir_all(directory).unwrap();
}

#[cfg(unix)]
#[test]
fn the_system_disk_refuses_a_read_only_file_only_when_asked_to() {
    let (directory, path) = temporary_note("before");
    assert!(
        SystemFiles
            .write_text_if_unchanged(&path, "before", "kept", ReadOnly::Refuse)
            .unwrap()
    );
    set_read_only(&path, true);

    let refused = SystemFiles
        .write_text_if_unchanged(&path, "kept", "lost", ReadOnly::Refuse)
        .unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(fs::read_to_string(&path).unwrap(), "kept");

    assert!(
        SystemFiles
            .write_text_if_unchanged(&path, "kept", "replaced", ReadOnly::Replace)
            .unwrap()
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "replaced");
    set_read_only(&path, false);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_changed_read_only_file_is_reported_as_changed_not_refused() {
    let (directory, path) = temporary_note("before");
    set_read_only(&path, true);
    let written = SystemFiles
        .write_text_if_unchanged(&path, "someone else's text", "lost", ReadOnly::Refuse)
        .unwrap();
    assert!(!written);
    set_read_only(&path, false);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn the_file_an_agent_writes_is_not_looked_up_under_the_lock() {
    let root = std::env::temp_dir();
    let _held = soyeht_process::forbid("Core");
    let refused = resolve_absolute_if_contained(&SystemFiles, &root, &root.join("note.txt"));
    let refused = std::error::Error::source(&refused.err().unwrap())
        .unwrap()
        .to_string();
    assert!(refused.contains("the Core lock is held"), "{refused}");
}

fn open_test_file(text: &str) -> EditorFile {
    EditorFile {
        file_id: "file-1".into(),
        pane_id: Some("pane-1".into()),
        workspace_id: "workspace-1".into(),
        relative_path: "note.txt".into(),
        language: EditorLanguage::PlainText,
        revision: 1,
        disk_revision: 1,
        disk_text: text.into(),
        draft_text: None,
        draft_author: None,
        conflict_text: None,
        watching: true,
        updated_ms: 0,
    }
}

#[test]
fn replace_command_skips_undo_step_when_edits_do_not_match_new_text() {
    use soyeht_protocol::{Actor, FileAuthor, Role, TextPosition, TextRange};

    let mut service = Service::new(Box::new(FakeFiles::default()));
    let file = open_test_file("foo foo\n");
    service.insert(file.clone());
    let mut updated = file;
    updated.revision = 2;
    updated.disk_revision = 2;
    updated.disk_text = "bar foo\n".into();
    // Edits replace both occurrences ("bar bar\n"), which differs from updated.disk_text ("bar foo\n").
    let mismatched = [
        TextEdit {
            range: TextRange {
                start: TextPosition { line: 0, column: 0 },
                end: TextPosition { line: 0, column: 3 },
            },
            text: "bar".into(),
        },
        TextEdit {
            range: TextRange {
                start: TextPosition { line: 0, column: 4 },
                end: TextPosition { line: 0, column: 7 },
            },
            text: "bar".into(),
        },
    ];
    service
        .replace_command(updated, 1, &mismatched, 100)
        .unwrap();
    assert_eq!(service.stored("file-1").unwrap().disk_text, "bar foo\n");
    let author = FileAuthor {
        actor: Actor {
            role: Role::HumanLocal,
            client: "test".into(),
            device_id: None,
            pane_id: None,
        },
        name: "you".into(),
    };
    assert!(
        service
            .prepare_replay("file-1", 2, HistoryDirection::Undo, author, 200)
            .unwrap()
            .is_none()
    );
}

#[test]
fn replace_command_clears_save_backoff_with_save_state() {
    use soyeht_protocol::{EditorSaveFailure, TextPosition, TextRange};

    let mut service = Service::new(Box::new(FakeFiles::default()));
    let file = open_test_file("foo\n");
    service.insert(file.clone());
    service.effect_failed(
        "file-1",
        super::super::Effect::Save,
        "denied",
        EditorSaveFailure::Denied,
        10,
    );
    assert_eq!(
        service.effect_attempts("file-1", super::super::Effect::Save),
        1
    );

    let updated = EditorFile {
        revision: 2,
        disk_revision: 2,
        disk_text: "bar\n".into(),
        ..file
    };
    let edit = [TextEdit {
        range: TextRange {
            start: TextPosition { line: 0, column: 0 },
            end: TextPosition { line: 0, column: 3 },
        },
        text: "bar".into(),
    }];
    service.replace_command(updated, 1, &edit, 100).unwrap();
    assert_eq!(service.save_failure("file-1"), None);
    assert_eq!(
        service.effect_attempts("file-1", super::super::Effect::Save),
        0
    );
}

#[test]
fn clock_rollback_ends_save_watch_and_retry_waits() {
    use super::super::Effect;
    use soyeht_protocol::EditorSaveFailure;

    let mut service = Service::new(Box::new(FakeFiles::default()));
    service.insert(open_test_file("hello\n"));
    let now = 10_000_000;
    let rolled_back = now - 3_600_000;

    service.defer_save("file-1", now);
    assert!(service.due_saves(now + 1).is_empty());
    assert_eq!(service.due_saves(rolled_back), vec!["file-1"]);
    assert_eq!(service.due_saves(now + autosave_ms()), vec!["file-1"]);

    service.checked_watch("file-1", now);
    assert!(service.due_watches(now + 1).is_empty());
    assert_eq!(service.due_watches(rolled_back), vec!["file-1"]);
    assert_eq!(service.due_watches(now + WATCH_INTERVAL_MS), vec!["file-1"]);

    // The tick wakes at once for a wait that the clock's step back ended.
    for (_, wait) in service.waits(true) {
        let mut next = crate::tick_due::Next::default();
        wait.due(&mut next, rolled_back);
        assert_eq!(next.soonest(), Some(std::time::Duration::ZERO));
    }

    service.effect_failed(
        "file-1",
        Effect::Save,
        "denied",
        EditorSaveFailure::Denied,
        now,
    );
    service.effect_failed(
        "file-1",
        Effect::Watch,
        "io",
        EditorSaveFailure::Denied,
        now,
    );
    assert!(service.due_saves(now + 1).is_empty());
    assert!(service.due_watches(now + 1).is_empty());
    assert_eq!(service.due_saves(rolled_back), vec!["file-1"]);
    assert_eq!(service.due_watches(rolled_back), vec!["file-1"]);
}
