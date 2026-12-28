//! The requests a failed commit is tried with, one for each method that changes something.

use super::{AGENT, Case, ChangesAFile, Commits, NotSent, OutOfSight, Refused, Taken, setup::*};
use crate::{
    agents::state::Phase,
    test_panes::{CLAUDE_MODES, agent_with_modes, connect_as, insert_agent_pane},
};
use serde_json::json;
use soyeht_protocol::{ErrorKind, PromptOrigin, Role, method};
use std::fs;

type Cases = &'static [(&'static str, Case)];

pub(super) fn all() -> impl Iterator<Item = &'static (&'static str, Case)> {
    [PANES, AGENTS, TASKS, FILES, WRITING, REST]
        .into_iter()
        .flatten()
}

const PANES: Cases = &[
    (
        method::WORKSPACE_CREATE,
        Commits(|rig| {
            let path = rig.folder.join("another");
            fs::create_dir(&path).unwrap();
            json!({"name":"another","path":path.to_string_lossy()})
        }),
    ),
    (
        method::WORKSPACE_RENAME,
        Commits(|rig| json!({"workspaceId":rig.workspace,"name":"renamed"})),
    ),
    (
        method::WORKSPACE_CLOSE,
        Commits(|rig| json!({"workspaceId":rig.workspace})),
    ),
    (
        method::WORKSPACE_FOCUS,
        Commits(|rig| {
            let path = rig.folder.join("another");
            fs::create_dir(&path).unwrap();
            rig.send(
                method::WORKSPACE_CREATE,
                json!({"name":"another","path":path.to_string_lossy()}),
            );
            json!({"workspaceId":rig.workspace})
        }),
    ),
    (
        method::PANE_CREATE,
        Commits(|rig| json!({"workspaceId":rig.workspace,"mode":"terminal"})),
    ),
    (
        method::PANE_CLOSE,
        Commits(|rig| json!({"paneId":rig.terminal})),
    ),
    (
        method::PANE_FOCUS,
        Commits(|rig| json!({"paneId":rig.terminal})),
    ),
    (
        method::PANE_RENAME,
        Commits(|rig| json!({"paneId":rig.terminal,"name":"renamed"})),
    ),
    (
        method::PANE_RESIZE,
        Commits(|rig| json!({"paneId":rig.terminal,"cols":101,"rows":41})),
    ),
    (
        method::PANE_RECORD_SET,
        Commits(|rig| json!({"paneId":rig.terminal,"on":false})),
    ),
    (
        method::PANE_ROLE_SET,
        Commits(|_| json!({"paneId":AGENT,"role":"chief"})),
    ),
    (
        method::PANE_INPUT,
        OutOfSight(
            "that these bytes were sent",
            |rig| json!({"paneId":rig.terminal,"bytes":"bHMK"}),
        ),
    ),
    (
        method::PANE_SIZE_CLAIM,
        Commits(|rig| {
            rig.asked_by_a_device();
            json!({"paneId":rig.terminal,"cols":50,"rows":20})
        }),
    ),
    (
        method::PANE_SIZE_RELEASE,
        Commits(|rig| {
            rig.asked_by_a_device();
            let params = rig.keyed(json!({"paneId":rig.terminal,"cols":50,"rows":20}));
            let device = rig.asker.clone();
            assert!(
                rig.ask_as(&device, method::PANE_SIZE_CLAIM, &params)
                    .is_ok()
            );
            json!({"paneId":rig.terminal})
        }),
    ),
    (
        method::WORKSPACE_LAYOUT_SET,
        Commits(|rig| {
            rig.send(method::PANE_CLOSE, json!({"paneId":AGENT}));
            let tree = json!({"paneId":rig.terminal,"kind":"terminal"});
            let layout = json!({"version":2,"mode":"custom","tree":tree});
            json!({"workspaceId":rig.workspace,"layout":layout})
        }),
    ),
    (
        method::PANE_EXPERIMENT_SET,
        Commits(|rig| json!({"paneId":rig.terminal,"on":true})),
    ),
    (
        method::PANE_EXPERIMENT_DELETE,
        ChangesAFile(&[], Taken, |rig| json!({"paneId":rig.terminal})),
    ),
    (
        method::PANE_EXPERIMENT_EXPORT,
        ChangesAFile(
            &[],
            Taken,
            |rig| json!({"paneIds":[rig.terminal],"fromMs":"0","toMs":"1"}),
        ),
    ),
    (
        method::PANE_EXPERIMENT_HOOK,
        NotSent("it needs the hook of a harness that runs; it stores its answer alone"),
    ),
    (method::PANE_VIEW_ANSWER, NotSent(OF_A_RENDERED_VIEW)),
    (method::PANE_VIEW_SAY, NotSent(OF_A_RENDERED_VIEW)),
    (method::PANE_MESSAGE_PASTE, NotSent(OF_A_RENDERED_VIEW)),
    (
        method::PANE_MESSAGE_DISMISS,
        Commits(|rig| {
            let message = soyeht_store::terminal_messages::NewTerminalMessage {
                id: "msg-1".into(),
                message_id: "F8C1".into(),
                recipient: soyeht_protocol::AgentMessageSource {
                    pane_id: rig.terminal.clone(),
                    name: "shell".into(),
                    harness: "Test".into(),
                    kind: Some(soyeht_protocol::AgentMessageKind::Terminal),
                    workspace_name: None,
                },
                source: None,
                idempotency_key: None,
                text: "hello".into(),
                accepted_ms: 1,
                delivery: soyeht_protocol::AgentMessageDelivery::Held,
            };
            rig.seed(|change| soyeht_store::terminal_messages::accept_in(change, &message, None));
            let terminal = rig.terminal.clone();
            crate::rendered_view::inbox::message_accepted(&mut rig.core, &terminal);
            json!({"paneId": rig.terminal, "messageId": "m:F8C1"})
        }),
    ),
];

const AGENTS: Cases = &[
    (
        method::PANE_PROMPT,
        Commits(|_| json!({"paneId":AGENT,"text":"hello"})),
    ),
    (
        method::PANE_DRAFT,
        Commits(|_| json!({"paneId":AGENT,"active":true})),
    ),
    (
        method::PANE_CANCEL,
        Commits(|rig| {
            rig.working();
            rig.adopted();
            json!({"paneId":AGENT})
        }),
    ),
    (
        method::PANE_QUEUE_RESUME,
        Commits(|rig| {
            rig.agent(|state| state.queue_paused = true);
            json!({"paneId":AGENT})
        }),
    ),
    (
        method::HARNESS_CUSTOM_CREATE,
        ChangesAFile(&[method::HARNESS_CUSTOM_LIST], Taken, |_| harness("mine")),
    ),
    (
        method::HARNESS_CUSTOM_UPDATE,
        ChangesAFile(&[method::HARNESS_CUSTOM_LIST], Taken, |rig| {
            rig.send(method::HARNESS_CUSTOM_CREATE, harness("mine"));
            harness("renamed")
        }),
    ),
    (
        method::HARNESS_CUSTOM_REMOVE,
        ChangesAFile(&[method::HARNESS_CUSTOM_LIST], Taken, |rig| {
            rig.send(method::HARNESS_CUSTOM_CREATE, harness("mine"));
            json!({"harnessId":"mine"})
        }),
    ),
    (
        method::SKILLS_CREATE,
        ChangesAFile(
            &[method::SKILLS_LIST],
            Refused(ErrorKind::InvalidParams),
            |_| json!({"name":"review","description":"Reviews."}),
        ),
    ),
    (
        method::SKILLS_DELETE,
        ChangesAFile(
            &[method::SKILLS_LIST],
            Refused(ErrorKind::NotFound),
            |rig| {
                rig.send(
                    method::SKILLS_CREATE,
                    json!({"name":"review","description":"Reviews."}),
                );
                json!({"name":"review"})
            },
        ),
    ),
    (
        method::PANE_SESSION_RESET,
        Commits(|rig| {
            let assignment = rig.assignment();
            let pane = rig.send(method::AVATAR_ASSIGN, assignment)["paneId"].clone();
            let id = pane.as_str().unwrap();
            let state = &mut rig.core.agents.get_mut(id).unwrap().state;
            state.phase = Phase::Ready;
            state.has_finished_turn = true;
            json!({"paneId":pane})
        }),
    ),
    (
        method::PANE_QUEUE_REMOVE,
        Commits(|rig| {
            rig.working();
            rig.agent(|state| {
                state
                    .enqueue(
                        "later".into(),
                        PromptOrigin::Human,
                        "2026-01-01T00:00:00Z".into(),
                    )
                    .unwrap();
            });
            let waiting = rig.core.agents.get_mut(AGENT).unwrap().state.queue[0]
                .prompt_id
                .clone();
            json!({"paneId":AGENT,"promptId":waiting})
        }),
    ),
    (
        method::PANE_CONFIG_SET,
        Commits(|rig| {
            rig.agent(|state| {
                *state = agent_with_modes("test", "default", &CLAUDE_MODES);
            });
            rig.adopted();
            json!({"paneId":AGENT,"configId":"mode","value":"plan"})
        }),
    ),
    (
        method::PANE_PERMISSION_ANSWER,
        Commits(|rig| {
            let request = rig.asked(
                "session/request_permission",
                json!({"options":[{"optionId":"yes","name":"Yes","kind":"allow_once"}]}),
            );
            json!({"paneId":AGENT,"requestId":request,"optionId":"yes"})
        }),
    ),
    (
        method::PANE_ELICITATION_ANSWER,
        Commits(|rig| {
            let request = rig.asked("elicitation/create", json!({"message":"Which?"}));
            json!({"paneId":AGENT,"requestId":request,"cancel":true})
        }),
    ),
    (
        method::PANE_HARNESS_SWITCH,
        Commits(|rig| {
            rig.send(method::HARNESS_CUSTOM_CREATE, harness("mine"));
            json!({"paneId":AGENT,"harness":"mine"})
        }),
    ),
    (method::PANE_AUTH_START, NotSent(OF_A_SIGN_IN)),
    (method::PANE_AUTH_CANCEL, NotSent(OF_A_SIGN_IN)),
    (method::PANE_AUTH_LOGOUT, NotSent(OF_A_SIGN_IN)),
    (
        method::AGENT_MESSAGE,
        Commits(|rig| {
            let project = rig.folder.join("project");
            let workspace = rig.workspace.clone();
            insert_agent_pane(&mut rig.core, &project, "other", &workspace);
            rig.asked_by_the_agent();
            json!({"targetPaneId":"other","text":"hello"})
        }),
    ),
    (
        method::AGENT_REPORT_PROBLEM,
        Commits(|rig| {
            rig.asked_by_the_agent();
            json!({"kind":"other","text":"it broke"})
        }),
    ),
    (
        method::AGENT_PANE_OPEN,
        Commits(|rig| {
            rig.send(
                method::PANE_ROLE_SET,
                json!({"paneId":AGENT,"role":"chief"}),
            );
            rig.asked_by_the_agent();
            rig.core
                .clients
                .get_mut(&rig.asker)
                .unwrap()
                .actor
                .as_mut()
                .unwrap()
                .role = Role::Chief;
            json!({"mode":"terminal"})
        }),
    ),
    (
        method::SKILLS_UPDATE,
        ChangesAFile(
            &[method::SKILLS_LIST],
            Refused(ErrorKind::StaleVersion),
            |rig| {
                rig.send(
                    method::SKILLS_CREATE,
                    json!({"name":"review","description":"Reviews."}),
                );
                let read = rig.read(method::SKILLS_READ, &json!({"name":"review"}));
                json!({"name":"review","content":format!("{}\nMore.\n", read["content"].as_str().unwrap()),
            "baseRevision":read["skill"]["revision"]})
            },
        ),
    ),
];

const TASKS: Cases = &[
    (
        method::TASK_CREATE,
        Commits(
            |rig| json!({"workspaceId":rig.workspace,"title":"a task","mustNotChange":"nothing"}),
        ),
    ),
    (
        method::TASK_UPDATE,
        Commits(|rig| {
            let task = rig.task();
            rig.of_task(&task, json!({"version":task["version"],"title":"renamed"}))
        }),
    ),
    (
        method::TASK_COMMENT,
        Commits(|rig| {
            let task = rig.task();
            rig.of_task(&task, json!({"text":"a comment"}))
        }),
    ),
    (
        method::TASK_SUBITEM_ADD,
        Commits(|rig| {
            let task = rig.task();
            rig.of_task(&task, json!({"text":"a part"}))
        }),
    ),
    (
        method::TASK_MOVE,
        Commits(|rig| {
            let task = rig.task();
            rig.of_task(&task, json!({"state":"cancelled","reason":"not now"}))
        }),
    ),
    (
        method::TASK_SUBITEM_DONE,
        Commits(|rig| {
            let (task, executor) = rig.taken_task();
            rig.of_task(&task, executor)
        }),
    ),
    (
        method::TASK_BLOCK,
        Commits(|rig| {
            rig.of_taken_task(json!({"kind":"missing_information","reason":"a question"}))
        }),
    ),
    (
        method::TASK_UNBLOCK,
        Commits(|rig| {
            let params =
                rig.of_taken_task(json!({"kind":"missing_information","reason":"a question"}));
            let params = rig.keyed(params);
            let agent = rig.asker.clone();
            assert!(rig.ask_as(&agent, method::TASK_BLOCK, &params).is_ok());
            rig.asker = rig.person.clone();
            json!({"workspaceId":rig.workspace,"taskId":params["taskId"]})
        }),
    ),
    (
        method::TASK_RELEASE,
        Commits(|rig| rig.of_taken_task(json!({"reason":"not mine"}))),
    ),
    (
        method::TASK_NEXT,
        Commits(|rig| {
            rig.task();
            rig.working();
            rig.asked_by_the_agent();
            json!({"workspaceId":rig.workspace,"paneId":AGENT,"sessionGeneration":1})
        }),
    ),
    (
        method::TASK_DISPATCH,
        Commits(|rig| {
            rig.send(method::HARNESS_CUSTOM_CREATE, harness("mine"));
            let task = rig.task();
            rig.of_task(
                &task,
                json!({"preset":{"workspaceDefault":false,"harness":"mine"}}),
            )
        }),
    ),
    (
        method::TASK_REQUEST_REVIEW,
        NotSent(
            "it needs a repository with a revision to review; `task.release` is the same end of an attempt",
        ),
    ),
    (
        method::TASK_COMPLETE,
        NotSent("it needs a review under way; `task.release` is the same end of an attempt"),
    ),
    (
        method::TASK_WORKTREE_CLEAN,
        // A second try finds the branch without its worktree, which is what it asks for.
        ChangesAFile(&[], Taken, |rig| {
            let task = rig.task_with_a_worktree();
            rig.of_task(&task, json!({}))
        }),
    ),
    (
        method::LOOP_SET,
        Commits(
            |_| json!({"paneId":AGENT,"prompt":"go on","interval":60,"maxRounds":3,"stopWhen":"round_limit","enabled":true}),
        ),
    ),
];

const FILES: Cases = &[
    (
        method::FILE_OPEN,
        Commits(|rig| json!({"workspaceId":rig.workspace,"path":"notes.txt"})),
    ),
    (method::FILE_WRITE, Commits(|rig| typed(&rig.file()))),
    (
        method::FILE_UNDO,
        Commits(|rig| {
            let file = rig.file();
            let written = rig.send(method::FILE_WRITE, typed(&file));
            edit(&written["file"], json!({}))
        }),
    ),
    (
        method::PROJECT_ENTRY_CREATE,
        ChangesAFile(
            &[],
            Refused(ErrorKind::InvalidParams),
            |rig| json!({"workspaceId":rig.workspace,"path":"made.txt","kind":"file"}),
        ),
    ),
    (
        method::PROJECT_ENTRY_RENAME,
        Commits(|rig| {
            rig.file();
            json!({"workspaceId":rig.workspace,"from":"notes.txt","to":"renamed.txt"})
        }),
    ),
    (
        method::PROJECT_ENTRY_DELETE,
        ChangesAFile(
            &[],
            Refused(ErrorKind::NotFound),
            |rig| json!({"workspaceId":rig.workspace,"path":"notes.txt","permanent":true}),
        ),
    ),
    (
        method::FILE_REDO,
        Commits(|rig| {
            let file = rig.file();
            let written = rig.send(method::FILE_WRITE, typed(&file));
            let undone = rig.send(method::FILE_UNDO, edit(&written["file"], json!({})));
            edit(&undone["file"], json!({}))
        }),
    ),
    (
        method::FILE_WATCH,
        Commits(|rig| {
            let file = rig.file();
            json!({"fileId":file["fileId"],"watch":false})
        }),
    ),
    (
        method::FILE_REVERT,
        Commits(|rig| {
            let file = rig.file();
            let version = rig.earlier_version(&file);
            edit(&file, json!({"versionId":version}))
        }),
    ),
    (
        method::FILE_REPLACE,
        Commits(|rig| {
            let file = rig.file();
            edit(
                &file,
                json!({"query":{"text":"line","caseSensitive":true,"wholeWord":false,"regex":false},"replacement":"row"}),
            )
        }),
    ),
    (
        method::FILE_SEARCH,
        OutOfSight(
            "its answer alone",
            |rig| json!({"workspaceId":rig.workspace,"query":"line","caseSensitive":true,"limit":10}),
        ),
    ),
    (
        method::FILE_FORMAT,
        NotSent("it needs a language server; the edit is committed as that of `file.write`"),
    ),
    (
        method::EDITOR_TABS_MOVE,
        Commits(|rig| {
            rig.write("other.txt", "other\n");
            rig.file();
            let params = json!({"workspaceId":rig.workspace,"path":"other.txt"});
            let other = rig.send(method::FILE_OPEN, params);
            json!({"workspaceId":rig.workspace,"paneId":other["pane"]["paneId"],"index":0})
        }),
    ),
    (
        method::EDITOR_REVIEW_ACCEPT,
        OutOfSight(
            "which changes of an agent the person has looked at",
            |rig| rig.hunk(),
        ),
    ),
    (method::EDITOR_REVIEW_REJECT, Commits(|rig| rig.hunk())),
    (
        method::EDITOR_REVIEW_COMMENT,
        Commits(|rig| {
            let file = rig.reviewed();
            let (start, end) = (json!({"line":0,"column":0}), json!({"line":0,"column":5}));
            json!({"fileId":file["fileId"],"range":{"start":start,"end":end},"body":"a remark"})
        }),
    ),
    (
        method::PROJECT_FOLDER_CREATE,
        // The folder is made before the commit, and removed again when that fails.
        OutOfSight("its answer alone", |_| json!({"name":"A project"})),
    ),
    (
        method::PROJECT_TRUST_SET,
        Commits(|rig| json!({"workspaceId":rig.workspace,"trust":"trusted"})),
    ),
];

const WRITING: Cases = &[
    (
        method::WRITING_DOCUMENT_CREATE,
        Commits(|rig| json!({"workspaceId":rig.workspace,"section":"texts","title":"A draft"})),
    ),
    (
        method::WRITING_DOCUMENT_OPEN,
        Commits(|rig| {
            rig.write("Writing/Texts/a.md", "A text.\n");
            json!({"workspaceId":rig.workspace,"path":"Writing/Texts/a.md","kind":"text"})
        }),
    ),
    (
        method::WRITING_FORMAT,
        Commits(|rig| {
            let file = rig.document("Writing/Texts/a.md", "text", "A text.\n");
            let (start, end) = (json!({"line":0,"column":0}), json!({"line":0,"column":1}));
            edit(
                &file,
                json!({"range":{"start":start,"end":end},"kind":"bold"}),
            )
        }),
    ),
    (
        method::WRITING_PREFERENCES_SET,
        Commits(|rig| {
            let file = rig.document("Writing/Texts/a.md", "text", "A text.\n");
            edit(&file, json!({"focusMode":true}))
        }),
    ),
    (
        method::WRITING_VARIANT_REQUEST,
        Commits(|rig| {
            let file = rig.screenplay();
            edit(&file, json!({"lineId":LINE,"agentPaneId":AGENT}))
        }),
    ),
    (
        method::WRITING_VARIANT_ADD,
        Commits(|rig| {
            let file = rig.screenplay();
            rig.asked_by_the_agent();
            edit(&file, json!({"lineId":LINE,"text":"Late?"}))
        }),
    ),
    (
        method::WRITING_VARIANT_SELECT,
        Commits(of_the_second_version),
    ),
    (
        method::WRITING_VARIANT_REMOVE,
        Commits(of_the_second_version),
    ),
    (
        method::WRITING_BEAT_PUT,
        Commits(|rig| {
            let file = rig.screenplay();
            edit(
                &file,
                json!({"title":"A beat","body":"","category":"story","order":0}),
            )
        }),
    ),
    (
        method::WRITING_BEAT_DELETE,
        Commits(|rig| {
            let file = rig.screenplay();
            let beat = rig.send(
                method::WRITING_BEAT_PUT,
                edit(
                    &file,
                    json!({"title":"A beat","body":"","category":"story","order":0}),
                ),
            );
            edit(&file, json!({"beatId":beat["beat"]["beatId"]}))
        }),
    ),
];

const REST: Cases = &[
    (
        method::SETTINGS_SET,
        Commits(|_| json!({"key":"power.keepAwake","value":true})),
    ),
    (
        method::DEVICE_PAIR_START,
        OutOfSight("the code a device may pair with", |_| json!({})),
    ),
    (method::DEVICE_PAIR_DECIDE, NotSent(OF_A_PAIRING)),
    (method::PAIR_BEGIN, NotSent(OF_A_PAIRING)),
    (method::PAIR_PROVE, NotSent(OF_A_PAIRING)),
    (
        method::DEVICE_REVOKE,
        Commits(|rig| {
            let device = rig.pair();
            json!({"deviceId":device})
        }),
    ),
    (
        method::DEVICE_NOTICE_DISMISS,
        Commits(|rig| {
            rig.pair();
            json!({"through":"2026-01-01T00:00:00Z"})
        }),
    ),
    (
        method::PUSH_REGISTER,
        NotSent(
            "it needs the credentials that send alerts; `push.unregister` is the same commit and keeps nothing in memory",
        ),
    ),
    (
        method::PUSH_UNREGISTER,
        OutOfSight("the token alerts are sent to", |rig| {
            rig.asked_by_a_device();
            json!({})
        }),
    ),
    (
        method::USAGE_REFRESH,
        Commits(|rig| {
            rig.core.usage = crate::usage::tests::two_readings();
            json!({"provider":"codex"})
        }),
    ),
    (
        method::WEB_OPEN,
        Commits(|rig| json!({"workspaceId":rig.workspace,"url":"https://example.test/"})),
    ),
    (
        method::WEB_CLOSE,
        Commits(|rig| {
            let pane = rig.web_pane();
            json!({"paneId":pane})
        }),
    ),
    (
        method::WEB_HOST_NAVIGATED,
        Commits(|rig| {
            let pane = rig.web_pane();
            rig.asked_by_the_web_host();
            json!({"paneId":pane,"navigationGeneration":"2","url":"https://example.test/","title":"Page"})
        }),
    ),
    (
        method::WEB_HOST_CONSOLE_COUNTS,
        NotSent("it stores nothing: the clients are told the counts of the page they show"),
    ),
    (method::WEB_NAVIGATE, NotSent(OF_THE_WEB_HOST)),
    (method::WEB_CLICK, NotSent(OF_THE_WEB_HOST)),
    (method::WEB_TYPE, NotSent(OF_THE_WEB_HOST)),
    (method::WEB_PRESS, NotSent(OF_THE_WEB_HOST)),
    (method::WEB_HOVER, NotSent(OF_THE_WEB_HOST)),
    (method::WEB_SELECT, NotSent(OF_THE_WEB_HOST)),
    (method::WEB_SCROLL, NotSent(OF_THE_WEB_HOST)),
    (method::WEB_EVALUATE, NotSent(OF_THE_WEB_HOST)),
    (method::WEB_RESIZE, NotSent(OF_THE_WEB_HOST)),
    (
        method::AVATAR_CREATE,
        ChangesAFile(&[], Refused(ErrorKind::InvalidParams), |rig| {
            // The frames of the picture come before the request, on its connection alone, and the
            // first try uses them up. The folder it made is removed again.
            rig.asker = connect_as(&mut rig.core, Role::HumanLocal, None);
            let picture = rig.picture();
            json!({"name":"Sabio","kind":"uploaded","picture":picture})
        }),
    ),
    (
        method::AVATAR_RENAME,
        Commits(|rig| {
            let avatar = rig.avatar();
            json!({"avatarId":avatar,"name":"renamed"})
        }),
    ),
    (
        method::AVATAR_DELETE,
        Commits(|rig| {
            let avatar = rig.avatar();
            json!({"avatarId":avatar})
        }),
    ),
    (method::AVATAR_ASSIGN, Commits(|rig| rig.assignment())),
    (
        method::AVATAR_BUILD,
        Commits(|rig| {
            let avatar = rig.avatar();
            json!({"avatarId":avatar,"framesFolder":rig.folder.to_string_lossy()})
        }),
    ),
    (
        method::AVATAR_FRAMES_GENERATE,
        Commits(|rig| {
            let avatar = rig.avatar();
            json!({"avatarId":avatar,"providerId":"test"})
        }),
    ),
    (method::MOVE_PREPARE, NotSent(OF_A_MOVE)),
    (method::MOVE_RECEIVE, NotSent(OF_A_MOVE)),
    (method::MOVE_PART_PUT, NotSent(OF_A_MOVE)),
    (method::MOVE_MATERIALIZE, NotSent(OF_A_MOVE)),
    (method::MOVE_COMMIT, NotSent(OF_A_MOVE)),
    (method::MOVE_START, NotSent(OF_A_MOVE)),
    (method::MOVE_CANCEL, NotSent(OF_A_MOVE)),
    (method::MOVE_PUSH, NotSent(OF_A_MOVE)),
    (method::MOVE_WORKTREE_CLEAN, NotSent(OF_A_MOVE)),
];

// Why a request is not sent here.
const OF_THE_WEB_HOST: &str = "it stores the answer of the application that shows the page, when \
     that comes: see a_web_answer_whose_commit_fails_is_a_refusal";
const OF_A_RENDERED_VIEW: &str = "it needs a harness on the screen; it is typed into the terminal \
     as the bytes of pane.input are";
const OF_A_SIGN_IN: &str = "it needs an agent program that offers a sign-in";
const OF_A_MOVE: &str = "it needs a second engine and a repository; the state of a move is in the \
     store alone, and its pane changes as with pane.prompt";
const OF_A_PAIRING: &str = "it needs the keys of a device; what memory keeps of the pairing (the \
     connection it came on, the code to type) is changed after the commit, except the count of \
     wrong codes, which has none";
