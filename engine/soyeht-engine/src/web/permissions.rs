mod rules;

pub(super) use rules::url_host;

use super::host::WebWaiter;
use crate::{
    agents::questions::QUESTION_TIMEOUT_MS,
    core::{Core, write_pane},
    errors::{self, Result},
    model,
    ports::StorePort,
    tasks::ports::TaskStorePort,
};
use rules::{
    command_domain, decision_by_text, evaluate_presentation, page_changed_error, pane_host,
    permission_answer, permission_decision, permission_events, permission_options,
    permission_title, session_access, waiter_matches_site,
};
use serde_json::{Value, json};
use soyeht_platform::log;
use soyeht_protocol::{
    Actor, DecisionBy, PaneMode, PanePermissionAnswerParams, PanePermissionAnswerResult,
    PermissionRequest, PermissionRequestKind, PermissionResult, Role, RpcError, WebCommandKind,
    WebCommandParams, WebSessionState, event, method,
};
use soyeht_store::web::{WebPermissionRequest, WebSessionGrant, WebSessionGrantScope};
use uuid::Uuid;

const INTERNAL_ACCESS_KEY: &str = "_soyehtAccess";

#[derive(Clone)]
enum SessionAccess {
    Human,
    Incognito,
    Probe,
    Granted,
}

#[derive(Clone)]
pub(super) struct WebPermission {
    agent: bool,
    domain: String,
    task_id: Option<String>,
    session: SessionAccess,
    evaluation: bool,
    /// The engine's own command, which is no act of a person (`_soyehtAccess.background`).
    background: bool,
    pub(super) request_id: Option<String>,
    pub(super) expires_ms: Option<i64>,
}

enum PermissionDecision {
    Allowed,
    Denied,
    Pending(Box<WebPermissionRequest>),
}

impl WebPermission {
    /// The engine's own command (a reload of a project page after its file changed): no agent, no
    /// session to ask about, and no act of a person, so no host selects the pane or moves focus
    /// for it.
    pub(super) fn background() -> Self {
        Self {
            agent: false,
            domain: String::new(),
            task_id: None,
            session: SessionAccess::Human,
            evaluation: false,
            background: true,
            request_id: None,
            expires_ms: None,
        }
    }

    pub(super) fn driving_domain(&self) -> Option<&str> {
        self.agent.then_some(self.domain.as_str())
    }

    pub(super) fn apply_to(&self, params: &mut WebCommandParams) -> Result<()> {
        let args = params
            .args
            .as_object_mut()
            .ok_or_else(|| errors::invalid("Web command arguments must be an object"))?;
        let session = match self.session {
            SessionAccess::Human => "human",
            SessionAccess::Incognito => "incognito",
            SessionAccess::Probe => "probe",
            SessionAccess::Granted => "granted",
        };
        let mut access = json!({"session":session,"evaluation":self.evaluation});
        if self.background {
            access["background"] = json!(true);
        }
        if self.agent && params.command != WebCommandKind::Navigate && !self.domain.is_empty() {
            access["site"] = json!(self.domain);
        }
        args.insert(INTERNAL_ACCESS_KEY.into(), access);
        Ok(())
    }
}

/// What a caller whose pane was closed is told of the command it waited for.
const NOT_AWAITED: &str = "Bound agent pane is unavailable";

impl Core {
    pub(super) fn bound_web_workspace(&self, actor: &Actor) -> Result<Option<String>> {
        if !matches!(actor.role, Role::Agent | Role::Chief) {
            return Ok(None);
        }
        let pane_id = actor
            .pane_id
            .as_deref()
            .ok_or_else(|| errors::unauthorized("Agent binding has no pane identity"))?;
        let pane = self
            .panes
            .get(pane_id)
            .filter(|pane| !pane.stored.closed && pane.stored.pane.mode == PaneMode::Agent)
            .ok_or_else(|| errors::unauthorized("Bound agent pane is unavailable"))?;
        Ok(Some(pane.stored.pane.workspace_id.clone()))
    }

    pub(super) fn authorize_web_workspace(&self, actor: &Actor, workspace_id: &str) -> Result<()> {
        if self
            .bound_web_workspace(actor)?
            .is_some_and(|bound| bound != workspace_id)
        {
            return Err(errors::forbidden_role(
                "Bound agents may use web panes only in their workspace",
            ));
        }
        Ok(())
    }

    pub(super) fn web_permission_plan(
        &mut self,
        caller: &str,
        method: &str,
        params: &WebCommandParams,
    ) -> Result<WebPermission> {
        let actor = self
            .clients
            .get(caller)
            .and_then(|client| client.actor.clone())
            .ok_or_else(|| errors::unauthorized("Web command caller is disconnected"))?;
        let pane = self
            .panes
            .get(&params.pane_id)
            .filter(|running| !running.stored.closed)
            .ok_or_else(|| errors::not_found("Web pane not found"))?;
        self.authorize_web_workspace(&actor, &pane.stored.pane.workspace_id)?;
        let agent = matches!(actor.role, Role::Agent | Role::Chief);
        // A project page is sandboxed and stays on its own origin: it has no session to ask about.
        let project_page =
            pane.stored.pane.project_path.is_some() && self.web.pages.is_serving(&params.pane_id);
        let current_url = self.current_web_url(&params.pane_id);
        let domain = if agent {
            command_domain(params, current_url.as_deref())?
        } else {
            String::new()
        };
        let task_id = self.web_task_id(actor.pane_id.as_deref())?;
        let incognito = pane.stored.pane.incognito == Some(true);
        let granted = agent
            && !incognito
            && !project_page
            && StorePort::web_session_grant(
                &self.store,
                &pane.stored.pane.workspace_id,
                &domain,
                task_id.as_deref(),
            )
            .map_err(errors::storage)?
            .is_some();
        let mut permission = WebPermission {
            agent,
            domain,
            task_id,
            session: session_access(agent, incognito, granted || project_page),
            evaluation: !agent && method == method::WEB_EVALUATE,
            background: false,
            request_id: None,
            expires_ms: None,
        };
        if agent && method == method::WEB_EVALUATE {
            self.apply_permission_decision(
                &mut permission,
                params,
                PermissionRequestKind::WebEvaluate,
            )?;
        }
        Ok(permission)
    }

    fn web_task_id(&self, agent_pane: Option<&str>) -> Result<Option<String>> {
        agent_pane
            .map(|pane| TaskStorePort::active_task_for_pane(&self.store, pane))
            .transpose()
            .map_err(errors::storage)
            .map(|task| task.flatten().map(|task| task.task_id))
    }

    fn apply_permission_decision(
        &mut self,
        permission: &mut WebPermission,
        params: &WebCommandParams,
        kind: PermissionRequestKind,
    ) -> Result<()> {
        match self.ensure_web_permission(permission, params, kind)? {
            PermissionDecision::Allowed => permission.evaluation = true,
            PermissionDecision::Denied => {
                return Err(errors::unauthorized("Web permission was denied"));
            }
            PermissionDecision::Pending(request) => {
                permission.request_id = Some(request.request_id);
                permission.expires_ms = Some(request.expires_ms);
            }
        }
        Ok(())
    }

    fn ensure_web_permission(
        &mut self,
        permission: &WebPermission,
        params: &WebCommandParams,
        kind: PermissionRequestKind,
    ) -> Result<PermissionDecision> {
        if kind == PermissionRequestKind::WebEvaluate {
            let pending = self.web_waiters.values().any(|waiter| {
                waiter.pane_id == params.pane_id
                    && waiter.command == WebCommandKind::Evaluate
                    && waiter.permission.request_id.is_some()
            });
            if pending {
                return Err(errors::pane_busy(
                    "Another page code permission is already pending for this pane",
                ));
            }
        } else {
            let workspace_id = self.pane(&params.pane_id)?.stored.pane.workspace_id.clone();
            let existing = StorePort::open_web_session_permissions_for_site(
                &self.store,
                &workspace_id,
                &permission.domain,
            )
            .map_err(errors::storage)?
            .into_iter()
            .find(|request| request.pane_id == params.pane_id);
            if let Some(request) = existing {
                return Ok(permission_decision(request));
            }
        }
        let request = self.new_web_permission(permission, params, kind)?;
        self.persist_web_permission(&request)?;
        Ok(PermissionDecision::Pending(Box::new(request)))
    }

    fn new_web_permission(
        &self,
        permission: &WebPermission,
        params: &WebCommandParams,
        kind: PermissionRequestKind,
    ) -> Result<WebPermissionRequest> {
        let pane = &self.pane(&params.pane_id)?.stored.pane;
        let expires_ms = self.now_ms().saturating_add(QUESTION_TIMEOUT_MS);
        let expires_at = chrono::DateTime::from_timestamp_millis(expires_ms)
            .ok_or_else(|| errors::internal("Permission deadline is outside timestamp range"))?
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let request_id = Uuid::new_v4().to_string();
        let presentation = if kind == PermissionRequestKind::WebEvaluate {
            evaluate_presentation(params)?
        } else {
            None
        };
        let public = PermissionRequest {
            request_id: request_id.clone(),
            pane_id: params.pane_id.clone(),
            generation: pane.generation,
            prompt_id: request_id.clone(),
            title: permission_title(&kind).into(),
            detail: permission.domain.clone(),
            presentation,
            options: permission_options(&kind, permission.task_id.is_some()),
            expires_at,
            kind: Some(kind.clone()),
            domain: Some(permission.domain.clone()),
        };
        Ok(WebPermissionRequest {
            request_id,
            pane_id: params.pane_id.clone(),
            workspace_id: pane.workspace_id.clone(),
            generation: pane.generation,
            task_id: permission.task_id.clone(),
            kind,
            domain: permission.domain.clone(),
            public,
            expires_ms,
            result: None,
        })
    }

    fn persist_web_permission(&mut self, request: &WebPermissionRequest) -> Result<()> {
        let mut saved = self.pane(&request.pane_id)?.stored.clone();
        if request.kind == PermissionRequestKind::WebSession {
            saved.pane.web_session = Some(WebSessionState::PermissionRequired);
        }
        let public = serde_json::to_value(&request.public)
            .map_err(|_| errors::internal("Permission serialization failed"))?;
        let mut events = vec![(event::PANE_PERMISSION_REQUESTED.into(), public)];
        if request.kind == PermissionRequestKind::WebSession {
            events.push(model::pane_updated(&saved.pane)?);
        }
        let request_for_write = request.clone();
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine",
            &format!("web-permission-open:{}", request.request_id),
            "web.permission.open",
            |change| {
                change.save_web_permission_request(&request_for_write)?;
                write_pane(change, &saved)?;
                Ok((json!({}), events))
            },
        )
        .map_err(errors::storage)?;
        if request.kind == PermissionRequestKind::WebSession {
            self.panes
                .get_mut(&request.pane_id)
                .ok_or_else(|| errors::internal("Web pane disappeared"))?
                .stored = saved;
        }
        self.publish(&mutation.events)
    }

    pub(super) fn web_session_required(&mut self, waiter_id: &str) -> Result<()> {
        let mut waiter = self
            .web_waiters
            .remove(waiter_id)
            .ok_or_else(|| errors::invalid("Unknown web command response"))?;
        self.finish_web_driving(&waiter)?;
        waiter.driving = false;
        if !waiter.permission.agent || !matches!(waiter.permission.session, SessionAccess::Probe) {
            self.web_waiters.insert(waiter_id.into(), waiter);
            return Err(errors::invalid("Unexpected web session probe response"));
        }
        if !self.is_awaited(&waiter) {
            return self.reject_removed_waiter(waiter, NOT_AWAITED);
        }
        // The person may have allowed the site while this call was asking the page.
        let granted = self.pane(&waiter.pane_id).and_then(|pane| {
            StorePort::web_session_grant(
                &self.store,
                &pane.stored.pane.workspace_id,
                &waiter.permission.domain,
                waiter.permission.task_id.as_deref(),
            )
            .map_err(errors::storage)
        });
        let decision = match granted {
            Ok(Some(_)) => Ok(PermissionDecision::Allowed),
            Ok(None) => self.ensure_web_permission(
                &waiter.permission,
                &waiter.params,
                PermissionRequestKind::WebSession,
            ),
            Err(error) => Err(error),
        };
        let decision = match decision {
            Ok(decision) => decision,
            Err(error) => {
                self.web_waiters.insert(waiter_id.into(), waiter);
                return Err(error);
            }
        };
        match decision {
            PermissionDecision::Allowed => {
                waiter.permission.session = SessionAccess::Granted;
                self.resume_one_web_waiter(waiter_id, waiter)
            }
            PermissionDecision::Denied => {
                self.reject_removed_waiter(waiter, "Web session permission was denied")
            }
            PermissionDecision::Pending(request) => {
                waiter.host.clear();
                waiter.deadline_ms = request.expires_ms;
                waiter.permission.request_id = Some(request.request_id);
                waiter.permission.expires_ms = Some(request.expires_ms);
                self.web_waiters.insert(waiter_id.into(), waiter);
                Ok(())
            }
        }
    }

    pub(crate) fn web_permission_answer(
        &mut self,
        connection: &str,
        params: &Value,
    ) -> Result<Value> {
        let params: PanePermissionAnswerParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid web permission answer"))?;
        let request = StorePort::web_permission_request(&self.store, &params.request_id)
            .map_err(errors::storage)?
            .filter(|request| request.pane_id == params.pane_id)
            .ok_or_else(|| errors::not_found("Web permission request not found"))?;
        if let Some(result) = request.result.clone() {
            return self.repeat_web_permission_answer(connection, params, result);
        }
        self.commit_web_permission_answer(connection, params, request)
    }

    fn repeat_web_permission_answer(
        &mut self,
        connection: &str,
        params: PanePermissionAnswerParams,
        result: PanePermissionAnswerResult,
    ) -> Result<Value> {
        let raw = serde_json::to_value(&params)
            .map_err(|_| errors::internal("Permission answer serialization failed"))?;
        Ok(self
            .mutate(connection, method::PANE_PERMISSION_ANSWER, &raw, |_| {
                Ok((serde_json::to_value(result)?, Vec::new()))
            })?
            .result)
    }

    fn commit_web_permission_answer(
        &mut self,
        connection: &str,
        params: PanePermissionAnswerParams,
        request: WebPermissionRequest,
    ) -> Result<Value> {
        let now = self.now_ms();
        let by = self.web_decision_actor(connection)?;
        let (result, allowed, grant) = permission_answer(&request, &params, now, &by)?;
        let other_requests: Vec<_> = if grant == Some(WebSessionGrantScope::Workspace) {
            StorePort::open_web_session_permissions_for_site(
                &self.store,
                &request.workspace_id,
                &request.domain,
            )
            .map_err(errors::storage)?
            .into_iter()
            .filter(|other| other.request_id != request.request_id && other.expires_ms > now)
            .collect()
        } else {
            Vec::new()
        };
        let mut excluding = vec![request.request_id.clone()];
        excluding.extend(other_requests.iter().map(|other| other.request_id.clone()));
        let saved = self.permission_pane_state(&request, allowed, &excluding)?;
        let result_value = serde_json::to_value(&result)
            .map_err(|_| errors::internal("Permission result serialization failed"))?;
        let mut events = permission_events(&request, &saved, &result)?;
        let mut extras = Vec::new();
        for other in other_requests {
            let other_result = PanePermissionAnswerResult {
                request_id: other.request_id.clone(),
                result: PermissionResult::Selected,
                option_id: Some("workspace".into()),
                by: by.clone(),
            };
            let other_saved = self.permission_pane_state(&other, true, &excluding)?;
            events.extend(permission_events(&other, &other_saved, &other_result)?);
            extras.push((other, other_result, other_saved));
        }
        let grant = grant.map(|scope| WebSessionGrant {
            workspace_id: request.workspace_id.clone(),
            domain: request.domain.clone(),
            scope,
            granted_by: decision_by_text(&by).into(),
            created_ms: now,
        });
        let raw = serde_json::to_value(&params)
            .map_err(|_| errors::internal("Permission answer serialization failed"))?;
        let request_id = request.request_id.clone();
        let mutation = self.mutate(connection, method::PANE_PERMISSION_ANSWER, &raw, |change| {
            if !change.answer_web_permission(&request_id, &result)? {
                return Err(soyeht_store::database::Error::InvalidWebPermission);
            }
            if let Some(grant) = &grant {
                change.save_web_session_grant(grant)?;
            }
            write_pane(change, &saved)?;
            for (other, other_result, other_saved) in &extras {
                change.answer_web_permission(&other.request_id, other_result)?;
                write_pane(change, other_saved)?;
            }
            Ok((result_value, events))
        })?;
        if !mutation.repeated {
            self.panes
                .get_mut(&request.pane_id)
                .ok_or_else(|| errors::internal("Web pane disappeared"))?
                .stored = saved;
            for (other, _, other_saved) in &extras {
                if let Some(running) = self.panes.get_mut(&other.pane_id) {
                    running.stored = other_saved.clone();
                }
            }
            self.resume_web_permission(&request, allowed)?;
            for (other, _, _) in extras {
                self.resume_web_permission(&other, true)?;
            }
        }
        Ok(mutation.result)
    }

    fn permission_pane_state(
        &self,
        request: &WebPermissionRequest,
        allowed: bool,
        excluding: &[String],
    ) -> Result<crate::model::StoredPane> {
        let mut saved = self
            .panes
            .get(&request.pane_id)
            .ok_or_else(|| errors::not_found("Web pane not found"))?
            .stored
            .clone();
        if request.kind == PermissionRequestKind::WebSession && saved.pane.incognito != Some(true) {
            let now = self.now_ms();
            let other_open = StorePort::open_web_permissions(&self.store)
                .map_err(errors::storage)?
                .into_iter()
                .any(|other| {
                    other.pane_id == request.pane_id
                        && other.kind == PermissionRequestKind::WebSession
                        && other.expires_ms > now
                        && !excluding.iter().any(|id| id == &other.request_id)
                });
            let site = pane_host(&saved.pane).unwrap_or_else(|| request.domain.clone());
            saved.pane.web_session = Some(if other_open {
                WebSessionState::PermissionRequired
            } else if allowed && site == request.domain {
                WebSessionState::Granted
            } else {
                self.site_session(&saved.pane.workspace_id, &site)?
            });
        }
        Ok(saved)
    }

    fn web_decision_actor(&self, connection: &str) -> Result<DecisionBy> {
        match self
            .clients
            .get(connection)
            .and_then(|client| client.actor.as_ref())
            .map(|actor| &actor.role)
        {
            Some(Role::HumanLocal) => Ok(DecisionBy::Mac),
            Some(Role::HumanDevice) => Ok(DecisionBy::Iphone),
            _ => Err(errors::forbidden_role(
                "Only a person may answer web permissions",
            )),
        }
    }

    fn resume_web_permission(
        &mut self,
        request: &WebPermissionRequest,
        allowed: bool,
    ) -> Result<()> {
        let ids: Vec<_> = self
            .web_waiters
            .iter()
            .filter(|(_, waiter)| {
                waiter.permission.request_id.as_deref() == Some(request.request_id.as_str())
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let mut waiter = self
                .web_waiters
                .remove(&id)
                .ok_or_else(|| errors::internal("Permission waiter disappeared"))?;
            if !allowed {
                self.reject_removed_waiter(waiter, "Web permission was denied")?;
                continue;
            }
            if !self.is_awaited(&waiter) {
                self.reject_removed_waiter(waiter, NOT_AWAITED)?;
                continue;
            }
            let pane = self.pane(&waiter.pane_id)?.stored.pane.clone();
            let current_url = self.current_web_url(&waiter.pane_id);
            if !waiter_matches_site(&pane, current_url.as_deref(), request, &waiter) {
                self.fail_removed_waiter(waiter, page_changed_error())?;
                continue;
            }
            if request.kind == PermissionRequestKind::WebSession
                && StorePort::web_session_grant(
                    &self.store,
                    &request.workspace_id,
                    &request.domain,
                    waiter.permission.task_id.as_deref(),
                )
                .map_err(errors::storage)?
                .is_none()
            {
                // Of another task than the one that was allowed: it has a question of its own, one
                // for all its waiting calls.
                let decision = self.ensure_web_permission(
                    &waiter.permission,
                    &waiter.params,
                    PermissionRequestKind::WebSession,
                )?;
                let PermissionDecision::Pending(next) = decision else {
                    self.reject_removed_waiter(waiter, "Web permission was denied")?;
                    continue;
                };
                waiter.deadline_ms = next.expires_ms;
                waiter.permission.request_id = Some(next.request_id);
                waiter.permission.expires_ms = Some(next.expires_ms);
                self.web_waiters.insert(id, waiter);
                continue;
            }
            waiter.permission.request_id = None;
            waiter.permission.expires_ms = None;
            if request.kind == PermissionRequestKind::WebSession {
                waiter.permission.session = SessionAccess::Granted;
            } else {
                waiter.permission.evaluation = true;
            }
            self.resume_one_web_waiter(&id, waiter)?;
        }
        Ok(())
    }

    /// Whether anyone still waits for the command of `waiter`; an agent's command needs its pane
    /// too. The question itself stays for the person, and the same call made again on a new
    /// connection joins it.
    fn is_awaited(&self, waiter: &WebWaiter) -> bool {
        let agent = waiter.permission.agent;
        waiter.callers.iter().any(|(caller, _)| {
            self.clients
                .get(caller)
                .filter(|client| !client.outbox.is_closed())
                .and_then(|client| client.actor.as_ref())
                .is_some_and(|actor| !agent || self.bound_web_workspace(actor).is_ok())
        })
    }

    fn resume_one_web_waiter(&mut self, id: &str, mut waiter: WebWaiter) -> Result<()> {
        waiter.deadline_ms = super::host::command_deadline_ms(self.now_ms(), &waiter.params);
        self.web_waiters.insert(id.into(), waiter);
        if self.send_web_waiter(id).is_err() {
            self.fail_web_waiter(id, "Web host unavailable after permission")?;
        }
        Ok(())
    }

    fn reject_removed_waiter(&mut self, waiter: WebWaiter, message: &str) -> Result<()> {
        self.fail_removed_waiter(waiter, errors::wire(errors::unauthorized(message)))
    }

    fn fail_removed_waiter(&mut self, waiter: WebWaiter, error: RpcError) -> Result<()> {
        for (caller, request) in waiter.callers {
            if let Some(client) = self.clients.get(&caller) {
                client
                    .outbox
                    .send(crate::model::failure(request, error.clone())?);
            }
        }
        self.abandon_open(&waiter.method, &waiter.pane_id)
    }

    /// Whether the person allowed the session of `site` in the whole workspace.
    pub(super) fn site_session(&self, workspace: &str, site: &str) -> Result<WebSessionState> {
        let grant = StorePort::web_session_grant(&self.store, workspace, site, None)
            .map_err(errors::storage)?;
        Ok(if grant.is_some() {
            WebSessionState::Granted
        } else {
            WebSessionState::Anonymous
        })
    }

    /// Ends the questions the last engine left open: the calls that waited for them are gone. One
    /// that cannot be ended is logged, and does not keep the engine from starting. An empty pane
    /// stays, because a person may have opened it.
    pub(crate) fn expire_orphaned_web_permissions(&mut self) {
        self.end_open_web_permissions(None);
    }

    /// Ends the open questions of one pane, which closed, or of all of them.
    pub(super) fn end_open_web_permissions(&mut self, pane_id: Option<&str>) {
        let open = match StorePort::open_web_permissions(&self.store).map_err(errors::storage) {
            Ok(open) => open,
            Err(error) => {
                log::failure("engine.web_questions_unread", &error);
                return;
            }
        };
        for request in open {
            if pane_id.is_some_and(|pane| pane != request.pane_id) {
                continue;
            }
            if let Err(error) = self.expire_web_permission(request) {
                log::failure("engine.web_question_not_ended", &error);
            }
        }
    }

    pub(crate) fn advance_web_permissions(&mut self) -> Result<()> {
        let expired = StorePort::expired_web_permissions(&self.store, self.now_ms())
            .map_err(errors::storage)?;
        for request in expired {
            self.expire_web_permission(request)?;
        }
        Ok(())
    }

    fn expire_web_permission(&mut self, request: WebPermissionRequest) -> Result<()> {
        let result = PanePermissionAnswerResult {
            request_id: request.request_id.clone(),
            result: PermissionResult::Expired,
            option_id: None,
            by: DecisionBy::System,
        };
        let saved =
            self.permission_pane_state(&request, false, std::slice::from_ref(&request.request_id))?;
        let events = permission_events(&request, &saved, &result)?;
        let request_id = request.request_id.clone();
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine",
            &format!("web-permission-expire:{request_id}"),
            "web.permission.expire",
            |change| {
                change.answer_web_permission(&request_id, &result)?;
                if !saved.closed {
                    write_pane(change, &saved)?;
                }
                Ok((json!({}), events))
            },
        )
        .map_err(errors::storage)?;
        if let Some(running) = self.panes.get_mut(&request.pane_id)
            && !running.stored.closed
        {
            running.stored = saved;
        }
        self.publish(&mutation.events)?;
        self.resume_web_permission(&request, false)
    }
}

#[cfg(test)]
mod defect_tests;
#[cfg(test)]
mod tests;
