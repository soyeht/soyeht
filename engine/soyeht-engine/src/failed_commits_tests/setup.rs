//! What the cases need in place before the request they try.

use super::{AGENT, Rig, text};
use crate::{
    agents::{Changes, effects, state::State},
    avatar_builder::AvatarBuilder,
    editor::persistence::stored_version,
    hooks::Hooks,
    keep_awake::{Applied, AwakePort, Helper},
    test_panes,
};
use serde_json::{Value, json};
use soyeht_platform::power;
use soyeht_protocol::{
    Actor, PromptOrigin, Role, Task, TaskExecutor, TaskWorktree, attachment::attachment_header,
    method,
};
use soyeht_store::{database::Change, editor::EditorAgentReview, tasks::TaskReservation};
use std::{fs, sync::Arc};

const AT: &str = "2026-01-01T00:00:00Z";
const DEVICE: &str = "phone";

/// In place of what a request that is taken would start on this computer.
pub(super) struct StandIns;

impl Hooks for StandIns {
    fn keep_awake_port(&self) -> Option<Box<dyn AwakePort>> {
        Some(Box::new(Self))
    }

    fn avatar_builder(&self) -> Option<Arc<dyn AvatarBuilder>> {
        Some(crate::avatars::tests::build::failing())
    }
}

impl AwakePort for StandIns {
    fn apply(&mut self, _: bool, _: Helper<'_>) -> Result<Applied, power::Error> {
        Err(power::Error::Unsupported)
    }

    fn source(&mut self) -> power::Source {
        power::Source::MAINS
    }
}

impl Rig {
    pub(super) fn file(&mut self) -> Value {
        let params = json!({"workspaceId":self.workspace,"path":"notes.txt"});
        self.send(method::FILE_OPEN, params)["file"].clone()
    }

    pub(super) fn task(&mut self) -> Value {
        let params =
            json!({"workspaceId":self.workspace,"title":"a task","mustNotChange":"nothing"});
        self.send(method::TASK_CREATE, params)["task"].clone()
    }

    /// A task whose work is in a worktree of its own.
    pub(super) fn task_with_a_worktree(&mut self) -> Value {
        let made = self.task();
        let mut task: Task = serde_json::from_value(made.clone()).unwrap();
        let version = task.version;
        task.version += 1;
        task.worktree = Some(TaskWorktree {
            path: "/work/task".into(),
            branch: "task".into(),
        });
        self.seed(|change| change.replace_task(&task, version));
        made
    }

    pub(super) fn of_task(&mut self, task: &Value, more: Value) -> Value {
        let mut params = json!({"workspaceId":self.workspace,"taskId":task["taskId"]});
        for (key, value) in more.as_object().unwrap() {
            params[key] = value.clone();
        }
        params
    }

    /// The request comes from the agent of the rig's agent pane.
    pub(super) fn asked_by_the_agent(&mut self) {
        self.asker = test_panes::connect_as(&mut self.core, Role::Agent, None);
        self.core.clients.get_mut(&self.asker).unwrap().actor = Some(Actor {
            role: Role::Agent,
            client: "test".into(),
            device_id: None,
            pane_id: Some(AGENT.into()),
        });
    }

    /// The request comes from a paired device.
    pub(super) fn asked_by_a_device(&mut self) {
        self.pair();
        self.asker = test_panes::connect_as(&mut self.core, Role::HumanDevice, Some(DEVICE));
    }

    /// A device that is paired; its id.
    pub(super) fn pair(&mut self) -> &'static str {
        self.seed(|change| {
            change.open_pair_window(DEVICE, i64::MAX, 0)?;
            change.consume_pair_window_and_insert_device(
                DEVICE,
                DEVICE,
                &json!({"deviceId":DEVICE,"name":"Phone","fingerprint":"f","revoked":false,"addedAt":AT}),
                DEVICE.as_bytes(),
                DEVICE.as_bytes(),
            )
        });
        DEVICE
    }

    pub(super) fn agent(&mut self, change: impl FnOnce(&mut State)) {
        change(&mut self.core.agents.get_mut(AGENT).unwrap().state);
    }

    /// The agent has a process and a session with it.
    pub(super) fn adopted(&mut self) {
        let saved = &mut self.core.panes.get_mut(AGENT).unwrap().stored;
        saved.instance_id = Some("instance-1".into());
        saved.supervisor_id = Some("spawning".into());
        self.agent(|state| state.session_id = Some("session-1".into()));
    }

    /// The agent works on a message, which it was given.
    pub(super) fn working(&mut self) {
        self.agent(|state| {
            state
                .enqueue("go on".into(), PromptOrigin::Human, AT.into())
                .unwrap();
            state.take_next(1, 0, false).unwrap().unwrap();
        });
    }

    /// A question of the agent's process that waits for an answer: its id.
    pub(super) fn asked(&mut self, method: &str, params: Value) -> String {
        self.working();
        self.adopted();
        let now = self.core.now_ms();
        let mut request =
            effects::receive(AGENT, 1, 1, json!(1), method.into(), params.clone(), now);
        request.public = json!({"paneId":AGENT,"requestId":request.request_id,
            "options":params["options"]});
        let id = request.request_id.clone();
        let changes = Changes {
            received: vec![request],
            ..Changes::default()
        };
        let saved = self.core.panes[AGENT].stored.clone();
        let state = self.core.agent_state(AGENT).unwrap();
        self.core
            .commit_agent(saved, state, changes, None, json!({}))
            .unwrap();
        id
    }

    /// A task the agent has taken, and what a request of its executor names.
    pub(super) fn taken_task(&mut self) -> (Value, Value) {
        let task = self.task();
        let part = self.of_task(&task, json!({"text":"a part"}));
        let part = self.send(method::TASK_SUBITEM_ADD, part);
        let (workspace, id) = (self.workspace.clone(), text(&task["taskId"]));
        let preset = TaskExecutor {
            workspace_default: false,
            harness: Some("test".into()),
            model: None,
            effort: None,
            permission_mode: None,
        };
        let taker = TaskReservation {
            pane_id: AGENT,
            harness: "test",
            model: "",
            started_at: AT,
        };
        self.seed(|change| {
            let taken = change.reserve_task(&workspace, &id, &preset, &taker);
            taken.map(|_| ())
        });
        self.working();
        self.asked_by_the_agent();
        let executor = json!({"paneId":AGENT,"sessionGeneration":1,"attempt":1,
            "subitemId":part["subitem"]["subitemId"]});
        (task, executor)
    }

    /// The params `more` of a request of the executor of a task it has taken.
    pub(super) fn of_taken_task(&mut self, more: Value) -> Value {
        let (task, executor) = self.taken_task();
        let mut params = self.of_task(&task, more);
        for key in ["paneId", "sessionGeneration", "attempt"] {
            params[key] = executor[key].clone();
        }
        params
    }

    /// `text` in a new file `path` of the project.
    pub(super) fn write(&self, path: &str, text: &str) {
        let file = self.folder.join("project").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    /// The open file, whose last change an agent made and the person has not looked at.
    pub(super) fn reviewed(&mut self) -> Value {
        let file = self.file();
        let review = EditorAgentReview {
            file_id: text(&file["fileId"]),
            revision: text(&file["revision"]).parse().unwrap(),
            pane_id: AGENT.into(),
            author: serde_json::from_value(json!({"actor":{"role":"agent","client":"test",
                "paneId":AGENT},"name":"agent"}))
            .unwrap(),
            baseline_text: BEFORE.into(),
            updated_ms: 0,
        };
        self.seed(|change| change.save_editor_agent_review(&review));
        file
    }

    /// The params of accepting or rejecting the agent's change.
    pub(super) fn hunk(&mut self) -> Value {
        let file = self.reviewed();
        let diff = self.core.vcs.review(WRITTEN, BEFORE).unwrap();
        edit(&file, json!({"hunkId":diff.hunks[0].hunk_id}))
    }

    /// A version of `file` its history has: that version's id.
    pub(super) fn earlier_version(&mut self, file: &Value) -> Value {
        let id = text(&file["fileId"]);
        let stored = self.core.editor.stored(&id).unwrap().clone();
        let author = serde_json::from_value(json!({"actor":{"role":"human_local",
            "client":"test"},"name":"you"}))
        .unwrap();
        let version = stored_version(&stored, BEFORE.into(), author, AT.into());
        self.seed(|change| change.record_file_version(&version));
        json!(version.version.version_id)
    }

    /// Writes `change` to the store alone.
    pub(super) fn seed(
        &mut self,
        change: impl FnOnce(&Change<'_>) -> soyeht_store::database::Result<()>,
    ) {
        let seeded = self.core.store.mutate("test", "seed", "seed", |tx| {
            change(tx)?;
            Ok((json!({}), vec![]))
        });
        seeded.unwrap();
    }

    /// What a read that takes no key answers.
    pub(super) fn read(&mut self, method: &str, params: &Value) -> Value {
        match self.ask(method, params) {
            Ok(crate::dispatch::Outcome::Reply(value)) => value,
            Ok(_) => panic!("{method} did not reply with a value"),
            Err(error) => panic!("{method}: {error}"),
        }
    }

    /// An open document of `kind`: its file.
    pub(super) fn document(&mut self, path: &str, kind: &str, words: &str) -> Value {
        self.write(path, words);
        let params = json!({"workspaceId":self.workspace,"path":path,"kind":kind});
        self.send(method::WRITING_DOCUMENT_OPEN, params)["document"]["file"].clone()
    }

    pub(super) fn screenplay(&mut self) -> Value {
        self.document(
            "Writing/Screenplays/one.fountain",
            "screenplay",
            "INT. KITCHEN - DAY\n\nANA\nIs it late?\n",
        )
    }

    /// The screenplay with a second version of its last line: its file and that version's id.
    pub(super) fn second_version(&mut self) -> (Value, Value) {
        let file = self.screenplay();
        let params = edit(&file, json!({"lineId":LINE,"text":"Is it late already?"}));
        let person = self.asker.clone();
        self.asked_by_the_agent();
        let agent = std::mem::replace(&mut self.asker, person);
        let params = self.keyed(params);
        let Ok(crate::dispatch::Outcome::Reply(added)) =
            self.ask_as(&agent, method::WRITING_VARIANT_ADD, &params)
        else {
            panic!("the version was not added")
        };
        let version = added["variants"]["alternates"][1]["variantId"].clone();
        (file, version)
    }

    pub(super) fn web_pane(&mut self) -> String {
        let params = json!({"workspaceId":self.workspace,"mode":"web"});
        text(&self.send(method::PANE_CREATE, params)["paneId"])
    }

    /// The request comes from the application that shows the web panes.
    pub(super) fn asked_by_the_web_host(&mut self) {
        self.asker = test_panes::connect_as(&mut self.core, Role::HumanLocal, None);
        self.core.clients.get_mut(&self.asker).unwrap().web_host = true;
    }

    /// A picture sent ahead of the request that names it.
    pub(super) fn picture(&mut self) -> Value {
        let mut bytes = crate::png::header_of(64, 48);
        bytes.extend_from_slice(&[1; 16]);
        let id = "11111111-1111-4111-8111-111111111111";
        let client = self.core.clients.get_mut(&self.asker).unwrap();
        client
            .attachments
            .push(attachment_header(id).unwrap(), &bytes)
            .unwrap();
        json!({"attachmentId":id,"mimeType":"image/png","name":"face.png",
            "bytes":bytes.len().to_string()})
    }

    /// An avatar of the library: its id.
    pub(super) fn avatar(&mut self) -> Value {
        let picture = self.picture();
        let params = json!({"name":"Sabio","kind":"uploaded","picture":picture});
        self.send(method::AVATAR_CREATE, params)["avatar"]["avatarId"].clone()
    }

    /// The params that give the workspace an avatar.
    pub(super) fn assignment(&mut self) -> Value {
        let avatar = self.avatar();
        self.send(method::HARNESS_CUSTOM_CREATE, harness("mine"));
        json!({"workspaceId":self.workspace,"avatarId":avatar,"harness":"mine","baseRevision":"0"})
    }
}

/// What the project's file holds, and what it held before an agent wrote in it.
pub(super) const WRITTEN: &str = "first line\nsecond line\n";
const BEFORE: &str = "first line\n";

/// The line of the screenplay an agent writes versions of.
pub(super) const LINE: &str = "element-3";

pub(super) fn harness(name: &str) -> Value {
    let program = std::env::current_exe().unwrap();
    json!({"harness":{"id":"mine","name":name,"command":program.to_string_lossy(),"args":[],
        "version":"1"}})
}

/// An edit at the start of `file`.
pub(super) fn edit(file: &Value, more: Value) -> Value {
    let mut params = json!({"fileId":file["fileId"],"baseRevision":file["revision"]});
    for (key, value) in more.as_object().unwrap() {
        params[key] = value.clone();
    }
    params
}

pub(super) fn typed(file: &Value) -> Value {
    let at = json!({"line":0,"column":0});
    edit(
        file,
        json!({"author":{"actor":{"role":"human_local","client":"test"},"name":"you"},
        "edits":[{"range":{"start":at,"end":at},"text":"typed"}]}),
    )
}

/// A request about the second version of a line.
pub(super) fn of_the_second_version(rig: &mut Rig) -> Value {
    let (file, version) = rig.second_version();
    edit(&file, json!({"lineId":LINE,"variantId":version}))
}
