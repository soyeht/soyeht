use super::*;
use crate::{
    editor::test_fixture::EditorFixture, hooks::Hooks, offload::Background,
    supervisor_link::tests::short_directory, test_panes::insert_agent_pane,
};
use soyeht_protocol::{PromptItem, PromptOrigin, PromptStatus};
use std::{
    fs,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

fn write_request(path: &Path) -> NativeRequest {
    receive(
        "pane",
        1,
        1,
        json!(1),
        "fs/write_text_file".into(),
        json!({"sessionId":"s","path":path,"content":"#!/bin/sh\n"}),
        0,
    )
}

/// The write of an agent to a repository's own folder is refused in the effect itself, with the
/// code of a refused argument and before anything is recorded (a file the editor tracks is written by a route that
/// does not go through the file API).
#[test]
fn an_agent_write_into_the_git_folder_is_refused_with_its_own_code() {
    let directory = short_directory();
    let core = Core::open(&directory).unwrap();
    fs::create_dir_all(directory.join(".git/hooks")).unwrap();
    let hook = directory.join(".git/hooks/pre-commit");
    let folder = Arc::new(Folder::new(&directory));
    let refused = core
        .decide_file_write("pane", &folder, &hook, &write_request(&hook))
        .err()
        .unwrap();
    assert_eq!(
        i64::from(refused.code),
        error_code(&ErrorKind::InvalidParams),
        "an adapter reads -32002 as a missing session"
    );
    assert!(!hook.exists(), "the hook was written");

    crate::test_paths::remove_after(core, directory);
}

/// The write itself refuses the folder too; the effect answers that with the same code, and a
/// failure of another kind stays a failure.
#[test]
fn the_refusal_of_the_write_itself_keeps_the_code_of_the_effects_check() {
    let directory = short_directory();
    let hook = directory.join(".git/hooks/pre-commit");
    let error = filesystem::write(&directory, &hook, "#!/bin/sh\n").unwrap_err();
    let answer = write_failure(&error);
    assert_eq!(answer.code, write_refused("x").code);
    assert_ne!(answer.code, write_failure(&errors::invalid("other")).code);
    assert_eq!(
        write_failure(&errors::invalid("other")).code,
        failure("x").code
    );
    assert!(!directory.join(".git").exists());
    let _ = fs::remove_dir_all(&directory);
}

/// What the clock says when the agent asks.
const ASKED_MS: i64 = 1_000;
/// How long a test waits for work that is on its way.
const LIMIT: Duration = Duration::from_secs(30);

/// Holds each piece of an agent's disk work until the test lets it go, and says which began. The
/// lookup of the file of a write is one of them only in the tests that ask for it.
struct HeldDisk {
    lookups: AtomicBool,
    began: Mutex<Vec<String>>,
    go: Mutex<mpsc::Receiver<()>>,
}

impl Hooks for HeldDisk {
    fn before_disk_work(&self, method: &str) {
        if method == file_work::LOOKUP && !self.lookups.load(Ordering::Relaxed) {
            return;
        }
        self.began.lock().unwrap().push(method.into());
        self.go.lock().unwrap().recv_timeout(LIMIT).unwrap();
    }

    fn pause_editor_autosave(&self) -> bool {
        true
    }
}

/// An agent in a project whose `note.txt` the editor has open, with its disk work held.
struct Asking {
    editor: EditorFixture,
    file_id: String,
    disk: Arc<HeldDisk>,
    go: mpsc::Sender<()>,
    asked: Vec<String>,
}

impl Asking {
    async fn new() -> Self {
        let mut editor = EditorFixture::new(&[("note.txt", "first\n")]).await;
        let opened = editor.open("note.txt", false);
        let (root, workspace) = (editor.project(), editor.workspace_id.clone());
        insert_agent_pane(&mut editor.core, &root, "agent", &workspace);
        let stored = &mut editor.core.panes.get_mut("agent").unwrap().stored;
        stored.instance_id = Some("instance".into());
        stored.supervisor_id = Some("supervisor".into());
        let mut state = editor.core.agent_state("agent").unwrap();
        state.session_id = Some("s".into());
        editor.core.replace_agent_state("agent", state).unwrap();
        let (go, held) = mpsc::channel();
        let disk = Arc::new(HeldDisk {
            lookups: AtomicBool::default(),
            began: Mutex::default(),
            go: Mutex::new(held),
        });
        editor.core.hooks = disk.clone();
        editor.core.background = Background::default();
        Self {
            file_id: opened["file"]["fileId"].as_str().unwrap().into(),
            editor,
            disk,
            go,
            asked: Vec::new(),
        }
    }

    /// An agent whose write of "second" is out: it began and did not end.
    async fn with_a_write_out() -> Self {
        let mut agent = Self::new().await;
        agent.write("second\n");
        agent.began(1);
        agent
    }

    /// An agent whose write of "second" is out, at the lookup of its file.
    async fn with_a_lookup_out() -> Self {
        let mut agent = Self::new().await;
        agent.disk.lookups.store(true, Ordering::Relaxed);
        agent.write("second\n");
        assert_eq!(agent.began(1), [file_work::LOOKUP]);
        agent
    }

    /// An agent whose write of "second" has its file found and waits for another job on it.
    async fn with_a_write_that_waits() -> Self {
        let mut agent = Self::new().await;
        let folder = Folder::new(agent.editor.project());
        let note = filesystem::locate_to_write(&folder, &agent.note()).unwrap();
        let core = &mut agent.editor.core;
        let write = core.prepare_agent_write("agent", &note, "note.txt", "");
        core.background.busy(&write.unwrap().unwrap().job_key());
        agent.write("second\n");
        agent.until("the write waits", |agent| {
            let work = &agent.editor.core.agents.agent("agent").files_under_way;
            work.as_ref().is_some_and(|work| work.waiting.is_some())
        });
        agent
    }

    /// The agent's questions are looked at when `waited_ms` passed since it began to ask.
    fn look_after(&mut self, waited_ms: i64) {
        self.editor.at(ASKED_MS + waited_ms);
        let core = &mut self.editor.core;
        let mut state = core.agent_state("agent").unwrap();
        core.decide_open_questions("agent", &mut state).unwrap();
    }

    /// The agent was sent one answer to each of its `count` requests, and no other.
    fn was_answered_once(&self, count: usize) {
        let store = &self.editor.core.store;
        assert_eq!(store.agent_outbox("agent").unwrap().len(), count);
    }

    fn told(&self, asked: usize) -> String {
        let answer = self.answer(asked).expect("it is answered");
        answer["error"]["message"].to_string()
    }

    fn note(&self) -> std::path::PathBuf {
        self.editor.project().join("note.txt")
    }

    /// The agent asks `method` with `params`, and the engine looks at what is open.
    fn ask(&mut self, method: &str, mut params: Value) {
        params["sessionId"] = json!("s");
        let sequence = self.asked.len() as u64 + 1;
        let (id, now) = (json!(sequence), self.editor.core.now_ms());
        let request = receive("agent", 1, sequence, id, method.into(), params, now);
        self.asked.push(request.request_id.clone());
        let changes = Changes {
            received: vec![request],
            ..Changes::default()
        };
        let core = &mut self.editor.core;
        let saved = core.pane("agent").unwrap().stored.clone();
        let state = core.agent_state("agent").unwrap();
        core.commit_agent(saved, state, changes, None, json!({}))
            .unwrap();
        core.run_native_files("agent").unwrap();
    }

    fn write(&mut self, content: &str) {
        let path = self.note();
        self.ask(file_work::WRITE, json!({"path":path,"content":content}));
    }

    /// The person types in the note and takes it back.
    fn type_and_undo(&mut self) {
        let typed = self.editor.type_at(&self.file_id, 0, 0, "my ");
        let undo = json!({"fileId":self.file_id,"baseRevision":typed["file"]["revision"],
            "idempotencyKey":Uuid::new_v4().to_string()});
        self.editor.call("file.undo", undo);
    }

    /// The text that the review of the agent's change starts from, if the change has a review.
    fn reviewed_from(&self) -> Option<String> {
        let review = self.editor.core.store.editor_agent_review(&self.file_id);
        review.unwrap().map(|review| review.baseline_text)
    }

    fn answer(&self, asked: usize) -> Option<Value> {
        let request = self.editor.core.store.agent_request(&self.asked[asked]);
        request
            .unwrap()
            .unwrap()
            .result
            .map(|answer| answer["native"].clone())
    }

    /// The first request was refused, and the git folder has the text it had.
    #[cfg(unix)]
    fn first_is_refused(&self) {
        let answer = self.answer(0).expect("it is answered");
        assert_eq!(answer["error"]["code"], json!(write_refused("x").code));
        let held = fs::read_to_string(self.editor.project().join(".git/config")).unwrap();
        assert_eq!(held, "[core]\n");
    }

    /// Applies what ended, as the tick does, until `done`.
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + LIMIT;
        while !done(self) {
            assert!(Instant::now() < deadline, "never: {what}");
            self.editor.core.apply_background();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Waits until `count` pieces of disk work began.
    fn began(&mut self, count: usize) -> Vec<String> {
        self.until("the disk work began", |agent| {
            agent.disk.began.lock().unwrap().len() >= count
        });
        self.disk.began.lock().unwrap().clone()
    }

    fn settle(&mut self) {
        self.until("the work is applied", |agent| {
            !agent.editor.core.background.has_work()
        });
    }

    /// Lets one piece of work go and applies it.
    fn let_go(&mut self) {
        self.go.send(()).unwrap();
        self.settle();
    }
}

#[tokio::test]
async fn the_file_requests_of_an_agent_take_effect_in_the_order_it_made_them() {
    let mut agent = Asking::new().await;
    agent.write("second\n");
    agent.write("third\n");
    let path = agent.note();
    agent.ask("fs/read_text_file", json!({"path":path}));
    agent.ask(
        "terminal/create",
        json!({"command":"/bin/sh","args":["-c","cat note.txt"]}),
    );

    let mut order = vec![file_work::WRITE.to_owned()];
    for (asked, holds) in ["second\n", "third\n"].into_iter().enumerate() {
        // The others wait: nothing of the agent begins beside the one that is out.
        agent.editor.core.run_native_files("agent").unwrap();
        agent.editor.core.run_native_terminals("agent").unwrap();
        assert_eq!(agent.began(asked + 1), order);
        assert!(agent.answer(asked).is_none(), "answered before it was done");
        let state = agent.editor.core.agent_state("agent").unwrap();
        assert!(state.terminals.is_empty(), "a command ran before the write");
        agent.let_go();
        assert_eq!(fs::read_to_string(agent.note()).unwrap(), holds);
        assert_eq!(agent.answer(asked).unwrap()["result"], json!({}));
        let next = if asked == 0 {
            file_work::WRITE
        } else {
            "fs/read_text_file"
        };
        order.push(next.into());
        agent.editor.core.run_native_files("agent").unwrap();
    }
    agent.began(3);
    agent.let_go();
    let read = agent.answer(2).unwrap();
    assert_eq!(read["result"]["content"], "third\n", "{read}");
    let _ = agent.editor.core.run_native_terminals("agent");
    let state = agent.editor.core.agent_state("agent").unwrap();
    assert!(
        !state.terminals.is_empty(),
        "the command never had its turn"
    );
}

/// The text is whole on the disk, the editor has it with the agent as its author, and nothing is
/// left to answer.
#[tokio::test]
async fn a_write_that_is_out_when_its_pane_closes_is_recorded_as_the_agents() {
    let mut agent = Asking::with_a_write_out().await;
    agent.editor.call(
        "pane.close",
        json!({"paneId":"agent","idempotencyKey":"close"}),
    );
    let closed = agent.answer(0).expect("the close answers what is open");
    agent.let_go();

    assert_eq!(fs::read_to_string(agent.note()).unwrap(), "second\n");
    assert_eq!(agent.answer(0).unwrap(), closed);
    let file = agent.file_id.clone();
    let stored = agent.editor.core.editor.stored(&file).unwrap();
    assert_eq!(stored.disk_text, "second\n");
    let history = agent
        .editor
        .call("file.history", json!({"fileId":file,"limit":1}));
    assert_eq!(history["items"][0]["author"]["actor"]["paneId"], "agent");
    assert_eq!(agent.reviewed_from().as_deref(), Some("first\n"));
}

/// What the person typed does not have the agent's text, so its save would erase it: both are kept
/// and the person chooses.
#[tokio::test]
async fn a_person_who_types_while_a_write_is_out_keeps_both_texts() {
    let mut agent = Asking::with_a_write_out().await;
    let file = agent.file_id.clone();
    agent.editor.type_at(&file, 0, 0, "my ");
    agent.let_go();

    assert_eq!(agent.answer(0).unwrap()["result"], json!({}));
    let stored = agent.editor.core.editor.stored(&file).unwrap();
    assert_eq!(stored.draft_text.as_deref(), Some("my first\n"));
    assert_eq!(stored.conflict_text.as_deref(), Some("second\n"));
}

/// The file is then as the agent's write found it, so the change is the agent's and is reviewed.
/// The second write goes on with the review that the first one left open.
#[tokio::test]
async fn what_a_person_typed_and_undid_while_a_write_is_out_changes_nothing_about_it() {
    let mut agent = Asking::new().await;
    for (count, text) in [(1, "second\n"), (2, "third\n")] {
        agent.write(text);
        agent.began(count);
        agent.type_and_undo();
        agent.let_go();

        let stored = agent.editor.core.editor.stored(&agent.file_id).unwrap();
        assert_eq!(stored.disk_text, text);
        assert_eq!((&stored.draft_text, &stored.conflict_text), (&None, &None));
        assert_eq!(agent.reviewed_from().as_deref(), Some("first\n"));
    }
}

/// The text is on the disk whatever the editor makes of it, and the agent is told what is there.
#[tokio::test]
async fn a_write_the_editor_cannot_record_is_not_told_as_a_failure() {
    let mut agent = Asking::with_a_write_out().await;
    let file = agent.file_id.clone();
    let core = &mut agent.editor.core;
    core.editor.stored_mut(&file).unwrap().revision = u64::MAX;
    agent.let_go();

    assert_eq!(fs::read_to_string(agent.note()).unwrap(), "second\n");
    assert_eq!(agent.answer(0).unwrap()["result"], json!({}));
}

/// Without a thread nothing was written, so the next look has no write to search the disk for. It is
/// the same for the lookup of its file and for the write.
#[tokio::test]
async fn a_write_that_could_not_start_is_answered_as_one_that_never_ran() {
    let mut waits = Asking::with_a_write_that_waits().await;
    waits.editor.core.background = Background::unstartable();
    waits.editor.core.run_native_files("agent").unwrap();
    let mut asks = Asking::new().await;
    asks.editor.core.background = Background::unstartable();
    asks.write("second\n");

    for mut agent in [waits, asks] {
        let answer = agent.answer(0).expect("the write is answered");
        assert_eq!(answer["error"]["message"], "Background workers stopped");
        agent.editor.core.background = Background::default();
        agent.write("third\n");
        agent.began(1);
        agent.let_go();
        assert_eq!(fs::read_to_string(agent.note()).unwrap(), "third\n");
    }
}

/// The person's save of the file, or another agent's write of it, comes first. That one may hang, and
/// the agent that waits behind it is told so as it is of its own disk work.
#[tokio::test]
async fn a_write_waits_for_the_job_of_its_file_and_no_longer_than_for_the_disk() {
    let mut agent = Asking::with_a_write_that_waits().await;
    agent.look_after(FILE_WAIT_MS - 1);
    agent.editor.core.run_native_files("agent").unwrap();
    assert!(agent.answer(0).is_none(), "answered while it waits");
    agent.editor.core.background = Background::default();
    agent.editor.core.run_native_files("agent").unwrap();
    agent.began(1);
    agent.let_go();
    assert_eq!(fs::read_to_string(agent.note()).unwrap(), "second\n");

    let mut agent = Asking::with_a_write_that_waits().await;
    agent.look_after(FILE_WAIT_MS);
    assert!(agent.told(0).contains("Nothing was read"));
    agent.editor.core.background = Background::default();
    agent.editor.core.run_native_files("agent").unwrap();
    agent.settle();
    assert_eq!(fs::read_to_string(agent.note()).unwrap(), "first\n");
    assert!(agent.told(0).contains("Nothing was read"));
    agent.was_answered_once(1);
}

/// The job of that file may never end. The write is given up when its agent was told, and what the
/// agent asks of its other files is done.
#[tokio::test]
async fn an_agent_that_was_told_goes_on_while_the_file_it_waited_for_stays_busy() {
    let mut agent = Asking::with_a_write_that_waits().await;
    agent.look_after(FILE_WAIT_MS);
    assert!(agent.told(0).contains("Nothing was read"));
    let other = agent.editor.project().join("other.txt");
    fs::write(&other, "other\n").unwrap();
    agent.ask("fs/read_text_file", json!({"path":other}));
    agent.editor.core.run_native_files("agent").unwrap();
    agent.began(1);
    agent.go.send(()).unwrap();
    agent.until("the read is answered", |agent| agent.answer(1).is_some());
    let read = agent.answer(1).unwrap();
    assert_eq!(read["result"]["content"], "other\n", "{read}");
}

/// The time of the lookup and that of the write are one wait for the agent.
#[tokio::test]
async fn the_lookup_of_a_write_counts_in_how_long_its_agent_waits() {
    let mut agent = Asking::with_a_lookup_out().await;
    agent.look_after(FILE_WAIT_MS - 1);
    assert!(agent.answer(0).is_none(), "answered while the disk works");
    agent.go.send(()).unwrap();
    assert_eq!(agent.began(2), [file_work::LOOKUP, file_work::WRITE]);
    agent.look_after(FILE_WAIT_MS);
    assert!(agent.told(0).contains("may still be written"));
    agent.let_go();
}

/// A write whose lookup ends when its agent goes on without it is not made, and the next one is.
#[tokio::test]
async fn a_lookup_that_ends_too_late_writes_nothing() {
    let mut agent = Asking::with_a_lookup_out().await;
    agent.write("third\n");
    agent.look_after(FILE_WAIT_MS);
    for asked in [0, 1] {
        assert!(agent.told(asked).contains("Nothing was read or written"));
    }
    agent.let_go();
    assert_eq!(fs::read_to_string(agent.note()).unwrap(), "first\n");
    for asked in [0, 1] {
        assert!(agent.told(asked).contains("Nothing was read or written"));
    }
    agent.was_answered_once(2);

    agent.disk.lookups.store(false, Ordering::Relaxed);
    agent.write("fourth\n");
    agent.began(2);
    agent.let_go();
    assert_eq!(fs::read_to_string(agent.note()).unwrap(), "fourth\n");
}

/// The folder of a pane is the real one, and its agent may know the project by the link it is opened
/// through. The editor has the note open and not the other file; the last one is new.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_names_its_files_by_the_folder_or_by_a_link_to_it() {
    let mut agent = Asking::new().await;
    let project = agent.editor.project();
    fs::write(project.join("other.txt"), "first\n").unwrap();
    let link = agent.editor.root.join("link");
    soyeht_platform::fs::symlink(&project, &link).unwrap();
    for (folder, text) in [(&project, "by its folder\n"), (&link, "by the link\n")] {
        for name in ["note.txt", "other.txt", "new.txt"] {
            let asked = agent.asked.len();
            let path = folder.join(name);
            agent.ask(file_work::WRITE, json!({"path":path,"content":text}));
            agent.began(asked + 1);
            agent.let_go();
            assert_eq!(agent.answer(asked).unwrap()["result"], json!({}), "{name}");
            assert_eq!(fs::read_to_string(project.join(name)).unwrap(), text);

            agent.ask("fs/read_text_file", json!({"path":path}));
            agent.let_go();
            let read = agent.answer(asked + 1).unwrap();
            assert_eq!(read["result"]["content"], text, "{name}: {read}");
        }
    }
    let stored = agent.editor.core.editor.stored(&agent.file_id).unwrap();
    assert_eq!(stored.disk_text, "by the link\n", "the editor missed it");
}

/// A pane may have been stored with a link for its folder: that of a task has the path that the
/// worktree tool gave.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_whose_folder_is_stored_as_a_link_reads_and_writes_in_it() {
    let mut agent = Asking::new().await;
    let project = agent.editor.project();
    let link = agent.editor.root.join("link");
    soyeht_platform::fs::symlink(&project, &link).unwrap();
    let pane = agent.editor.core.panes.get_mut("agent").unwrap();
    pane.stored.pane.cwd = link.to_str().unwrap().into();
    for (asked, path) in [link.join("note.txt"), project.join("new.txt")]
        .into_iter()
        .enumerate()
    {
        agent.ask(file_work::WRITE, json!({"path":path,"content":"mine\n"}));
        agent.began(asked * 2 + 1);
        agent.let_go();
        agent.ask("fs/read_text_file", json!({"path":path}));
        agent.let_go();
        let read = agent.answer(asked * 2 + 1).unwrap();
        assert_eq!(read["result"]["content"], "mine\n", "{read}");
    }
}

/// The worktree of a task may lie in a `.git` folder, and the agent may name its files by that place.
/// A `.git` inside the worktree is refused as ever.
#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_lies_in_a_git_folder_is_written_by_both_its_names() {
    let mut agent = Asking::new().await;
    let real = agent.editor.root.join("repository/.git/worktrees/task");
    let link = agent.editor.root.join("task");
    fs::create_dir_all(real.join(".git")).unwrap();
    soyeht_platform::fs::symlink(&real, &link).unwrap();
    let pane = agent.editor.core.panes.get_mut("agent").unwrap();
    pane.stored.pane.cwd = link.to_str().unwrap().into();
    // The first one is asked before the engine knows where the folder is.
    for (asked, folder) in [&real, &real, &link].into_iter().enumerate() {
        let path = folder.join("new.txt");
        agent.ask(file_work::WRITE, json!({"path":path,"content":"mine\n"}));
        agent.began(asked + 1);
        agent.let_go();
        assert_eq!(agent.answer(asked).unwrap()["result"], json!({}));
    }
    for (asked, folder) in [(3, &real), (4, &link)] {
        let path = folder.join(".git/config");
        agent.ask(file_work::WRITE, json!({"path":path,"content":"mine\n"}));
        agent.settle();
        let refused = agent.answer(asked).unwrap();
        let code = &refused["error"]["code"];
        assert_eq!(*code, json!(write_refused("x").code), "{refused}");
    }
    assert!(!real.join(".git/config").exists());
}

/// The agent was given a place, and a link put there later does not take it to another one. A folder
/// that the pane is given instead is its own, as that of a task is.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_does_not_follow_its_folder_to_another_place() {
    let mut agent = Asking::new().await;
    let (project, note) = (agent.editor.project(), agent.note());
    let other = agent.editor.root.join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("note.txt"), "other\n").unwrap();
    let read = |agent: &mut Asking, note: &Path| {
        let asked = agent.asked.len();
        agent.ask("fs/read_text_file", json!({"path":note}));
        agent.let_go();
        agent.answer(asked).unwrap()
    };
    assert_eq!(read(&mut agent, &note)["result"]["content"], "first\n");
    fs::rename(&project, agent.editor.root.join("moved")).unwrap();
    soyeht_platform::fs::symlink(&other, &project).unwrap();

    let refused_read = read(&mut agent, &note);
    agent.write("mine\n");
    agent.settle();
    for refused in [refused_read, agent.answer(2).unwrap()] {
        let code = &refused["error"]["code"];
        assert_eq!(*code, json!(write_refused("x").code), "{refused}");
        let told = refused["error"]["message"].as_str().unwrap();
        assert!(told.contains(project.to_str().unwrap()), "{told}");
        assert!(told.contains("in a new pane"), "{told}");
    }
    let kept = fs::read_to_string(other.join("note.txt")).unwrap();
    assert_eq!(kept, "other\n");

    let pane = agent.editor.core.panes.get_mut("agent").unwrap();
    pane.stored.pane.cwd = other.to_str().unwrap().into();
    let answer = read(&mut agent, &other.join("note.txt"));
    assert_eq!(answer["result"]["content"], "other\n", "{answer}");
}

/// The refusal says which folder the agent has, so that it can name its files by it.
#[cfg(unix)]
#[tokio::test]
async fn a_link_that_leads_out_of_the_folder_is_refused_by_every_spelling() {
    let mut agent = Asking::new().await;
    let (project, base) = (agent.editor.project(), agent.editor.root.clone());
    let (link, outside) = (base.join("link"), base.join("outside"));
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "private\n").unwrap();
    soyeht_platform::fs::symlink(&project, &link).unwrap();
    soyeht_platform::fs::symlink(&outside, project.join("out")).unwrap();
    for folder in [project.join("out"), link.join("out"), outside.clone()] {
        for (name, method) in [
            ("secret.txt", "fs/read_text_file"),
            ("secret.txt", file_work::WRITE),
            ("new.txt", file_work::WRITE),
        ] {
            let (asked, path) = (agent.asked.len(), folder.join(name));
            agent.go.send(()).unwrap();
            agent.ask(method, json!({"path":path,"content":"mine\n"}));
            agent.settle();
            let told = agent.answer(asked).unwrap()["error"]["message"].clone();
            let names_the_folder = told.as_str().unwrap().contains(project.to_str().unwrap());
            assert!(names_the_folder, "{method} {}: {told}", path.display());
        }
    }
    let secret = fs::read_to_string(outside.join("secret.txt")).unwrap();
    assert_eq!(secret, "private\n");
    assert!(!outside.join("new.txt").exists());
}

/// The write was decided for the file its path led to. It is not made in another place, whether the
/// editor has the file or not.
#[cfg(unix)]
#[tokio::test]
async fn a_write_whose_folder_becomes_a_link_to_another_one_is_refused() {
    for open in [true, false] {
        let mut agent = Asking::new().await;
        let project = agent.editor.project();
        for folder in ["notes", "second"] {
            fs::create_dir(project.join(folder)).unwrap();
            fs::write(project.join(folder).join("a.txt"), "first\n").unwrap();
        }
        if open {
            agent.editor.open("notes/a.txt", false);
        }
        let path = project.join("notes/a.txt");
        agent.ask(file_work::WRITE, json!({"path":path,"content":"mine\n"}));
        agent.began(1);
        fs::rename(project.join("notes"), project.join("moved")).unwrap();
        soyeht_platform::fs::symlink(project.join("second"), project.join("notes")).unwrap();
        agent.let_go();

        assert!(agent.told(0).contains("another place"), "{}", agent.told(0));
        let code = &agent.answer(0).unwrap()["error"]["code"];
        assert_eq!(*code, json!(write_refused("x").code));
        for folder in ["moved", "second"] {
            let kept = fs::read_to_string(project.join(folder).join("a.txt"));
            assert_eq!(kept.unwrap(), "first\n", "{folder}, open: {open}");
        }
    }
}

/// The agent goes on without its answers, and the write that ends at last is still its own.
#[tokio::test]
async fn a_disk_that_does_not_answer_does_not_keep_the_agent_waiting_for_ever() {
    let mut agent = Asking::new().await;
    agent.write("second\n");
    agent.write("third\n");
    agent.began(1);
    agent.look_after(0);
    assert!(agent.answer(0).is_none(), "answered while the disk works");

    agent.look_after(FILE_WAIT_MS);
    let told = [agent.answer(0).unwrap(), agent.answer(1).unwrap()];
    let says = |asked: usize| told[asked]["error"]["message"].to_string();
    assert!(says(0).contains("may still be written"), "{}", says(0));
    assert!(says(1).contains("Nothing was read"), "{}", says(1));

    agent.let_go();
    let after = [agent.answer(0).unwrap(), agent.answer(1).unwrap()];
    assert_eq!(after, told, "a request was answered twice");
    assert_eq!(fs::read_to_string(agent.note()).unwrap(), "second\n");
    assert!(agent.reviewed_from().is_some(), "the change has no review");
}

/// A link of the project leads the editor to the file; the write follows the same rule there.
#[cfg(unix)]
#[tokio::test]
async fn a_link_to_the_git_folder_does_not_let_an_agent_write_a_file_open_in_the_editor() {
    let mut agent = Asking::new().await;
    let project = agent.editor.project();
    fs::create_dir(project.join(".git")).unwrap();
    fs::write(project.join(".git/config"), "[core]\n").unwrap();
    std::os::unix::fs::symlink(project.join(".git"), project.join("link")).unwrap();
    agent.editor.open(".git/config", false);

    let path = project.join("link/config");
    agent.ask(file_work::WRITE, json!({"path":path,"content":"mine\n"}));
    agent.settle();

    agent.first_is_refused();
}

/// The folder of the file becomes a link to the git folder after the write was decided.
#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_becomes_a_link_to_the_git_folder_is_not_written_through() {
    let mut agent = Asking::new().await;
    let project = agent.editor.project();
    for folder in [".git", "notes"] {
        fs::create_dir(project.join(folder)).unwrap();
        fs::write(project.join(folder).join("config"), "[core]\n").unwrap();
    }
    agent.editor.open("notes/config", false);
    let path = project.join("notes/config");
    agent.ask(file_work::WRITE, json!({"path":path,"content":"mine\n"}));
    agent.began(1);
    fs::rename(project.join("notes"), project.join("moved")).unwrap();
    std::os::unix::fs::symlink(project.join(".git"), project.join("notes")).unwrap();
    agent.let_go();

    agent.first_is_refused();
}

/// An interruption answers what still waits, and leaves a write that began to its own answer.
#[tokio::test]
async fn an_interrupted_turn_does_not_say_a_write_that_began_was_cancelled() {
    let mut agent = Asking::new().await;
    let mut state = agent.editor.core.agent_state("agent").unwrap();
    state.active = Some(PromptItem {
        prompt_id: Uuid::new_v4().to_string(),
        text: "write the note".into(),
        origin: PromptOrigin::Human,
        status: PromptStatus::Active,
        queued_at: "now".into(),
        generation: Some(1),
        attachments: None,
        agent_message: None,
    });
    let core = &mut agent.editor.core;
    core.replace_agent_state("agent", state).unwrap();
    agent.write("second\n");
    agent.write("third\n");
    agent.began(1);
    let interrupt = json!({"paneId":"agent","idempotencyKey":"interrupt"});
    let interrupted = agent.editor.call("pane.cancel", interrupt);
    assert_eq!(interrupted["cancelling"], true);

    assert!(agent.answer(0).is_none(), "the write that began");
    let waiting = agent.answer(1).expect("the write that waits");
    assert_eq!(waiting["error"]["message"], "Native request cancelled");
    agent.let_go();
    assert_eq!(agent.answer(0).unwrap()["result"], json!({}));
}

/// Opening a file changes which job its writes belong to: the write that is out stays the only one.
#[tokio::test]
async fn a_file_the_person_opens_while_its_write_is_out_is_written_once() {
    let mut agent = Asking::new().await;
    let path = agent.editor.project().join("other.txt");
    fs::write(&path, "first\n").unwrap();
    agent.ask(file_work::WRITE, json!({"path":path,"content":"second\n"}));
    agent.began(1);
    agent.editor.open("other.txt", false);
    agent.editor.core.run_native_files("agent").unwrap();
    agent.let_go();

    assert_eq!(agent.began(1), [file_work::WRITE], "the write ran twice");
    assert_eq!(agent.answer(0).unwrap()["result"], json!({}));
    assert_eq!(fs::read_to_string(&path).unwrap(), "second\n");
}
