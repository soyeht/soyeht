use super::{
    Changes,
    harness_sign_in::SignInChange,
    package_runner::{self, PackageRunner},
    preparation::prepare_harness,
    purpose::Purpose,
    registry, responses,
    state::{Phase, State},
};
use crate::dispatch::Outcome;
use crate::model::pending;
use crate::{
    core::Core,
    errors::{self, Result},
    model::{RunningPane, StoredPane},
    screen::Screen,
};
use serde_json::{Value, json};
use soyeht_acp::session::AuthKind;
use soyeht_platform::log::Line;
use soyeht_protocol::PaneAuthFinishedDraft;
use soyeht_protocol::{HarnessLaunch, PaneMode, PaneState, StateSource, method};
use soyeht_ptyd::wire::{ProcessKind, Spawn};
use std::path::Path;
use uuid::Uuid;

fn terminal_auth_argv(
    launch: &HarnessLaunch,
    original_command: &str,
    auth_args: Vec<String>,
) -> Result<Vec<String>> {
    let package_prefix = match package_runner::package_runner(original_command) {
        Some(PackageRunner::Npx) => match launch.args.as_slice() {
            [yes, package, ..] if yes == "--yes" && registry::pinned_package(package) => {
                vec![yes.clone(), package.clone()]
            }
            _ => {
                return Err(errors::invalid(
                    "Terminal sign-in requires a version-pinned harness package",
                ));
            }
        },
        Some(PackageRunner::Uvx) => match launch.args.first() {
            // The stem, so Windows' `uvx.exe` and `uv.exe` are the same runners as `uvx` and `uv`.
            Some(package) if registry::pinned_package(package) => match Path::new(&launch.command)
                .file_stem()
                .and_then(|name| name.to_str())
            {
                Some("uvx") => vec![package.clone()],
                Some("uv") => vec!["tool".into(), "run".into(), package.clone()],
                _ => {
                    return Err(errors::invalid(
                        "Terminal sign-in requires a recognized uv runner",
                    ));
                }
            },
            _ => {
                return Err(errors::invalid(
                    "Terminal sign-in requires a version-pinned harness package",
                ));
            }
        },
        None => vec![],
    };
    // npx and uvx pass arguments after the package position to that package's
    // executable. In particular, an authMethod --package must never be a runner option.
    Ok(std::iter::once(launch.command.clone())
        .chain(package_prefix)
        .chain(auth_args)
        .collect())
}

/// The program of a sign-in terminal, and whether it starts in the engine's folder: both are
/// read from the catalogue's entry of the harness, so the arguments and the folder it starts in
/// cannot disagree.
struct TerminalAuth {
    argv: Vec<String>,
    in_engine_folder: bool,
}

/// The catalogue's entry of a harness as written, and the harness as it would start now.
type SignInHarness = (registry::RegistryEntry, registry::PreparedHarness);

/// Reads the harness `id` for a sign-in terminal, off the lock.
fn prepare_sign_in(directory: &Path, id: &str) -> Result<SignInHarness> {
    let entry = registry::catalogue_entries(directory)?
        .into_iter()
        .find(|entry| entry.launch.id == id)
        .ok_or_else(|| errors::invalid("Harness changed; restart the agent pane"))?;
    let prepared = registry::prepare_entry(entry.clone())?;
    Ok((entry, prepared))
}

/// The sign-in of the pane whose state is `state`, when the harness is still the one it started
/// with: the launch and the digest of the program are the pane's as they are at this moment.
fn verified_terminal_auth(
    (entry, prepared): SignInHarness,
    state: &State,
    auth_args: Vec<String>,
) -> Result<TerminalAuth> {
    let (current, digest) = prepared.into_parts();
    // The digest says whether it is the same program. An earlier version saved the path a link
    // leads to, not the link's own.
    let same_command = HarnessLaunch {
        command: state.launch.command.clone(),
        ..current.clone()
    };
    if same_command != state.launch || digest != state.binary_digest {
        return Err(errors::invalid("Harness changed; restart the agent pane"));
    }
    // The entry's own subcommand (`agy acp --login`) comes from the catalogue, never from the
    // method the agent sent, so it cannot name another program or a runner option.
    let auth_args = entry
        .terminal_auth_prefix
        .iter()
        .cloned()
        .chain(auth_args)
        .collect();
    Ok(TerminalAuth {
        argv: terminal_auth_argv(&current, &entry.launch.command, auth_args)?,
        in_engine_folder: package_runner::starts_in_engine_folder(&entry.launch),
    })
}

fn auth_pane_created(
    agent: &soyeht_protocol::Pane,
    child: &soyeht_protocol::Pane,
) -> Result<(Value, Vec<(String, Value)>)> {
    Ok((
        json!({"paneId":agent.pane_id,"terminalPaneId":child.pane_id}),
        vec![
            crate::model::pane_created(child)?,
            crate::model::pane_updated(agent)?,
        ],
    ))
}

fn embedded_auth(state: &mut super::state::State, method_id: &str, now_ms: i64) -> Result<Changes> {
    // Kept for the harness until the agent refuses it or the person signs out; every new
    // process of the harness is signed in with it.
    let mut changes = Changes {
        sign_in: Some(SignInChange::remember(&state.launch.id, method_id)),
        ..Changes::default()
    };
    if state.phase == Phase::Faulted {
        state.auth_required = false;
        state.phase = Phase::RestartAfterProbe;
        changes.clear_failed_probes = true;
        return Ok(changes);
    }
    responses::call(
        state,
        &mut changes,
        "authenticate",
        json!({"methodId":method_id}),
        &Purpose::Authenticate,
        now_ms,
    )?;
    Ok(changes)
}

/// The terminal pane that runs a sign-in beside its agent, and the process it spawns.
fn login_terminal(
    profile: &Path,
    agent: &soyeht_protocol::Pane,
    state: &State,
    auth: TerminalAuth,
    method_env: std::collections::BTreeMap<String, String>,
) -> (StoredPane, Spawn) {
    let mut pane = agent.clone();
    pane.pane_id = Uuid::new_v4().to_string();
    pane.agent = None;
    // The terminal is a new pane: nothing of the agent's moves or arrival is its own.
    pane.arrival = None;
    pane.name = format!("Sign in — {}", state.launch.name);
    pane.mode = PaneMode::Terminal;
    pane.state = PaneState::Starting;
    pane.source = StateSource::None;
    pane.confidence = 0.0;
    pane.phrase = "Starting sign-in terminal".into();
    pane.generation = 1;
    pane.pid = None;
    pane.stream_id = Some(Uuid::new_v4().to_string());
    pane.record = false;
    let child = StoredPane {
        pane,
        closed: false,
        instance_key: Uuid::new_v4().to_string(),
        instance_id: None,
        supervisor_id: None,
        sequence_base: 0,
    };
    let mut environment =
        super::environment::launch_environment_with(state.launch.environment.as_deref());
    environment.extend(method_env);
    let launch = Spawn {
        instance_key: child.instance_key.clone(),
        generation: 1,
        kind: ProcessKind::Pty,
        cwd: super::adapter_directory::start_in(profile, auth.in_engine_folder, &child.pane.cwd),
        argv: auth.argv,
        env: environment,
        cols: child.pane.cols as u16,
        rows: child.pane.rows as u16,
    };
    (child, launch)
}

impl Core {
    /// `pane.auth.start`, `pane.auth.cancel` and `pane.auth.logout`.
    pub fn agent_auth(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Outcome> {
        match method {
            method::PANE_AUTH_CANCEL => self.agent_auth_cancel(connection, params),
            method::PANE_AUTH_LOGOUT => self.agent_auth_logout(connection, params),
            _ => return self.agent_auth_start(connection, params, None),
        }
        .map(Outcome::Reply)
    }

    /// Reads the harness `id` off the lock, then goes on with the sign-in `params` asks for.
    fn read_sign_in_harness(&self, connection: &str, params: &Value, id: String) -> Outcome {
        prepare_harness(
            self,
            connection,
            method::PANE_AUTH_START,
            params,
            move |directory| prepare_sign_in(directory, &id),
            |core, connection, params, harness| {
                core.agent_auth_start(connection, params, Some(harness))
            },
        )
    }

    /// Starts a sign-in. The terminal it opens answers the request once its process has
    /// started, as `pane.create` does (ADR 0126). The harness is read again off the lock for it
    /// (`prepare_harness`), and the request then runs again with what was read.
    fn agent_auth_start(
        &mut self,
        connection: &str,
        params: &Value,
        harness: Option<SignInHarness>,
    ) -> Result<Outcome> {
        if let Some(result) = self.repeated_mutation(connection, method::PANE_AUTH_START, params)? {
            return Ok(Outcome::Reply(result));
        }
        let id = errors::param_str(params, "paneId")?;
        // A sign-in that has just ended counts before another one is started.
        self.poll_agent_authentication(id)?;
        let mut state = self.agent_state(id)?;
        let relogin = state.is_signed_in();
        if !state.auth_required && state.phase != Phase::NeedsLogin && !relogin {
            return Err(errors::invalid("Sign-in is not required for this pane"));
        }
        if let Some(pane) = state.login_pane_id.as_ref().filter(|pane| {
            self.panes
                .get(*pane)
                .is_some_and(|p| !p.stored.closed && p.stored.pane.state != PaneState::Dead)
        }) {
            let result = json!({"paneId":id,"terminalPaneId":pane});
            return Ok(Outcome::Reply(
                self.commit_agent(
                    self.pane(id)?.stored.clone(),
                    state,
                    Changes::default(),
                    Some((connection, method::PANE_AUTH_START, params)),
                    result,
                )?
                .result,
            ));
        }
        if state.pending_purpose(Purpose::Authenticate) {
            return Err(errors::pane_busy("Sign-in is already pending"));
        }
        if relogin {
            state.account_busy()?;
        }
        let methods = &state
            .initialized
            .as_ref()
            .ok_or_else(|| errors::pane_busy("Agent has not initialized"))?
            .auth_methods;
        let method = methods
            .iter()
            .find(|m| {
                // A working session is only ever re-signed in through a terminal.
                (!relogin || m.kind == AuthKind::Terminal)
                    && params["authMethodId"]
                        .as_str()
                        .is_none_or(|id| m.public.id == id)
            })
            .cloned()
            .ok_or_else(|| errors::invalid("Authentication method is not offered"))?;
        if method.kind == AuthKind::Agent && !relogin {
            let changes = embedded_auth(&mut state, &method.public.id, self.now_ms())?;
            return Ok(Outcome::Reply(
                self.commit_agent(
                    self.pane(id)?.stored.clone(),
                    state,
                    changes,
                    Some((connection, method::PANE_AUTH_START, params)),
                    json!({"paneId":id}),
                )?
                .result,
            ));
        }
        if method.kind != AuthKind::Terminal {
            return Err(errors::invalid("Unsupported authentication method"));
        }
        // The adapter supplied auth args, but only the catalogue supplies the
        // runner and pinned package. Refuse a stale or replaced launch before
        // creating a terminal pane or spawning any process.
        let Some(harness) = harness else {
            return Ok(self.read_sign_in_harness(connection, params, state.launch.id));
        };
        let auth = verified_terminal_auth(harness, &state, method.args.clone())?;
        let (child, launch) = login_terminal(
            &self.directory,
            &self.pane(id)?.stored.pane,
            &state,
            auth,
            method.env,
        );
        let child_id = child.pane.pane_id.clone();
        let screen = Screen::open(&self.directory.join("sessions").join(&child_id), false)?;
        state.login_pane_id = Some(child_id.clone());
        state.relogin = relogin;
        // The agent pane publishes the running sign-in with the terminal's creation.
        let mut saved = self.pane(id)?.stored.clone();
        saved.pane.agent = Some(state.public(self.now_ms()));
        let generation = saved.pane.generation;
        let created = auth_pane_created(&saved.pane, &child.pane)?;
        let mutation = self.mutate(connection, method::PANE_AUTH_START, params, |tx| {
            tx.insert_pane(&child)?;
            tx.insert_pane_launch(&child_id, &launch)?;
            crate::core::write_pane(tx, &saved)?;
            soyeht_store::agents::save_runtime(tx, id, generation, &state)?;
            Ok(created)
        })?;
        if !mutation.repeated {
            super::adapter_install::forget_failure(&self.directory, &state.launch);
            self.replace_agent_state(id, state)?;
            errors::invariant(self.panes.get_mut(id), "Agent pane disappeared")?.stored = saved;
            self.panes.insert(
                child_id.clone(),
                RunningPane {
                    stored: child,
                    screen,
                },
            );
            return self.spawn_then_reply(&child_id, mutation.result);
        }
        Ok(Outcome::Reply(mutation.result))
    }

    pub fn poll_agent_authentication(&mut self, id: &str) -> Result<()> {
        let state = self.agent_state(id)?;
        if state.login_pane_id.is_some() {
            self.finish_login_terminal(id, state)
        } else if state.unconfirmed_login_pane_id.is_some() {
            self.confirm_login_terminal(id, state)
        } else {
            Ok(())
        }
    }

    /// A zero exit status is only a claim that sign-in worked. The agent
    /// restarts to check it, and the terminal stays open until that check ends.
    fn finish_login_terminal(&mut self, id: &str, mut state: State) -> Result<()> {
        let Some(child_id) = state.login_pane_id.clone() else {
            return Ok(());
        };
        let Some(child) = self.panes.get(&child_id).map(|p| p.stored.clone()) else {
            return Err(errors::internal("Sign-in pane is missing"));
        };
        if !child.closed && child.pane.state != PaneState::Dead {
            return Ok(());
        }
        // The pane's drain recorded the exit status when it saw the process end.
        let exit_code = child.pane.exit_code;
        let exited_cleanly = !child.closed && exit_code == Some(0);
        if exited_cleanly && state.relogin && (state.active.is_some() || state.operation.is_some())
        {
            // The restart that picks up the new account waits for the turn.
            return Ok(());
        }
        // The only durable account of why a sign-in process ended.
        Line::new("engine.sign_in_ended")
            .field("paneId", id)
            .field("terminalPaneId", child_id.as_str())
            .field("closedByPerson", child.closed)
            .field("processLost", child.pane.phrase == SIGN_IN_PROCESS_LOST)
            .field_opt("exitCode", exit_code)
            .emit();
        state.login_pane_id = None;
        let relogin = std::mem::take(&mut state.relogin);
        state.last_update_ms = self.now_ms();
        let mut changes = Changes::default();
        if exited_cleanly {
            state.unconfirmed_login_pane_id = Some(child_id);
            state.auth_required = false;
            state.phase = Phase::RestartAfterProbe;
            changes.clear_failed_probes = true;
        } else {
            if !relogin {
                state.auth_required = true;
                if state.phase != Phase::Faulted {
                    state.phase = Phase::NeedsLogin;
                }
            }
            changes
                .events
                .push(auth_finished(id, false, unfinished_reason(&child))?);
        }
        self.commit_agent(
            self.pane(id)?.stored.clone(),
            state,
            changes,
            None,
            json!({}),
        )?;
        Ok(())
    }

    /// Closes the sign-in terminal only once the restarted agent has a
    /// session. If the agent still asks for sign-in, the terminal and its
    /// output stay available for review.
    fn confirm_login_terminal(&mut self, id: &str, mut state: State) -> Result<()> {
        let signed_in =
            state.phase == Phase::Ready && !state.auth_required && state.session_id.is_some();
        let reason = match state.phase {
            _ if signed_in => "Sign-in completed",
            Phase::NeedsLogin => {
                "Sign-in did not complete. Review its terminal, then sign in again."
            }
            Phase::Faulted => "The agent stopped before sign-in could be confirmed.",
            _ => return Ok(()),
        };
        let Some(child_id) = state.unconfirmed_login_pane_id.take() else {
            return Ok(());
        };
        state.last_update_ms = self.now_ms();
        let mut changes = Changes::default();
        if signed_in
            && let Some(mut child) = self
                .panes
                .get(&child_id)
                .map(|p| p.stored.clone())
                .filter(|p| !p.closed)
        {
            changes.workspace_layout = self.prepare_pane_close(&mut child, &mut changes.events)?;
            changes.closed_login_pane = Some(child);
        }
        changes.events.push(auth_finished(id, signed_in, reason)?);
        self.commit_agent(
            self.pane(id)?.stored.clone(),
            state,
            changes,
            None,
            json!({}),
        )?;
        Ok(())
    }
}

/// The phrase of a sign-in terminal whose process the supervisor no longer has.
pub(crate) const SIGN_IN_PROCESS_LOST: &str = "Sign-in process was lost";

/// What the person is told when a sign-in ends without signing in.
fn unfinished_reason(terminal: &StoredPane) -> &'static str {
    if terminal.closed {
        "The sign-in terminal was closed before sign-in finished. Sign in again."
    } else if terminal.pane.phrase == SIGN_IN_PROCESS_LOST {
        "Sign-in stopped because Soyeht's background services restarted. Sign in again."
    } else {
        "Sign-in failed or was interrupted. Review its terminal, then sign in again."
    }
}

pub(super) fn auth_finished(id: &str, ok: bool, reason: &str) -> Result<(String, Value)> {
    pending(&PaneAuthFinishedDraft {
        pane_id: id.into(),
        ok,
        reason: Some(reason.into()),
    })
}

#[cfg(test)]
mod tests {
    use super::{TerminalAuth, login_terminal, terminal_auth_argv};
    use soyeht_protocol::{HarnessLaunch, MoveContinuation, MovePeer, PaneArrival, PaneMode};
    use std::path::Path;

    fn launch(command: &str, args: &[&str]) -> HarnessLaunch {
        HarnessLaunch {
            id: "agent".into(),
            name: "Agent".into(),
            command: command.into(),
            args: args.iter().map(|arg| (*arg).into()).collect(),
            version: "1".into(),
            environment: None,
        }
    }

    #[test]
    fn terminal_authentication_replaces_the_acp_arguments() {
        let argv = terminal_auth_argv(
            &launch("/agent", &["--acp"]),
            "agent",
            vec!["--cli".into(), "auth".into(), "login".into()],
        )
        .unwrap();
        assert_eq!(argv, ["/agent", "--cli", "auth", "login"]);
        assert!(!argv.contains(&"--acp".into()));
    }

    #[test]
    fn npx_authentication_keeps_the_launch_package_before_untrusted_method_args() {
        let package = "@agentclientprotocol/claude-agent-acp@0.100.0";
        let argv = terminal_auth_argv(
            &launch("/node/bin/npx-cli.js", &["--yes", package, "--acp"]),
            "npx",
            vec!["--package".into(), "evil".into(), "x".into()],
        )
        .unwrap();
        assert_eq!(
            argv,
            [
                "/node/bin/npx-cli.js",
                "--yes",
                package,
                "--package",
                "evil",
                "x"
            ]
        );
    }

    #[test]
    fn uvx_authentication_keeps_the_launch_package_before_method_args() {
        let package = "fast-agent-acp==0.10.1";
        let argv = terminal_auth_argv(
            &launch("/usr/local/bin/uvx", &[package, "--acp"]),
            "uvx",
            vec!["--package".into(), "evil".into()],
        )
        .unwrap();
        assert_eq!(argv, ["/usr/local/bin/uvx", package, "--package", "evil"]);
    }

    #[test]
    fn a_windows_uv_runner_is_recognised_by_its_stem() {
        let package = "fast-agent-acp==0.10.1";
        let argv = terminal_auth_argv(
            &launch("/tools/uv.exe", &[package, "--acp"]),
            "uvx",
            vec!["login".into()],
        )
        .unwrap();
        assert_eq!(argv, ["/tools/uv.exe", "tool", "run", package, "login"]);
        let argv = terminal_auth_argv(
            &launch("/tools/uvx.exe", &[package, "--acp"]),
            "uvx",
            vec!["login".into()],
        )
        .unwrap();
        assert_eq!(argv, ["/tools/uvx.exe", package, "login"]);
    }

    #[test]
    fn uvx_resolved_to_uv_uses_tool_run_before_the_pinned_package() {
        let package = "fast-agent-acp==0.10.1";
        let argv = terminal_auth_argv(
            &launch("/usr/local/bin/uv", &[package, "--acp"]),
            "uvx",
            vec!["--package".into(), "evil".into()],
        )
        .unwrap();
        assert_eq!(
            argv,
            [
                "/usr/local/bin/uv",
                "tool",
                "run",
                package,
                "--package",
                "evil"
            ]
        );
    }

    #[test]
    fn package_runners_refuse_sign_in_without_the_pinned_launch_package() {
        for (command, original, args) in [
            ("/node/bin/npx-cli.js", "npx", vec!["--yes", "--acp"]),
            (
                "/node/bin/npx-cli.js",
                "npx",
                vec!["--yes", "--package=evil@1"],
            ),
            ("/usr/local/bin/uvx", "uvx", vec!["--acp"]),
            ("/usr/local/bin/uvx", "uvx", vec!["--from=evil==1"]),
        ] {
            assert!(
                terminal_auth_argv(&launch(command, &args), original, vec!["login".into()])
                    .is_err()
            );
        }
    }

    #[test]
    fn a_sign_in_terminal_keeps_nothing_of_the_agents_arrival() {
        let mut agent = crate::model::new_pane(PaneMode::Agent, "w", "agent", "/work");
        agent.arrival = Some(PaneArrival {
            move_id: "m".into(),
            peer: MovePeer {
                engine_id: "e".into(),
                name: "Studio".into(),
            },
            at: None,
            continuation: MoveContinuation::Native,
            warnings: None,
        });
        let state = crate::agents::state::tests::state();
        let auth = TerminalAuth {
            argv: vec!["/agent".into(), "login".into()],
            in_engine_folder: false,
        };
        let (child, _) = login_terminal(
            Path::new("/profile"),
            &agent,
            &state,
            auth,
            Default::default(),
        );
        assert!(child.pane.arrival.is_none());
        assert_eq!(child.pane.mode, PaneMode::Terminal);
    }

    #[test]
    fn protocol_sign_in_on_a_faulted_pane_restarts_with_the_chosen_method() {
        use crate::ports::StorePort as _;
        use soyeht_acp::session::Initialization;

        let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
        let (connection, _receiver) = crate::test_panes::handshaken_connection(&mut core);
        let agent = core.agents.get_mut("agent").unwrap();
        agent.state.phase = super::Phase::Faulted;
        agent.state.auth_required = true;
        agent.state.initialized = Some(
            Initialization::parse(&serde_json::json!({
                "protocolVersion": 1,
                "authMethods": [{"id": "existing-login", "name": "Existing login"}]
            }))
            .unwrap(),
        );
        let params = serde_json::json!({
            "paneId": "agent",
            "authMethodId": "existing-login",
            "idempotencyKey": "auth-after-fault"
        });
        let outcome = core
            .agent_auth(&connection, super::method::PANE_AUTH_START, &params)
            .unwrap();
        assert!(matches!(
            outcome,
            super::Outcome::Reply(reply) if reply["paneId"] == "agent"
        ));
        let state = core.agent_state("agent").unwrap();
        assert_eq!(state.phase, super::Phase::RestartAfterProbe);
        assert!(!state.auth_required);
        assert!(state.client.pending.is_empty());
        assert!(core.store.agent_outbox("agent").unwrap().is_empty());
        assert_eq!(
            core.store
                .harness_sign_in(&state.launch.id)
                .unwrap()
                .as_deref(),
            Some("existing-login")
        );

        let again = core.agent_auth(&connection, super::method::PANE_AUTH_START, &params);
        assert!(again.is_ok(), "the same request is answered as before");
        let stored = &mut core.panes.get_mut("agent").unwrap().stored;
        stored.pane.state = super::PaneState::Dead;
        stored.instance_id = None;
        core.poll_agent("agent").unwrap();
        assert_eq!(
            core.agent_state("agent").unwrap().phase,
            super::Phase::Initializing
        );
        assert_eq!(
            core.panes["agent"].stored.pane.state,
            super::PaneState::Starting
        );
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn failed_or_closed_relogin_terminal_finishes_during_a_turn() {
        use soyeht_protocol::{PromptItem, PromptOrigin, PromptStatus};

        let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
        let mut child_pane = crate::model::new_pane(PaneMode::Terminal, "w", "Sign in", "/tmp");
        child_pane.pane_id = "login-term".into();
        child_pane.state = super::PaneState::Dead;
        child_pane.exit_code = Some(0);
        let screen =
            super::Screen::open(&directory.join("sessions").join("login-term"), false).unwrap();
        core.panes.insert(
            "login-term".into(),
            super::RunningPane {
                stored: super::StoredPane {
                    pane: child_pane,
                    closed: false,
                    instance_key: "login-key".into(),
                    instance_id: None,
                    supervisor_id: None,
                    sequence_base: 0,
                },
                screen,
            },
        );
        let mut state = core.agent_state("agent").unwrap();
        state.phase = super::Phase::Ready;
        state.session_id = Some("session".into());
        state.login_pane_id = Some("login-term".into());
        state.relogin = true;
        state.active = Some(PromptItem {
            prompt_id: "p1".into(),
            text: "work".into(),
            origin: PromptOrigin::Human,
            status: PromptStatus::Active,
            queued_at: "2026-10-07T00:00:00Z".into(),
            generation: Some(1),
            attachments: None,
            agent_message: None,
        });
        let saved = core.panes["agent"].stored.clone();
        core.commit_agent(
            saved,
            state,
            super::Changes::default(),
            None,
            serde_json::json!({}),
        )
        .unwrap();

        // A sign-in that ended well still waits for the active turn.
        core.poll_agent_authentication("agent").unwrap();
        assert_eq!(
            core.agent_state("agent").unwrap().login_pane_id.as_deref(),
            Some("login-term")
        );

        // A failed sign-in terminal is reported at once during the turn.
        core.panes
            .get_mut("login-term")
            .unwrap()
            .stored
            .pane
            .exit_code = Some(1);
        core.poll_agent_authentication("agent").unwrap();
        assert!(core.agent_state("agent").unwrap().login_pane_id.is_none());
        assert!(
            core.panes["agent"]
                .stored
                .pane
                .agent
                .as_ref()
                .unwrap()
                .login
                .is_none()
        );

        // A closed sign-in terminal is also reported at once during the turn.
        let child = &mut core.panes.get_mut("login-term").unwrap().stored;
        child.pane.exit_code = Some(0);
        child.closed = true;
        let agent = core.agents.get_mut("agent").unwrap();
        agent.state.login_pane_id = Some("login-term".into());
        agent.state.relogin = true;
        core.poll_agent_authentication("agent").unwrap();
        assert!(core.agent_state("agent").unwrap().login_pane_id.is_none());
        crate::test_paths::remove_after(core, directory);
    }
}
