use serde_json::{Value, json};
use soyeht_cli::{Client, Error, Result};
use soyeht_protocol::*;
use std::{
    io::{self, Read},
    path::PathBuf,
};
use uuid::Uuid;

use crate::{
    args::{Flags, invalid, rpc},
    device_commands, editor_commands,
    session_hook::session_hook,
    task_commands,
};

pub const USAGE: &str = "soyeht [--profile dev|prod] [--data-dir PATH] [--bound] COMMAND | soyeht --version | soyeht --help\n\
status | version\n\
pane create --shell [--harness HARNESS]|--agent HARNESS|--editor FILE [--cwd PATH] [--model MODEL] [--effort EFFORT] [--permission-mode MODE]\n\
pane list | pane close ID | pane prompt ID TEXT | pane cancel ID\n\
pane permission ID allow|deny [--request REQUEST_ID]\n\
pane config ID KEY VALUE | pane mode ID MODE | pane auth ID METHOD\n\
pane auth-cancel ID | pane logout ID\n\
pane transcript ID [--before CURSOR] [--limit COUNT]\n\
pane queue ID [--cursor CURSOR] | pane queue-resume ID | pane queue-remove ID PROMPT_ID\n\
harness list [--cursor CURSOR] | model list HARNESS [--pane ID] [--cursor CURSOR]\n\
device list | device revoke ID [--close-panes]\n\
service install [--component engine|ptyd] [--programs DIR] | service uninstall|start|stop [--component engine|ptyd] | service status [--component engine|ptyd] [--programs DIR]\n\
uninstall [--delete-data [--yes]] [--remove-app] [--detach --after PID] | diagnostics [--lines COUNT] | connect [--start]\n\
crash-reports status | crash-reports acknowledge [NAME...] | crash-reports import FILE\n\
service render --system macos|linux|windows --name NAME [--description TEXT] [--log PATH] [--after NAME] [--user ID] [--env KEY=VALUE]... -- PROGRAM [ARGUMENT]...\n\
task create WORKSPACE TITLE --must-not-change TEXT [OPTIONS]\n\
task next WORKSPACE PANE GENERATION | task list WORKSPACE [OPTIONS] | task show WORKSPACE TASK\n\
task dispatch WORKSPACE TASK [OPTIONS] | task update WORKSPACE TASK VERSION [OPTIONS]\n\
task comment WORKSPACE TASK TEXT | task subitem add WORKSPACE TASK TEXT [OPTIONS]\n\
task subitem done WORKSPACE TASK SUBITEM | task block WORKSPACE TASK KIND REASON [OPTIONS]\n\
task release WORKSPACE TASK [OPTIONS] | task request-review WORKSPACE TASK [OPTIONS]\n\
task complete WORKSPACE TASK SUMMARY [OPTIONS] | task move WORKSPACE TASK STATE REASON\n\
task unblock WORKSPACE TASK [OPTIONS] | task worktree-clean WORKSPACE TASK\n\
loop set PANE PROMPT INTERVAL_SECONDS MAX_ROUNDS STOP_WHEN ENABLED\n\
message TARGET TEXT [--reply-to MESSAGE_ID] | message m:ID TEXT | message status ID\n\
file open WORKSPACE PATH [OPTIONS] | file read FILE [OPTIONS] | file write FILE REVISION START_LINE START_COLUMN END_LINE END_COLUMN TEXT\n\
file history FILE [OPTIONS] | file revert FILE VERSION REVISION | file search WORKSPACE QUERY [OPTIONS]\n\
file symbols FILE REVISION | file diff FILE REVISION | usage list | usage refresh [PROVIDER]\n\
avatar providers | avatar frames | avatar key set PROVIDER | avatar key clear PROVIDER\n\
avatar frame --provider ID --frame FRAME --source PNG --out PNG [--endpoint URL] [--model NAME] [--seed N] [--extra TEXT] [--timeout SECONDS]\n\
avatar check --frame FRAME --source PNG --image PNG [--region X,Y,WIDTH,HEIGHT]\n\
avatar models status | avatar models install [--progress-file FILE]\n\
avatar build --source PNG --frames DIR --out DIR [--progress true]\n\
Task create options: --description, --how-to-verify, --harness, --model, --effort,\n\
  --priority, --create-worktree true|false, --permission-mode, --dependencies WS-1,WS-2.\n\
Task update uses the same editable text, priority and dependency options.\n\
Task complete accepts --contract-changes JSON and --out-of-scope-edits JSON arrays.\n\
Executor commands accept --pane ID --generation N --attempt N together.\n\
Use --bound to read SOYEHT_MCP_BINDING from the pane environment for agent-only calls.\n\
message names a pane by its name or its id and reads SOYEHT_PANE_BINDING, which a Soyeht terminal pane has.\n\
Mutating commands accept --idempotency-key KEY as the final option for safe retries.";

/// Whether `id` is written as the engine writes the id of a message, after its `m:`.
fn is_message_id(id: &str) -> bool {
    matches!(id.len(), 4 | 5) && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// `message TARGET TEXT`: TARGET is a pane id or a pane's name, which the engine resolves in every
/// workspace. `--reply-to` is the `m:ID` of the message being answered, which tells the engine
/// which of two panes of one name to answer. A TARGET that is an `m:ID` answers that message with all
/// the words after it: an old PowerShell splits a quoted text at the double quotes inside it.
fn message_params(target: &str, text: &str, rest: &[&str], key: &str) -> Result<Value> {
    if target.strip_prefix("m:").is_some_and(is_message_id) {
        let text = [&[text], rest].concat().join(" ");
        Ok(json!({"text":text,"idempotencyKey":key,"inReplyTo":target}))
    } else {
        let flags = Flags::parse(rest, &["--reply-to"])?;
        let mut params = json!({"text":text,"idempotencyKey":key});
        if Uuid::parse_str(target).is_ok() {
            params["targetPaneId"] = json!(target);
        } else {
            params["targetName"] = json!(target);
        }
        if let Some(id) = flags.get("--reply-to") {
            params["inReplyTo"] = json!(id);
        }
        Ok(params)
    }
}

fn message(
    client: &mut Client,
    target: &str,
    text: &str,
    rest: &[&str],
    key: &str,
) -> Result<Value> {
    let params = message_params(target, text, rest, key)?;
    // The engine refuses a binding of a process the pane no longer runs at the request, too.
    rpc::<AgentMessageResult>(client, method::AGENT_MESSAGE, params)
        .map_err(Error::for_pane_binding)
}

fn options(rest: &[&str], allowed: &[(&str, &str)]) -> Result<Value> {
    let mut value = json!({});
    let mut args = rest.iter();
    while let Some(flag) = args.next() {
        let key = allowed
            .iter()
            .find(|(name, _)| name == flag)
            .map(|(_, key)| *key)
            .ok_or_else(|| invalid(format!("Unknown option: {flag}")))?;
        if value.get(key).is_some() {
            return Err(invalid(format!("Repeated option: {flag}")));
        }
        let text = args
            .next()
            .ok_or_else(|| invalid(format!("Missing value for {flag}")))?;
        value[key] = if key == "limit" {
            json!(
                text.parse::<u32>()
                    .map_err(|_| invalid("Limit must be an integer"))?
            )
        } else {
            json!(text)
        };
    }
    Ok(value)
}

/// Whether `execute` has a command of this name: a word it does not know is told before the engine
/// is looked for.
pub fn is_command(name: &str) -> bool {
    matches!(
        name,
        "status"
            | "__experiment-hook"
            | "__session-hook"
            | "pane"
            | "harness"
            | "model"
            | "device"
            | "file"
            | "usage"
            | "task"
            | "loop"
            | "message"
    )
}

pub fn execute(client: &mut Client, args: &[String]) -> Result<Value> {
    let mut args: Vec<_> = args.iter().map(String::as_str).collect();
    let mut key = Uuid::new_v4().to_string();
    // Read the optional suffix without treating prompt text or a value as a flag.
    if args.len() >= 2 && args[args.len() - 2] == "--idempotency-key" {
        key = args
            .last()
            .ok_or_else(|| invalid("Missing idempotency key"))?
            .to_string();
        args.truncate(args.len() - 2);
    }
    match args.as_slice() {
        ["status"] => rpc::<EngineStatusResult>(client, method::ENGINE_STATUS, json!({})),
        ["__experiment-hook", capability] => experiment_hook(client, capability),
        ["__session-hook", harness] => session_hook(client, harness, None),
        ["__session-hook", harness, payload] => session_hook(client, harness, Some(payload)),
        ["pane", "list"] => Ok(json!({"items":client.snapshot()?.take(&SnapshotSection::Panes)})),
        ["pane", "create", rest @ ..] => create(client, rest, &key),
        ["pane", "close", id] => rpc::<PaneCloseResult>(
            client,
            method::PANE_CLOSE,
            json!({"paneId":id,"idempotencyKey":key}),
        ),
        ["pane", "prompt", id, text] => rpc::<PanePromptResult>(
            client,
            method::PANE_PROMPT,
            json!({"paneId":id,"text":text,"idempotencyKey":key}),
        ),
        ["pane", "cancel", id] => rpc::<PaneCancelResult>(
            client,
            method::PANE_CANCEL,
            json!({"paneId":id,"idempotencyKey":key}),
        ),
        ["pane", "permission", id, choice, rest @ ..] if matches!(*choice, "allow" | "deny") => {
            permission(client, id, choice, rest, &key)
        }
        ["pane", "config", id, config, value] => set_config(client, id, config, value, &key),
        ["pane", "mode", id, mode] => set_mode(client, id, mode, &key),
        ["pane", "auth", id, method] => rpc::<PaneAuthStartResult>(
            client,
            method::PANE_AUTH_START,
            json!({"paneId":id,"authMethodId":method,"idempotencyKey":key}),
        ),
        ["pane", "auth-cancel", id] => rpc::<PaneAuthCancelResult>(
            client,
            method::PANE_AUTH_CANCEL,
            json!({"paneId":id,"idempotencyKey":key}),
        ),
        ["pane", "logout", id] => rpc::<PaneAuthLogoutResult>(
            client,
            method::PANE_AUTH_LOGOUT,
            json!({"paneId":id,"idempotencyKey":key}),
        ),
        ["pane", "transcript", id, rest @ ..] => {
            let mut params = options(rest, &[("--before", "before"), ("--limit", "limit")])?;
            params["paneId"] = json!(id);
            rpc::<PaneTranscriptResult>(client, method::PANE_TRANSCRIPT, params)
        }
        ["pane", "queue", id, rest @ ..] => {
            let mut params = options(rest, &[("--cursor", "cursor"), ("--limit", "limit")])?;
            params["paneId"] = json!(id);
            rpc::<PaneQueueListResult>(client, method::PANE_QUEUE_LIST, params)
        }
        ["pane", "queue-resume", id] => rpc::<PaneQueueResumeResult>(
            client,
            method::PANE_QUEUE_RESUME,
            json!({"paneId":id,"idempotencyKey":key}),
        ),
        ["pane", "queue-remove", id, prompt] => rpc::<PaneQueueRemoveResult>(
            client,
            method::PANE_QUEUE_REMOVE,
            json!({"paneId":id,"promptId":prompt,"idempotencyKey":key}),
        ),
        ["harness", "list", rest @ ..] => rpc::<HarnessListResult>(
            client,
            method::HARNESS_LIST,
            options(rest, &[("--cursor", "cursor"), ("--limit", "limit")])?,
        ),
        ["model", "list", harness, rest @ ..] => {
            let mut params = options(
                rest,
                &[
                    ("--pane", "paneId"),
                    ("--cursor", "cursor"),
                    ("--limit", "limit"),
                ],
            )?;
            params["harness"] = json!(harness);
            rpc::<ModelListResult>(client, method::MODEL_LIST, params)
        }
        ["device", "list"] => rpc::<DeviceListResult>(client, method::DEVICE_LIST, json!({})),
        ["device", "revoke", id, rest @ ..] => device_commands::revoke(client, id, rest, &key),
        ["file", rest @ ..] => editor_commands::execute_file(client, rest, &key),
        ["usage", rest @ ..] => editor_commands::execute_usage(client, rest, &key),
        ["task", rest @ ..] => task_commands::execute_task(client, rest, &key),
        ["loop", rest @ ..] => task_commands::execute_loop(client, rest, &key),
        ["message", "status", id] => rpc::<AgentMessageStatusResult>(
            client,
            method::AGENT_MESSAGE_STATUS,
            json!({"messageId": id}),
        )
        .map_err(Error::for_pane_binding),
        ["message", target, text, rest @ ..] => message(client, target, text, rest, &key),
        _ => Err(invalid(USAGE)),
    }
}

fn experiment_hook(client: &mut Client, capability: &str) -> Result<Value> {
    const MAX_HOOK_INPUT_BYTES: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    io::stdin()
        .take(MAX_HOOK_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_HOOK_INPUT_BYTES {
        return Err(invalid("Hook input exceeds its bound"));
    }
    let input: Value = serde_json::from_slice(&bytes)?;
    let event = input["hook_event_name"]
        .as_str()
        .ok_or_else(|| invalid("Hook input has no event name"))?;
    let event: ExperimentHookEvent =
        serde_json::from_value(json!(event)).map_err(|_| invalid("Unsupported hook event"))?;
    let _: PaneExperimentHookResult = client.request(
        method::PANE_EXPERIMENT_HOOK,
        serde_json::to_value(PaneExperimentHookParams {
            event,
            capability: capability.into(),
            idempotency_key: Uuid::new_v4().to_string(),
        })?,
    )?;
    // Command hooks treat a JSON object on stdout as a control response. An
    // empty object records the event without changing or blocking the turn.
    Ok(json!({}))
}

/// One of the options a pane's agent announced, from a fresh snapshot.
fn agent_option(
    client: &mut Client,
    pane: &str,
    matches: impl Fn(&Value) -> bool,
) -> Result<Option<Value>> {
    let snapshot = client.snapshot()?;
    Ok(snapshot
        .section(&SnapshotSection::Panes)
        .iter()
        .find(|item| item["paneId"] == pane)
        .and_then(|item| item["agent"]["options"].as_array())
        .and_then(|options| options.iter().find(|option| matches(option)).cloned()))
}

fn set_config(
    client: &mut Client,
    pane: &str,
    config: &str,
    value: &str,
    key: &str,
) -> Result<Value> {
    let boolean = agent_option(client, pane, |option| option["id"] == config)?
        .is_some_and(|option| option["type"] == "boolean");
    let value = if boolean {
        json!(
            value
                .parse::<bool>()
                .map_err(|_| invalid("This option requires true or false"))?
        )
    } else {
        json!(value)
    };
    rpc::<PaneConfigSetResult>(
        client,
        method::PANE_CONFIG_SET,
        json!({"paneId":pane,"configId":config,"value":value,"idempotencyKey":key}),
    )
}

/// Selects one of the harness's own permission modes by its native ID.
fn set_mode(client: &mut Client, pane: &str, mode: &str, key: &str) -> Result<Value> {
    let option = agent_option(client, pane, |option| {
        serde_json::from_value::<ConfigOption>(option.clone())
            .is_ok_and(|option| option.is_permission_mode())
    })?
    .ok_or_else(|| invalid("This pane announces no permission modes"))?;
    let config = option["id"]
        .as_str()
        .ok_or_else(|| invalid("The permission mode selector has no ID"))?;
    rpc::<PaneConfigSetResult>(
        client,
        method::PANE_CONFIG_SET,
        json!({"paneId":pane,"configId":config,"value":mode,"idempotencyKey":key}),
    )
}

/// What the arguments after `pane create` ask of `pane.create`, before the folder's workspace is
/// known. The engine says whether it knows a harness and can start it.
fn pane_request(args: &[&str]) -> Result<Value> {
    let (mode, subject, rest) = match args {
        ["--shell", rest @ ..] => ("terminal", None, rest),
        ["--agent", harness, rest @ ..] => ("agent", Some(("harness", *harness)), rest),
        ["--editor", path, rest @ ..] => ("editor", Some(("path", *path)), rest),
        _ => return Err(invalid("Choose --shell, --agent HARNESS or --editor FILE")),
    };
    let allowed = match mode {
        "agent" => &[
            ("--cwd", "cwd"),
            ("--model", "model"),
            ("--effort", "effort"),
            ("--permission-mode", "permissionMode"),
        ][..],
        // The harness that runs in the terminal; without it the pane is a plain shell.
        "terminal" => &[("--cwd", "cwd"), ("--harness", "harness")][..],
        _ => &[("--cwd", "cwd")][..],
    };
    let mut params = options(rest, allowed)?;
    params["mode"] = json!(mode);
    if let Some((key, value)) = subject {
        params[key] = json!(value);
    }
    Ok(params)
}

fn create(client: &mut Client, args: &[&str], key: &str) -> Result<Value> {
    let mut params = pane_request(args)?;
    let cwd = soyeht_platform::fs::canonicalize(
        &params["cwd"]
            .as_str()
            .map(PathBuf::from)
            .map_or_else(std::env::current_dir, Ok)?,
    )?;
    let path = cwd
        .to_str()
        .ok_or_else(|| invalid("Directory must be valid UTF-8"))?;
    let workspaces: WorkspaceListResult = client.request(method::WORKSPACE_LIST, json!({}))?;
    let workspace = if let Some(workspace) = workspaces.items.into_iter().find(|w| w.path == path) {
        workspace
    } else {
        let created: WorkspaceCreateResult = client.request(method::WORKSPACE_CREATE,json!({"name":cwd.file_name().and_then(|v| v.to_str()).unwrap_or("Workspace"),"path":path,"idempotencyKey":Uuid::new_v4().to_string()}))?;
        created.workspace
    };
    params["workspaceId"] = json!(workspace.workspace_id);
    params["cwd"] = json!(path);
    params["idempotencyKey"] = json!(key);
    rpc::<PaneCreateResult>(client, method::PANE_CREATE, params)
}

fn permission(
    client: &mut Client,
    pane: &str,
    choice: &str,
    rest: &[&str],
    key: &str,
) -> Result<Value> {
    let options = options(rest, &[("--request", "requestId")])?;
    let snapshot = client.snapshot()?;
    let requests: Vec<_> = snapshot
        .section(&SnapshotSection::Requests)
        .iter()
        .filter(|entry| entry["kind"] == "permission" && entry["request"]["paneId"] == pane)
        .map(|entry| &entry["request"])
        .filter(|request| {
            options
                .get("requestId")
                .is_none_or(|id| request["requestId"] == *id)
        })
        .collect();
    if requests.len() != 1 {
        return Err(invalid(
            "Select exactly one pending permission with --request REQUEST_ID",
        ));
    }
    let request = requests[0];
    let kind = if choice == "allow" {
        "allow_once"
    } else {
        "reject_once"
    };
    let option = request["options"]
        .as_array()
        .and_then(|values| values.iter().find(|option| option["kind"] == kind))
        .ok_or_else(|| invalid("The agent does not offer that one-time permission choice"))?;
    rpc::<PanePermissionAnswerResult>(
        client,
        method::PANE_PERMISSION_ANSWER,
        json!({"paneId":pane,"requestId":request["requestId"],"optionId":option["optionId"],"idempotencyKey":key}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shell_takes_a_harness_and_no_setting_of_an_agent() {
        assert_eq!(
            pane_request(&["--shell"]).unwrap(),
            json!({"mode":"terminal"})
        );
        assert_eq!(
            pane_request(&["--shell", "--harness", "registry.some", "--cwd", "/w"]).unwrap(),
            json!({"mode":"terminal","harness":"registry.some","cwd":"/w"})
        );
        for refused in [
            &["--shell", "--harness"][..],
            &["--shell", "--harness", "a", "--harness", "b"],
            &["--shell", "--model", "m"],
            &["--agent", "a", "--harness", "b"],
            &["--editor", "f", "--harness", "a"],
        ] {
            assert!(pane_request(refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn an_agent_and_an_editor_name_what_they_open() {
        assert_eq!(
            pane_request(&["--agent", "registry.some", "--model", "m"]).unwrap(),
            json!({"mode":"agent","harness":"registry.some","model":"m"})
        );
        assert_eq!(
            pane_request(&["--editor", "src/main.rs"]).unwrap(),
            json!({"mode":"editor","path":"src/main.rs"})
        );
        assert!(pane_request(&[]).is_err());
    }

    #[test]
    fn message_forwards_reply_to_for_both_pane_ids_and_names() {
        let id = "11111111-1111-1111-1111-111111111111";
        assert_eq!(
            message_params(id, "hello", &["--reply-to", "m:1234"], "k1").unwrap(),
            json!({
                "text": "hello",
                "idempotencyKey": "k1",
                "targetPaneId": id,
                "inReplyTo": "m:1234",
            })
        );
        assert_eq!(
            message_params("worker", "hello", &["--reply-to", "m:1234"], "k2").unwrap(),
            json!({
                "text": "hello",
                "idempotencyKey": "k2",
                "targetName": "worker",
                "inReplyTo": "m:1234",
            })
        );
    }
}
