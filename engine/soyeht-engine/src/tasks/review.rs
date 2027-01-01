//! Durable execution of the independent contract-drift reviewer.

use super::{
    apply_complete, apply_review_return,
    drift::{DriftDecision, DriftFinding, evaluate_review, parse_findings},
    events,
    review_request::ReviewRequest,
    revision::RevisionSnapshot,
};
use crate::{
    agents::{methods::queued, state::State},
    core::Core,
    errors::{self, Result},
    model::{RunningPane, StoredPane},
    ports::StorePort,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use soyeht_protocol::{
    AttemptResult, Comment, PaneState, PromptOrigin, Task, TaskCompleteParams, TaskMove, TaskState,
    TranscriptKind, TranscriptRole, limits, method,
};
use soyeht_store::{
    agents,
    database::Change,
    tasks::{ReviewStage, TaskReviewRecord, UnresolvedTaskReview},
};
use uuid::Uuid;

mod start;

pub(crate) use start::review_repository;
use start::{PreparedReviewer, persist_review_start, prepare_reviewer, review_start_events};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompletionProposal {
    pub summary: String,
    pub contract_changes: Vec<soyeht_protocol::ContractChange>,
    pub out_of_scope_edits: Vec<soyeht_protocol::OutOfScopeEdit>,
}

impl CompletionProposal {
    fn parameters(&self, task: &Task) -> TaskCompleteParams {
        TaskCompleteParams {
            workspace_id: task.workspace_id.clone(),
            task_id: task.task_id.clone(),
            summary: self.summary.clone(),
            contract_changes: self.contract_changes.clone(),
            out_of_scope_edits: self.out_of_scope_edits.clone(),
            pane_id: task.owner_pane_id.clone(),
            session_generation: None,
            attempt: Some(task.current_attempt),
            idempotency_key: "review-resolution".into(),
        }
    }
}

impl From<&TaskCompleteParams> for CompletionProposal {
    fn from(value: &TaskCompleteParams) -> Self {
        Self {
            summary: value.summary.clone(),
            contract_changes: value.contract_changes.clone(),
            out_of_scope_edits: value.out_of_scope_edits.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReviewCheckpoint {
    pub executor_pane_id: String,
    pub prompt_id: String,
    pub revision: RevisionSnapshot,
    pub completion: Option<CompletionProposal>,
    pub findings: Option<Vec<DriftFinding>>,
    pub decision: Option<DriftDecision>,
    /// Why the reviewer could not give an answer, when its pane stopped: the cause the executor
    /// is told, so a reviewer that never ran is not read as a fault of the change.
    #[serde(default)]
    pub reviewer_stopped: Option<String>,
}

impl Core {
    pub(crate) fn begin_task_review(
        &mut self,
        connection: &str,
        raw: &Value,
        request: ReviewRequest,
        revision: RevisionSnapshot,
    ) -> Result<Value> {
        let ReviewRequest {
            current,
            updated,
            actor,
            reason,
            repository: _,
        } = request;
        let existing = self.inactive_task_review(&current)?;
        let prepared = prepare_reviewer(self, &current, revision)?;
        let movement = TaskMove {
            actor,
            from: current.state.clone(),
            to: updated.state.clone(),
            reason,
            at: self.timestamp(),
        };
        let expected_task = current.version;
        let prior_version = existing.as_ref().map(|item| item.version);
        let result = json!({"task":updated});
        let mut start_events = review_start_events(&updated, &movement, &prepared.saved)?;
        let mutation = self.mutate(connection, method::TASK_REQUEST_REVIEW, raw, |change| {
            let cleared = persist_review_start(
                change,
                &current,
                &updated,
                expected_task,
                &movement,
                &prepared,
                prior_version,
            )?;
            start_events.extend(cleared);
            Ok((result, start_events))
        })?;
        if !mutation.repeated {
            self.install_reviewer(prepared)?;
        }
        Ok(mutation.result)
    }

    pub(crate) fn record_completion_proposal(
        &mut self,
        connection: &str,
        raw: &Value,
        current: &Task,
        params: &TaskCompleteParams,
    ) -> Result<Value> {
        let _ = apply_complete(current, params)?;
        let mut review: TaskReviewRecord<ReviewCheckpoint> = self
            .store
            .task_review(
                &current.workspace_id,
                &current.task_id,
                current.current_attempt,
            )
            .map_err(errors::storage)?
            .ok_or_else(|| errors::transition_refused("Task has no active reviewer"))?;
        if review.stage == ReviewStage::Resolved {
            return Err(errors::transition_refused(
                "Task review is already resolved",
            ));
        }
        checkpoint_completion(&mut review, params)?;
        let expected = review.version;
        let stage = review.stage;
        let checkpoint = review.payload;
        let workspace = current.workspace_id.clone();
        let task_id = current.task_id.clone();
        let attempt = current.current_attempt;
        let task = current.clone();
        let mutation = self.mutate(connection, method::TASK_COMPLETE, raw, move |change| {
            change.replace_task_review(
                &workspace,
                &task_id,
                attempt,
                expected,
                stage,
                &checkpoint,
            )?;
            Ok((json!({"task":task}), Vec::new()))
        })?;
        Ok(mutation.result)
    }

    pub(crate) fn advance_task_reviews(&mut self) -> Result<()> {
        let reviews: Vec<UnresolvedTaskReview<ReviewCheckpoint>> = self
            .store
            .unresolved_task_reviews()
            .map_err(errors::storage)?;
        for review in reviews {
            let key = format!(
                "task_review:{}:{}:{}",
                review.workspace_id, review.task_id, review.attempt
            );
            let advanced = self.advance_task_review(&review);
            self.background.report(&key, &advanced);
        }
        Ok(())
    }

    fn advance_task_review(
        &mut self,
        review: &UnresolvedTaskReview<ReviewCheckpoint>,
    ) -> Result<()> {
        let task = self
            .store
            .task(&review.workspace_id, &review.task_id)
            .map_err(errors::storage)?
            .ok_or_else(|| errors::not_found("Reviewed task disappeared"))?;
        if review.record.stage == ReviewStage::PromptAccepted
            && self.reviewer_finished(&review.record)
        {
            self.classify_review(review)?;
        }
        self.resolve_ready_review(&task, review.attempt)
    }

    fn install_reviewer(&mut self, prepared: PreparedReviewer) -> Result<()> {
        let id = prepared.saved.pane.pane_id.clone();
        self.panes.insert(
            id.clone(),
            RunningPane {
                stored: prepared.saved,
                screen: prepared.screen,
            },
        );
        self.agents.track(id.clone(), prepared.state);
        let spawned = self.spawn(&id);
        self.spawn_begun(&id, spawned);
        Ok(())
    }

    fn reviewer_finished(&self, review: &TaskReviewRecord<ReviewCheckpoint>) -> bool {
        let pane = self.panes.get(&review.reviewer_pane_id);
        let state = self.agents.get(&review.reviewer_pane_id);
        match (pane, state) {
            (Some(pane), Some(state)) if !pane.stored.closed => {
                (pane.stored.pane.state == PaneState::Idle && state.state.has_finished_turn)
                    || pane.stored.pane.state == PaneState::Dead
            }
            _ => true,
        }
    }

    fn classify_review(&mut self, review: &UnresolvedTaskReview<ReviewCheckpoint>) -> Result<()> {
        let mut checkpoint = review.record.payload.clone();
        checkpoint.findings =
            Some(self.review_findings(&review.record.reviewer_pane_id, &checkpoint.prompt_id)?);
        checkpoint.reviewer_stopped = self.reviewer_stopped(&review.record.reviewer_pane_id);
        let workspace = review.workspace_id.clone();
        let task = review.task_id.clone();
        let attempt = review.attempt;
        let version = review.record.version;
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine-review",
            &format!("classify:{workspace}:{task}:{attempt}:{version}"),
            "task-review-classification",
            |change| {
                change.replace_task_review(
                    &workspace,
                    &task,
                    attempt,
                    version,
                    ReviewStage::Classified,
                    &checkpoint,
                )?;
                Ok((json!({}), Vec::new()))
            },
        )
        .map_err(errors::storage)?;
        self.publish(&mutation.events)
    }

    /// Why the reviewer's pane stopped, when it did: the reason the engine gave it, or that its
    /// pane was closed or is gone.
    fn reviewer_stopped(&self, pane: &str) -> Option<String> {
        match self.panes.get(pane).map(|pane| &pane.stored) {
            Some(pane) if !pane.closed => {
                (pane.pane.state == PaneState::Dead).then(|| pane.pane.phrase.clone())
            }
            _ => Some("its pane was closed".into()),
        }
    }

    fn review_findings(&self, pane: &str, prompt: &str) -> Result<Vec<DriftFinding>> {
        let mut before = None;
        let mut messages = Vec::new();
        loop {
            let page = self
                .store
                .agent_transcript(pane, before, limits::TRANSCRIPT_PAGE_MESSAGES)
                .map_err(errors::storage)?;
            messages.extend(page.items.into_iter().filter(|item| {
                item.prompt_id.as_deref() == Some(prompt)
                    && item.role == TranscriptRole::Assistant
                    && item.kind == TranscriptKind::Message
                    && item.complete
            }));
            let Some(cursor) = page.next_cursor else {
                break;
            };
            before = Some(
                cursor
                    .parse()
                    .map_err(|_| errors::internal("Stored transcript cursor is invalid"))?,
            );
        }
        let mut ordered = messages
            .into_iter()
            .map(|item| {
                item.seq
                    .parse::<u64>()
                    .map(|sequence| (sequence, item.text))
                    .map_err(|_| errors::internal("Stored transcript sequence is invalid"))
            })
            .collect::<Result<Vec<_>>>()?;
        ordered.sort_by_key(|(sequence, _)| *sequence);
        // The answer is the reviewer's last message: what it wrote between its reads of the files
        // is not part of it.
        let Some((_, text)) = ordered.pop() else {
            return Ok(vec![malformed_finding()]);
        };
        if text.len() > limits::JSON_BYTES {
            return Ok(vec![malformed_finding()]);
        }
        Ok(parse_findings(&text).unwrap_or_else(|| vec![malformed_finding()]))
    }

    fn resolve_ready_review(&mut self, task: &Task, attempt: u32) -> Result<()> {
        let review: TaskReviewRecord<ReviewCheckpoint> = self
            .store
            .task_review(&task.workspace_id, &task.task_id, attempt)
            .map_err(errors::storage)?
            .ok_or_else(|| errors::internal("Task review disappeared"))?;
        if review.stage != ReviewStage::Classified {
            return Ok(());
        }
        if review_obsolete(task, attempt, &review.payload) {
            return self.retire_obsolete_review(
                &task.workspace_id,
                &task.task_id,
                attempt,
                review.version,
                review.payload,
            );
        }
        if review.payload.completion.is_none() || review.payload.findings.is_none() {
            return Ok(());
        }
        self.persist_review_resolution(task.clone(), review)
    }

    fn persist_review_resolution(
        &mut self,
        task: Task,
        review: TaskReviewRecord<ReviewCheckpoint>,
    ) -> Result<()> {
        let version = review.version;
        let mut checkpoint = review.payload;
        let proposal = errors::invariant(checkpoint.completion.clone(), "Review proposal missing")?;
        let findings = errors::invariant(checkpoint.findings.as_ref(), "Review findings missing")?;
        let decision = evaluate_review(
            &checkpoint.revision,
            findings,
            &proposal.contract_changes,
            &proposal.out_of_scope_edits,
        );
        let decision = with_stop_cause(decision, checkpoint.reviewer_stopped.as_deref());
        checkpoint.decision = Some(decision.clone());
        self.apply_review_resolution(task, version, checkpoint, decision)
    }

    fn retire_obsolete_review(
        &mut self,
        workspace: &str,
        task_id: &str,
        attempt: u32,
        version: u32,
        checkpoint: ReviewCheckpoint,
    ) -> Result<()> {
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine-review",
            &format!("obsolete:{workspace}:{task_id}:{attempt}:{version}"),
            "task-review-obsolete",
            |change| {
                change.replace_task_review(
                    workspace,
                    task_id,
                    attempt,
                    version,
                    ReviewStage::Resolved,
                    &checkpoint,
                )?;
                Ok((json!({}), Vec::new()))
            },
        )
        .map_err(errors::storage)?;
        self.publish(&mutation.events)
    }

    fn apply_review_resolution(
        &mut self,
        current: Task,
        review_version: u32,
        checkpoint: ReviewCheckpoint,
        decision: DriftDecision,
    ) -> Result<()> {
        let proposal =
            errors::invariant(checkpoint.completion.as_ref(), "Review proposal missing")?;
        let params = proposal.parameters(&current);
        let updated = if decision.approved {
            apply_complete(&current, &params)?
        } else {
            apply_review_return(&current, &params)?
        };
        let attempt = if decision.approved && current.owner_pane_id.is_some() {
            let mut attempt = self.open_attempt(&current)?;
            attempt.end = Some(self.timestamp());
            attempt.result = Some(AttemptResult::Completed);
            attempt.summary = Some(proposal.summary.clone());
            Some(attempt)
        } else {
            None
        };
        let comment = review_comment(&current, &decision, &self.timestamp());
        let movement = review_movement(&current, &updated, &decision, &self.timestamp());
        let executor = (!decision.approved && current.owner_pane_id.is_some())
            .then(|| self.return_prompt(&current, &decision.comment))
            .transpose()?;
        self.commit_review_resolution(ReviewResolution {
            current,
            updated,
            attempt,
            review_version,
            checkpoint,
            comment,
            movement,
            executor,
        })
    }

    fn return_prompt(&self, task: &Task, comment: &str) -> Result<ReturnedExecutor> {
        let pane = task
            .owner_pane_id
            .as_deref()
            .ok_or_else(|| errors::internal("Returned review has no executor"))?;
        let saved = self
            .panes
            .get(pane)
            .filter(|value| !value.stored.closed)
            .ok_or_else(|| errors::internal("Returned review executor is unavailable"))?
            .stored
            .clone();
        let mut state = self.agent_state(pane)?;
        let text = super::clip::clipped(
            &format!(
                "Review returned this task. Address every line, \
                 then request review again.\n{comment}"
            ),
            limits::PROMPT_BYTES,
        );
        let prompt_id = format!(
            "{}review:{}",
            super::feedback::prompt_prefix(&task.task_id),
            Uuid::new_v4()
        );
        let prompt =
            state.enqueue_identified(prompt_id, text, PromptOrigin::Automatic, self.timestamp())?;
        Ok(ReturnedExecutor {
            saved,
            state,
            prompt,
        })
    }

    fn commit_review_resolution(&mut self, resolution: ReviewResolution) -> Result<()> {
        let key = format!(
            "resolve:{}:{}:{}:{}",
            resolution.current.workspace_id,
            resolution.current.task_id,
            resolution.current.current_attempt,
            resolution.review_version
        );
        let mut events = resolution.events();
        let executor = resolution.executor.clone();
        if let Some(ex) = &executor {
            let pane = &ex.saved.pane.pane_id;
            events.push(queued(pane, &ex.state, self.now_ms(), None)?);
        }
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine-review",
            &key,
            "task-review-resolution",
            |change| resolution.persist(change, events),
        )
        .map_err(errors::storage)?;
        self.publish(&mutation.events)?;
        if !mutation.repeated
            && let Some(executor) = executor
        {
            self.replace_agent_state(&executor.saved.pane.pane_id, executor.state)?;
        }
        Ok(())
    }
}

fn checkpoint_completion(
    review: &mut TaskReviewRecord<ReviewCheckpoint>,
    params: &TaskCompleteParams,
) -> Result<()> {
    let proposal = CompletionProposal::from(params);
    if review
        .payload
        .completion
        .as_ref()
        .is_some_and(|prior| prior != &proposal)
    {
        return Err(errors::stale_version("Completion proposal already differs"));
    }
    review.payload.completion = Some(proposal);
    Ok(())
}

#[derive(Clone)]
struct ReturnedExecutor {
    saved: StoredPane,
    state: State,
    prompt: soyeht_protocol::PromptItem,
}

struct ReviewResolution {
    current: Task,
    updated: Task,
    attempt: Option<soyeht_protocol::Attempt>,
    review_version: u32,
    checkpoint: ReviewCheckpoint,
    comment: Comment,
    movement: TaskMove,
    executor: Option<ReturnedExecutor>,
}

impl ReviewResolution {
    fn persist(
        self,
        change: &Change<'_>,
        mut events: Vec<(String, Value)>,
    ) -> soyeht_store::Result<(Value, Vec<(String, Value)>)> {
        change.replace_task(&self.updated, self.current.version)?;
        if let Some(attempt) = &self.attempt {
            change.replace_attempt(&self.current.workspace_id, &self.current.task_id, attempt)?;
        }
        change.insert_move(
            &self.current.workspace_id,
            &self.current.task_id,
            &self.movement,
        )?;
        change.insert_comment(
            &self.current.workspace_id,
            &self.current.task_id,
            &self.comment,
        )?;
        change.replace_task_review(
            &self.current.workspace_id,
            &self.current.task_id,
            self.current.current_attempt,
            self.review_version,
            ReviewStage::Resolved,
            &self.checkpoint,
        )?;
        if let Some(executor) = self.executor {
            agents::save_runtime(
                change,
                &executor.saved.pane.pane_id,
                executor.saved.pane.generation,
                &executor.state,
            )?;
            agents::enqueue_prompt(change, &executor.saved.pane.pane_id, &executor.prompt)?;
        }
        events.extend(super::blocking::clear_attention_id(
            change,
            &self.current.workspace_id,
            &super::feedback::attention_id(&self.current.task_id),
        )?);
        Ok((json!({"task":self.updated}), events))
    }

    fn events(&self) -> Vec<(String, Value)> {
        vec![
            events::moved(&self.updated, &self.movement),
            events::commented(&self.updated, &self.comment),
            events::updated(&self.updated),
            events::phrase_changed(&self.updated),
        ]
    }
}

fn review_comment(task: &Task, decision: &DriftDecision, at: &str) -> Comment {
    Comment {
        comment_id: Uuid::new_v4().to_string(),
        task_id: task.task_id.clone(),
        author: "reviewer".into(),
        text: decision.comment.clone(),
        at: at.into(),
    }
}

fn review_movement(task: &Task, updated: &Task, decision: &DriftDecision, at: &str) -> TaskMove {
    TaskMove {
        actor: "reviewer".into(),
        from: task.state.clone(),
        to: updated.state.clone(),
        reason: if decision.approved {
            "contract-drift review approved"
        } else {
            "contract-drift review returned the task"
        }
        .into(),
        at: at.into(),
    }
}

/// A returned `decision` with the cause the reviewer's pane stopped for, if it did, ahead of the lines: the
/// executor cannot fix a reviewer that did not run, and should not try.
fn with_stop_cause(mut decision: DriftDecision, stopped: Option<&str>) -> DriftDecision {
    if let Some(cause) = stopped.filter(|_| !decision.approved) {
        decision.comment = format!(
            "The reviewer could not run: {cause}. This is not a fault of your change.\n{}",
            decision.comment
        );
    }
    decision
}

fn review_obsolete(task: &Task, attempt: u32, checkpoint: &ReviewCheckpoint) -> bool {
    let owner_ok = match task.owner_pane_id.as_deref() {
        Some(pane) => pane == checkpoint.executor_pane_id,
        None => checkpoint.completion.is_some(),
    };
    task.state != TaskState::InReview || task.current_attempt != attempt || !owner_ok
}

fn malformed_finding() -> DriftFinding {
    DriftFinding {
        path: "reviewer".into(),
        name: "malformed_submission".into(),
        kind: super::revision::SurfaceKind::PublicFunction,
        label: soyeht_protocol::DriftLabel::Incomplete,
    }
}

#[cfg(test)]
mod reviewer_mode_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        tasks::{
            revision::{ChangedSurface, SurfaceKind},
            rules::tests::{attempt_fixture, task_fixture},
        },
        test_panes::{core_with_workspace, insert_agent_pane},
    };
    use soyeht_protocol::{DriftLabel, TaskCheckState, TaskReviewState};

    pub(super) fn proposal() -> Option<CompletionProposal> {
        Some(CompletionProposal {
            summary: "done".into(),
            contract_changes: Vec::new(),
            out_of_scope_edits: Vec::new(),
        })
    }

    pub(super) fn seed_review(
        change: &Change<'_>,
        id: &str,
        state: TaskState,
        pane: &str,
        stage: ReviewStage,
        surfaces: Vec<ChangedSurface>,
        completion: Option<CompletionProposal>,
    ) {
        let mut task = task_fixture(state);
        task.workspace_id = "ws".into();
        task.task_id = id.into();
        task.owner_pane_id = Some(pane.into());
        change.insert_task(&task).unwrap();
        change
            .insert_attempt("ws", id, &attempt_fixture(&task))
            .unwrap();
        let findings: Vec<_> = surfaces
            .iter()
            .map(|surface| DriftFinding {
                path: surface.path.clone(),
                name: surface.name.clone(),
                kind: surface.kind.clone(),
                label: DriftLabel::Incomplete,
            })
            .collect();
        let checkpoint = ReviewCheckpoint {
            executor_pane_id: pane.into(),
            prompt_id: format!("p-{id}"),
            revision: RevisionSnapshot {
                head: "abc123".into(),
                check_state: TaskCheckState::Green,
                review_state: TaskReviewState::AwaitingPerson,
                summary: "ready".into(),
                log_tail: String::new(),
                fingerprint: format!("fp-{id}"),
                changed_paths: vec!["src/lib.rs".into()],
                changed_surfaces: surfaces,
            },
            completion,
            findings: Some(findings),
            decision: None,
            reviewer_stopped: None,
        };
        change
            .insert_task_review("ws", id, task.current_attempt, "rev", &checkpoint)
            .unwrap();
        change
            .replace_task_review("ws", id, task.current_attempt, 1, stage, &checkpoint)
            .unwrap();
    }

    #[test]
    fn returned_reviews_clip_prompts_isolate_failures_and_retire_obsolete_rows() {
        let (mut core, directory) = core_with_workspace("ws");
        for pane in ["pane-1", "pane-2"] {
            insert_agent_pane(&mut core, &directory, pane, "ws");
        }
        // Fill pane-1's queue so A-1 cannot deliver its returned review yet.
        let busy = &mut core.agents.get_mut("pane-1").unwrap().state;
        for n in 0..limits::PROMPT_QUEUE_COUNT {
            busy.enqueue(format!("wait {n}"), PromptOrigin::Human, "now".into())
                .unwrap();
        }
        let many: Vec<_> = (0..900)
            .map(|n| ChangedSurface {
                path: "engine/src/long_module_name_for_drift.rs".into(),
                name: format!("public_function_{n}"),
                kind: SurfaceKind::PublicFunction,
                patch: "+x".into(),
            })
            .collect();
        StorePort::mutate(&mut core.store, "test", "rev", "seed-reviews", |change| {
            let one = vec![many[0].clone()];
            seed_review(
                change,
                "A-1",
                TaskState::InReview,
                "pane-1",
                ReviewStage::Classified,
                one,
                proposal(),
            );
            seed_review(
                change,
                "A-2",
                TaskState::InReview,
                "pane-2",
                ReviewStage::Classified,
                many,
                proposal(),
            );
            seed_review(
                change,
                "A-3",
                TaskState::Cancelled,
                "pane-2",
                ReviewStage::Classified,
                Vec::new(),
                None,
            );
            Ok((json!({}), Vec::new()))
        })
        .unwrap();

        core.advance_task_reviews().unwrap();

        // A-1 failed (full queue), yet A-2 resolved with a clipped prompt and A-3 retired.
        let r1: TaskReviewRecord<ReviewCheckpoint> =
            core.store.task_review("ws", "A-1", 2).unwrap().unwrap();
        assert_eq!(r1.stage, ReviewStage::Classified);
        let r2: TaskReviewRecord<ReviewCheckpoint> =
            core.store.task_review("ws", "A-2", 2).unwrap().unwrap();
        assert_eq!(r2.stage, ReviewStage::Resolved);
        let prompt = &core.agents.agent("pane-2").state.queue[0];
        assert!(prompt.text.len() <= limits::PROMPT_BYTES);
        assert!(prompt.text.ends_with(super::super::clip::TRUNCATED));
        let r3: TaskReviewRecord<ReviewCheckpoint> =
            core.store.task_review("ws", "A-3", 2).unwrap().unwrap();
        assert_eq!(r3.stage, ReviewStage::Resolved);

        // Once pane-1 has room, A-1 resolves on the next tick.
        let first = core.agents.agent("pane-1").state.queue[0].prompt_id.clone();
        core.agents
            .get_mut("pane-1")
            .unwrap()
            .state
            .remove(&first)
            .unwrap();
        core.advance_task_reviews().unwrap();
        let r1: TaskReviewRecord<ReviewCheckpoint> =
            core.store.task_review("ws", "A-1", 2).unwrap().unwrap();
        assert_eq!(r1.stage, ReviewStage::Resolved);
        crate::test_paths::remove_after(core, directory);
    }
}
