mod launch;

pub(crate) use launch::GEMINI as GEMINI_HARNESS_ID;
pub(crate) use launch::{answers_by_command, tells_turns};

use crate::{
    agents::{naming, registry, state::Binding},
    core::Core,
    errors::{self, Result},
    model::TerminalInstance,
    pane_binding::require_current,
};
use serde::{Deserialize, Serialize};
use soyeht_pane_state::HarnessIdentity;
use soyeht_platform::log;
use soyeht_protocol::{HarnessLaunch, Pane};
use soyeht_ptyd::wire::{ProcessKind, Spawn};
use std::path::{Path, PathBuf};

const LAUNCH_TYPE: &str = "terminal_harness";

/// The log event of a harness log that could not be removed when its pane closed.
const LOG_REMOVE_FAILED: &str = "engine.harness_log_remove_failed";

/// Whether a terminal pane started with `entry` would start bound now: there is a way to make it
/// tell its session on this system, and its own program is on this machine. `harness.list` says it
/// (`startsInTerminal`), so a client offers no harness that `pane.create` would refuse or that
/// would run untold. It reads the disk: call it off the Core lock.
pub(crate) fn can_start(entry: &registry::RegistryEntry) -> bool {
    launch::starts_bound(&entry.launch.id, || registry::terminal_program(entry))
}

/// Removes the logs and settings in `directory` of harness processes no pane holds any more: a pane that closed
/// while the engine was down, or whose removal failed. Run once, when the engine opens, before
/// anything else shares it: it holds no lock, and it walks one folder. A log is the same file
/// whatever way it was named (a data directory reached through a link), so the logs held and the
/// ones found are compared by their canonical paths; only plain files are removed, and what is not
/// one (a folder someone put there) is left alone. A log a pane holds that cannot be resolved
/// for a reason other than being gone (a folder it cannot read) leaves the sweep unable to tell
/// what is held, so it removes nothing.
pub(crate) fn sweep_logs<'a>(directory: &Path, kept: impl Iterator<Item = &'a Path>) {
    let mut held_logs: Vec<PathBuf> = Vec::new();
    for path in kept {
        match soyeht_platform::fs::canonicalize(path) {
            Ok(canonical) => held_logs.push(canonical),
            // A log that is not there has nothing to keep.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                log::failure(LOG_REMOVE_FAILED, &error);
                return;
            }
        }
    }
    let folder = directory.join(launch::LOG_FILES);
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            log::failure(LOG_REMOVE_FAILED, &error);
            return;
        }
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let path = entry.path();
        // A file whose path cannot be resolved is not proven to be unheld: it stays.
        let held = soyeht_platform::fs::canonicalize(&path)
            .map_or(true, |canonical| held_logs.contains(&canonical));
        if !held && let Err(error) = std::fs::remove_file(&path) {
            log::failure(LOG_REMOVE_FAILED, &error);
        }
    }
}

/// The harness in the foreground of `pane`, when Soyeht started it as the pane's process.
pub(crate) fn started<'a>(core: &'a Core, pane: &Pane) -> Option<&'a str> {
    let session = core.terminal_harnesses.get(&pane.pane_id)?;
    let started = TerminalInstance {
        pane_id: pane.pane_id.clone(),
        instance_key: session.spawn.instance_key.clone(),
        generation: session.spawn.generation,
    };
    let harness = session.harness.id()?;
    let running = pane.terminal_harness.as_ref()?;
    (require_current(&core.panes, &started).is_ok() && running.id == harness).then_some(harness)
}

/// Whether hooks tell the turns of the harness of `pane`: Soyeht started it, with hooks that do.
/// Every other harness is known by what it reports of itself (contract 29, H2).
pub(crate) fn told_by_hooks(core: &Core, pane: &Pane) -> bool {
    started(core, pane).is_some_and(tells_turns)
}

/// What the engine keeps for the harness of a pane that closed: the file of its process, removed
/// off the Core lock.
pub(crate) fn release(core: &mut Core, pane_id: &str) {
    let Some(log) = core
        .terminal_harnesses
        .remove(pane_id)
        .as_ref()
        .and_then(TerminalHarnessSession::own_file)
        .map(Path::to_path_buf)
    else {
        return;
    };
    let removed = core.spawn_background(
        format!("harness-log-remove:{pane_id}"),
        move || match std::fs::remove_file(&log) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(errors::io(error)),
            _ => Ok(()),
        },
        |_, result| {
            if let Err(error) = &result {
                log::failure(LOG_REMOVE_FAILED, error);
            }
            Ok(())
        },
    );
    if let Err(error) = removed {
        log::failure(LOG_REMOVE_FAILED, &error);
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TerminalHarnessSession {
    launch_type: String,
    pub(crate) spawn: Spawn,
    pub(crate) harness: HarnessIdentity,
    pub(crate) hook_binding: Binding,
    /// The id Soyeht gave the harness's session when it started it (`--session-id`), by which the
    /// harness names its record (contract 28). Empty for a session stored before there was one.
    #[serde(default)]
    session_id: String,
    /// The log the harness writes, which names the conversation it works on, for a harness that
    /// can neither be given an id nor run a hook (contract 28). Empty for the others.
    #[serde(default)]
    log: String,
}

impl TerminalHarnessSession {
    /// The session id of the harness's record, when Soyeht chose one.
    pub(crate) fn record_session(&self) -> Option<&str> {
        Some(self.session_id.as_str()).filter(|id| !id.is_empty())
    }

    /// The log of the harness's process, which the engine reads its conversation from.
    pub(crate) fn conversation_log(&self) -> Option<&Path> {
        Some(self.log.as_str())
            .filter(|log| !log.is_empty())
            .map(Path::new)
    }

    /// The file kept for this process alone: its log, or the settings a script is given.
    pub(crate) fn own_file(&self) -> Option<&Path> {
        self.conversation_log()
            .or_else(|| launch::settings_file(&self.spawn.argv))
    }

    /// Finds the harness's program and writes the files it starts with: it reads and writes the
    /// disk, so it never runs under the Core lock (ADR 0079). `claude_managed` replaces the place
    /// of the administrator's file (`Hooks`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        data_directory: &Path,
        harness_id: &str,
        claude_managed: Option<PathBuf>,
        instance_key: String,
        generation: u32,
        cwd: String,
        cols: u16,
        rows: u16,
    ) -> Result<(Self, String)> {
        let (launch, command) = registry::prepare_local_terminal(data_directory, harness_id)?;
        let tools = launch::Tools::of(data_directory, &launch.id, claude_managed);
        Self::prepare_resolved(
            data_directory,
            launch,
            command,
            &tools,
            instance_key,
            generation,
            cwd,
            cols,
            rows,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_resolved(
        data_directory: &Path,
        launch: HarnessLaunch,
        command: PathBuf,
        tools: &launch::Tools,
        instance_key: String,
        generation: u32,
        cwd: String,
        cols: u16,
        rows: u16,
    ) -> Result<(Self, String)> {
        let hook_binding = Binding::generate()?;
        let started = launch::start(
            data_directory,
            &launch.id,
            &command,
            &instance_key,
            &hook_binding,
            tools,
        )?;
        let command = command
            .to_str()
            .ok_or_else(|| errors::internal("Terminal harness path must be UTF-8"))?
            .to_owned();
        // The label the pickers show ("Claude"), which the pane is named after.
        let name = naming::harness_label(&launch).to_owned();
        let harness = HarnessIdentity::known(launch.id, None)?;
        let mut argv = vec![command];
        argv.extend(started.args);
        Ok((
            Self {
                launch_type: LAUNCH_TYPE.into(),
                spawn: Spawn {
                    instance_key,
                    generation,
                    kind: ProcessKind::Pty,
                    cwd,
                    argv,
                    env: started.env,
                    cols,
                    rows,
                },
                harness,
                hook_binding,
                session_id: started.session_id,
                log: started.log,
            },
            name,
        ))
    }

    /// A session for a pane of a test, started with `session_id` as Soyeht's choice of the harness's
    /// session (contract 28).
    #[cfg(test)]
    pub(crate) fn for_test(pane_instance: &str, generation: u32, session_id: &str) -> Self {
        Self {
            launch_type: LAUNCH_TYPE.into(),
            spawn: Spawn {
                instance_key: pane_instance.into(),
                generation,
                kind: ProcessKind::Pty,
                cwd: "/".into(),
                argv: vec!["claude".into()],
                env: Default::default(),
                cols: 80,
                rows: 24,
            },
            harness: HarnessIdentity::known("registry.claude-acp", None).unwrap(),
            hook_binding: Binding::generate().unwrap(),
            session_id: session_id.into(),
            log: String::new(),
        }
    }

    pub(crate) fn decode(value: serde_json::Value) -> Result<Option<Self>> {
        if value.get("launchType").and_then(serde_json::Value::as_str) != Some(LAUNCH_TYPE) {
            return Ok(None);
        }
        let session: Self = serde_json::from_value(value)
            .map_err(|_| errors::internal("Stored terminal harness session is invalid"))?;
        session.validate()?;
        Ok(Some(session))
    }

    fn validate(&self) -> Result<()> {
        if self.launch_type != LAUNCH_TYPE
            || self.spawn.kind != ProcessKind::Pty
            || self.spawn.generation == 0
            || self.hook_binding.expose().is_empty()
        {
            return Err(errors::internal(
                "Stored terminal harness session is invalid",
            ));
        }
        self.harness.validate()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::hooks::CLAUDE_HARNESS_ID;
    use serde_json::Value;

    fn launch() -> HarnessLaunch {
        HarnessLaunch {
            id: CLAUDE_HARNESS_ID.into(),
            name: "Claude Agent".into(),
            command: "npx".into(),
            args: vec![],
            version: "adapter-version".into(),
            environment: None,
        }
    }

    #[test]
    fn logs_of_processes_no_pane_holds_are_swept_when_the_engine_starts() {
        let directory = crate::test_paths::scratch_folder("sweep-logs");
        let logs = directory.join(launch::LOG_FILES);
        std::fs::create_dir_all(&logs).unwrap();
        let (kept, gone) = (logs.join("kept.log"), logs.join("gone.log"));
        std::fs::write(&kept, "k").unwrap();
        std::fs::write(&gone, "g").unwrap();
        sweep_logs(&directory, [kept.as_path()].into_iter());
        assert!(kept.exists() && !gone.exists());
        // No folder yet is no sweep.
        sweep_logs(&directory.join("none"), std::iter::empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_log_a_pane_holds_is_kept_whatever_way_its_folder_is_named_and_a_folder_is_left_alone() {
        let directory = crate::test_paths::scratch_folder("sweep-logs-linked");
        let real = directory.join("real");
        let logs = real.join(launch::LOG_FILES);
        std::fs::create_dir_all(logs.join("a-folder")).unwrap();
        let (kept, gone) = (logs.join("kept.log"), logs.join("gone.log"));
        std::fs::write(&kept, "k").unwrap();
        std::fs::write(&gone, "g").unwrap();
        // The panes hold the log by the path the data directory had when it was recorded: a link.
        let linked = directory.join("linked");
        std::os::unix::fs::symlink(&real, &linked).unwrap();
        let held = linked.join(launch::LOG_FILES).join("kept.log");
        sweep_logs(&real, [held.as_path()].into_iter());
        assert!(kept.exists() && !gone.exists());
        assert!(logs.join("a-folder").is_dir());
        // And the other way round: the sweep is told the link, the panes hold the real path.
        std::fs::write(&gone, "g").unwrap();
        sweep_logs(&linked, [kept.as_path()].into_iter());
        assert!(kept.exists() && !gone.exists());
    }

    #[test]
    fn resolved_terminal_session_scopes_hooks_and_round_trips() {
        let directory =
            std::env::temp_dir().join(format!("soyeht-terminal-harness-{}", uuid::Uuid::new_v4()));
        let (session, name) = TerminalHarnessSession::prepare_resolved(
            &directory,
            launch(),
            PathBuf::from("/test/bin/claude"),
            &launch::tests::tools(directory.join("no-managed-servers")),
            "instance-one".into(),
            7,
            "/workspace".into(),
            120,
            40,
        )
        .unwrap();

        assert_eq!(name, "Claude");
        assert_eq!(session.spawn.argv[0], "/test/bin/claude");
        assert_eq!(session.spawn.argv[1], "--mcp-config");
        assert_eq!(session.spawn.argv[3], "--settings");
        // The session id is Soyeht's, so the record the harness writes is found by it.
        assert_eq!(session.spawn.argv[5], "--session-id");
        assert_eq!(
            session.record_session(),
            Some(session.spawn.argv[6].as_str())
        );
        assert_eq!(session.spawn.argv.len(), 7);
        let settings: Value = serde_json::from_str(&session.spawn.argv[4]).unwrap();
        let handler = &settings["hooks"]["PermissionRequest"][0]["hooks"][0];
        assert_eq!(handler["args"][0], "--data-dir");
        assert_eq!(handler["args"][1], directory.to_string_lossy().as_ref());
        assert_eq!(handler["args"][2], "__experiment-hook");
        assert_eq!(handler["args"][3], session.hook_binding.expose());
        // The harness says which session it is when it starts, resumes or clears (contract 28).
        let start = &settings["hooks"]["SessionStart"][0]["hooks"][0];
        assert_eq!(start["args"][2], "__session-hook");
        assert_eq!(start["args"][3], CLAUDE_HARNESS_ID);
        // The session has the Soyeht server, so its auto mode is told about it (`auto_mode`).
        assert!(settings.get("autoMode").is_some());
        assert_eq!(session.harness.id(), Some(CLAUDE_HARNESS_ID));
        assert_eq!(session.spawn.generation, 7);

        let encoded = serde_json::to_value(&session).unwrap();
        let decoded = TerminalHarnessSession::decode(encoded).unwrap().unwrap();
        assert_eq!(decoded.spawn.argv, session.spawn.argv);
        assert_eq!(decoded.harness, session.harness);
        assert!(decoded.hook_binding.matches(session.hook_binding.expose()));
    }

    #[test]
    fn releasing_a_closed_pane_removes_its_terminal_harness_session() {
        let (mut core, root) = crate::test_panes::core_with_workspace("workspace");
        let id = "pane-1";
        core.terminal_harnesses
            .insert(id.into(), TerminalHarnessSession::for_test("inst", 1, "s"));
        release(&mut core, id);
        assert!(!core.terminal_harnesses.contains_key(id));
        crate::test_paths::remove_after(core, root);
    }

    #[test]
    fn terminal_session_rejects_a_harness_without_hook_integration() {
        let error = TerminalHarnessSession::prepare(
            Path::new("/unused"),
            "registry.unsupported",
            None,
            "instance".into(),
            1,
            "/workspace".into(),
            80,
            24,
        )
        .err()
        .unwrap();
        assert!(matches!(error, crate::errors::Error::HarnessUnavailable(_)));
    }
}
