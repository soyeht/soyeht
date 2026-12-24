//! The folder a dispatched task works in, whatever spelling of it the worktree tool answers with.

use super::{attack_paths::agent_file_request, task_dispatch::wait_dispatched, *};

/// An agent's file is reached without following a link, so a pane whose folder is spelled through
/// one could read and write nothing. The worktree is also still the tool's own when it is removed.
#[cfg(unix)]
#[test]
fn an_agent_writes_in_the_worktree_of_its_task_however_the_tool_spells_it() {
    for spelling in ["linked", "dotted"] {
        let rig = Rig::new();
        rig.install_fake_harness("config");
        let repository = initialize_review_repository(&rig.path);
        fs::write(repository.join(".git/test-wt-spelling"), spelling).unwrap();
        let mut client = rig.client();
        let workspace = create_workspace(&mut client, "Spelled", &repository, "spelled");
        let created = client.call(
            "task.create",
            json!({
                "workspaceId":workspace,"title":"Spelled","mustNotChange":"Keep the folder",
                "executor":{"workspaceDefault":false,"harness":"test-agent","permission":"ask"},
                "createWorktree":true,"dispatch":true,"idempotencyKey":"spelled-task"
            }),
        );
        let task = &created["task"]["taskId"];
        let pane = created["paneId"].as_str().unwrap();
        let shown = wait_dispatched(&mut client, &workspace, task, pane);
        client.wait_state(pane, "idle");

        let folder = client.pane(pane)["cwd"].as_str().unwrap().to_owned();
        let note = format!("{folder}/note.txt");
        let reply = agent_file_request(&mut client, pane, "fs-write", &note);
        assert!(!reply.contains("\"error\""), "{spelling}: {reply}");
        let worktree = repository.join(".test-worktrees/task-ws-1");
        let written = fs::read_to_string(worktree.join("note.txt")).unwrap();
        assert_eq!(written, "attacker\n", "{spelling}");
        let canonical = soyeht_platform::fs::canonicalize(&worktree).unwrap();
        assert_eq!(folder, canonical.to_str().unwrap(), "{spelling}");
        assert_eq!(shown["task"]["worktree"]["path"], folder, "{spelling}");

        client.call(
            "pane.close",
            json!({"paneId":pane,"idempotencyKey":"spelled-close"}),
        );
        // The closed pane's process may still end: ask again while it is the reason.
        let mut asked = 0;
        let cleaned = eventually("the closed pane's process did not end", || {
            asked += 1;
            let key = format!("spelled-clean-{asked}");
            let cleaned = client.call(
                "task.worktree.clean",
                json!({"workspaceId":workspace,"taskId":task,"idempotencyKey":key}),
            );
            match cleaned["reason"].as_str() {
                Some(reason) if reason.contains("process") => Err(cleaned.to_string()),
                _ => Ok(cleaned),
            }
        });
        assert_eq!(cleaned["cleaned"], true, "{spelling}: {cleaned}");
        assert!(!worktree.exists(), "{spelling}");
    }
}
