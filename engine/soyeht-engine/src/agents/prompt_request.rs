//! `pane.prompt`: a message for the queue of an agent, and the files sent with it.
//!
//! The bytes are written and flushed, and a file of this computer is looked up, off the Core lock
//! (ADR 0079) before the message joins the queue, so the agent is never given a path whose file
//! could be lost. That work belongs to the engine and not to the connection: a phone that goes away
//! meanwhile has sent its message.

use super::{
    Changes,
    attachments::PreparedAttachment,
    methods::queued,
    staging::Claim,
    state::{Phase, State},
};
use crate::{
    caller::Caller,
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    job_answer::{self, Answer},
    model::StoredPane,
    offload::Offload,
};
use serde_json::{Value, json};
use soyeht_protocol::{PromptAttachment, PromptOrigin, client_policy::REQUEST_TIMEOUT_MS, method};
use std::{sync::Arc, time::Duration};
use uuid::Uuid;

/// How long the files of a message may take. After it the message is refused, before its client gives
/// up, and is not sent when its files are there at last.
const FILES_WAIT: Duration = Duration::from_secs(10);
const _: () = assert!(
    FILES_WAIT.as_millis() + job_answer::WAIT_SLACK.as_millis() < REQUEST_TIMEOUT_MS as u128,
    "a client gives up before it is told"
);

pub(crate) fn prompt(
    core: &mut Core,
    connection: &str,
    params: &Value,
    files: Vec<PreparedAttachment>,
) -> Result<Outcome> {
    let method = method::PANE_PROMPT;
    let caller = Caller::of(core, connection, method, params)?;
    if files.is_empty() {
        return queue(core, connection, caller, params, &files).map(Outcome::Reply);
    }
    if let Some(result) = core.repeated_mutation(connection, method, params)? {
        return Ok(Outcome::Reply(result));
    }
    // What refuses the message now does so before a byte is written.
    prepare(core, connection, params, &files)?;
    let job = format!("agent.prompt_files:{connection}");
    if !core.background.accepts(&job) {
        return Err(errors::pane_busy(
            "The files of your last message are still being written",
        ));
    }
    let claim = core.agents.staging().claim(&files);
    let answer = Answer::default();
    let end = answer.clone();
    let wait = core.hooks.prompt_files_wait().unwrap_or(FILES_WAIT);
    let (hooks, params, client) = (
        Arc::clone(&core.hooks),
        params.clone(),
        connection.to_owned(),
    );
    core.background.run_alone(&job);
    core.spawn_prompt_background(
        job.clone(),
        move || {
            hooks.before_disk_work(method::PANE_PROMPT);
            let found = files.into_iter().map(PreparedAttachment::found);
            let stored = found
                .collect::<Result<Vec<_>>>()
                .and_then(|files| claim.write(&files).map(|()| files));
            match stored {
                Ok(files) => Ok((claim, files)),
                Err(error) => {
                    claim.discard();
                    Err(error)
                }
            }
        },
        move |core, written| {
            let result = written.and_then(|(claim, files)| {
                settle(core, &client, caller, &params, &files, claim, &end)
            });
            end.give(result);
            Ok(())
        },
        |_| true,
    )?;
    let Some(done) = core.background.done_of(&job) else {
        return answered(&answer);
    };
    // The requests behind it on the connection wait: a second message comes after the first.
    Ok(Outcome::Offload(Offload::new(
        "The files of the message took too long",
        wait + job_answer::WAIT_SLACK,
        move || Ok(done.wait(wait)),
        move |core, _| {
            core.apply_background();
            answered(&answer)
        },
    )))
}

fn answered(answer: &Answer) -> Result<Outcome> {
    let late = || {
        answer.give(Err(errors::internal(
            "The files of the message could not be stored in time; it was not sent",
        )));
        answer.given()
    };
    let given = answer.given().or_else(late);
    given
        .ok_or_else(|| errors::internal("The message was not answered"))?
        .map(Outcome::Reply)
}

/// The files are on the disk: queues the message, unless it was refused meanwhile or is now.
fn settle(
    core: &mut Core,
    connection: &str,
    caller: Caller,
    params: &Value,
    files: &[PreparedAttachment],
    claim: Claim,
    answer: &Answer,
) -> Result<Value> {
    let result = answer
        .given()
        .unwrap_or_else(|| queue(core, connection, caller, params, files));
    if result.is_ok() {
        claim.keep();
        return result;
    }
    let job = format!("agent.prompt_files.discard:{}", Uuid::new_v4());
    core.background.run_alone(&job);
    let started = core.spawn_background(
        job,
        move || {
            claim.discard();
            Ok(())
        },
        |_, discarded| discarded,
    );
    if let Err(error) = started {
        soyeht_platform::log::failure("engine.attachment_discard_failed", &error);
    }
    result
}

fn queue(
    core: &mut Core,
    connection: &str,
    caller: Caller,
    params: &Value,
    files: &[PreparedAttachment],
) -> Result<Value> {
    let (saved, state, changes, result) = prepare(core, connection, params, files)?;
    let mutation = core.commit_agent_as(saved, state, changes, Some(caller), result)?;
    if !mutation.repeated && origin_of(params)? == PromptOrigin::Human {
        let pane = errors::param_str(params, "paneId")?;
        super::draft::set_client_draft(core, connection, pane, false, 0);
    }
    Ok(mutation.result)
}

/// The pane with the message in its queue, or why it takes none.
fn prepare(
    core: &Core,
    connection: &str,
    params: &Value,
    files: &[PreparedAttachment],
) -> Result<(StoredPane, State, Changes, Value)> {
    let pane = errors::param_str(params, "paneId")?;
    let mut state = core.agent_state(pane)?;
    let saved = core.pane(pane)?.stored.clone();
    crate::moves::refuse_busy_for(method::PANE_PROMPT, &saved.pane)?;
    if state.harness_switch.is_some() {
        return Err(errors::pane_busy("Harness switch is still pending"));
    }
    let mut changes = Changes {
        clear_attention: state.phase != Phase::Faulted,
        ..Changes::default()
    };
    let origin = origin_of(params)?;
    if origin == PromptOrigin::Human {
        // Sending the composer's text ends this client's draft in the same
        // commit, so held agent messages follow it, never precede it.
        state.draft_until_ms = super::draft::other_until(core, connection, pane, core.now_ms());
    }
    let attachments: Vec<PromptAttachment> =
        files.iter().map(|file| file.attachment.clone()).collect();
    let prompt = state.enqueue_with_attachments(
        errors::param_str(params, "text")?.into(),
        origin,
        core.timestamp(),
        (!attachments.is_empty()).then_some(attachments),
    )?;
    // Clients learn of it, and a pane that waits for sign-in reacts to a prompt of the person.
    let event = queued(pane, &state, core.now_ms(), None)?;
    changes.events.push(event);
    super::sign_in::prompt_arrived(&mut state, &saved, &mut changes, &prompt.origin)?;
    let result = json!({"promptId":prompt.prompt_id,"queued":true});
    Ok((saved, state, changes, result))
}

fn origin_of(params: &Value) -> Result<PromptOrigin> {
    params
        .get("origin")
        .map(|value| {
            serde_json::from_value(value.clone())
                .map_err(|_| errors::invalid("Prompt origin is invalid"))
        })
        .transpose()
        .map(|origin| origin.unwrap_or(PromptOrigin::Human))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{agents::attachments::tests::sent_file, test_panes};

    const PANE: &str = "agent-pane";

    /// The files of a message are on the disk, and its request was told `answer` meanwhile. What the
    /// job then makes of it, whether the file is still there, and how many messages are queued.
    fn settled_after(answer: &Answer) -> (Result<Value>, bool, usize) {
        let (mut core, directory) = test_panes::core_with_workspace("workspace");
        test_panes::insert_agent_pane(&mut core, &directory, PANE, "workspace");
        let (connection, _receiver) = test_panes::handshaken_connection(&mut core);
        core.background = crate::offload::Background::inline();
        let path = directory.join("prompt-attachments/digest/notes.md");
        let files = [sent_file(&path, b"notes")];
        let params = json!({"paneId":PANE,"text":"read this","idempotencyKey":"notes"});
        let caller = Caller::of(&core, &connection, method::PANE_PROMPT, &params).unwrap();
        let claim = core.agents.staging().claim(&files);
        claim.write(&files).unwrap();

        let result = settle(
            &mut core,
            &connection,
            caller,
            &params,
            &files,
            claim,
            answer,
        );

        let queued = core.agent_state(PANE).unwrap().queue.len();
        let there = path.exists();
        crate::test_paths::remove_after(core, directory);
        (result, there, queued)
    }

    #[test]
    fn a_message_whose_files_come_in_time_is_queued_with_them() {
        let (result, there, queued) = settled_after(&Answer::default());
        assert_eq!(result.unwrap()["queued"], true);
        assert!(there);
        assert_eq!(queued, 1);
    }

    #[test]
    fn a_message_refused_for_the_time_it_took_is_not_sent_when_its_files_come() {
        let answer = Answer::default();
        assert!(answered(&answer).is_err(), "the wait ran out");
        let (result, there, queued) = settled_after(&answer);
        assert!(result.is_err());
        assert!(!there, "nothing of it stays on the disk");
        assert_eq!(queued, 0);
    }

    #[test]
    fn a_message_to_a_stopped_agent_is_queued_without_clearing_its_stopped_notice() {
        let (mut core, directory) = test_panes::core_with_agent(&[]);
        let (connection, _receiver) = test_panes::handshaken_connection(&mut core);
        let ready_params = json!({"paneId":"agent","text":"hello","idempotencyKey":"while-ready"});
        let (_, _, ready_changes, _) = prepare(&core, &connection, &ready_params, &[]).unwrap();
        assert!(ready_changes.clear_attention);

        core.fail_agent("agent", "The agent crashed").unwrap();
        let params = json!({"paneId":"agent","text":"retry later","idempotencyKey":"after-stop"});
        let (_, _, stopped_changes, _) = prepare(&core, &connection, &params, &[]).unwrap();
        assert!(!stopped_changes.clear_attention);

        let outcome = prompt(&mut core, &connection, &params, Vec::new()).unwrap();
        assert!(matches!(outcome, Outcome::Reply(reply) if reply["queued"] == true));
        assert_eq!(core.agent_state("agent").unwrap().queue.len(), 1);
        crate::test_paths::remove_after(core, directory);
    }
}
