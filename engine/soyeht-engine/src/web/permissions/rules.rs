use super::{PermissionDecision, SessionAccess};
use crate::{
    errors::{self, Result},
    model,
    web::host::WebWaiter,
};
use serde_json::Value;
use soyeht_protocol::{
    DecisionBy, Pane, PanePermissionAnswerParams, PanePermissionAnswerResult, PermissionOption,
    PermissionOptionKind, PermissionPresentation, PermissionRequestKind, PermissionResult,
    RpcError, WebCommandKind, WebCommandParams, limits, method,
};
use soyeht_store::web::{WebPermissionRequest, WebSessionGrantScope};
use soyeht_web::NormalizedUrl;

pub(in crate::web) fn url_host(url: Option<&str>) -> Option<String> {
    let url = url?;
    // ignored: an unparseable stored URL has no host for site matching.
    NormalizedUrl::parse(url)
        .ok()
        .map(|parsed| parsed.host().to_owned())
}

pub(super) fn pane_host(pane: &Pane) -> Option<String> {
    url_host(pane.url.as_deref())
}

/// Whether the pane is still where the question found it: an answer counts for the site it named.
pub(super) fn waiter_matches_site(
    pane: &Pane,
    current_url: Option<&str>,
    request: &WebPermissionRequest,
    waiter: &WebWaiter,
) -> bool {
    let current = url_host(current_url);
    let explicit_target = waiter.method == method::WEB_OPEN
        || (waiter.command == WebCommandKind::Navigate && waiter.params.args.get("url").is_some());
    if explicit_target {
        current.is_none()
            || pane.generation == request.generation
            || current.as_deref() == Some(request.domain.as_str())
    } else {
        current.as_deref() == Some(request.domain.as_str())
    }
}

pub(super) fn page_changed_error() -> RpcError {
    let mut error = errors::wire(soyeht_web::Error::StaleReference.into());
    error.message = "The page changed before the permission was answered".into();
    error
}

/// The code the person is asked to run, whole: a script is no longer than a presentation holds,
/// after control and direction characters are made visible.
pub(super) fn evaluate_presentation(
    params: &WebCommandParams,
) -> Result<Option<PermissionPresentation>> {
    let Some(script) = params.args.get("js").and_then(Value::as_str) else {
        return Ok(None);
    };
    let shown = crate::text_reduction::visible(script);
    if shown.len() > limits::PERMISSION_COMMAND_BYTES {
        return Err(errors::invalid("Page code exceeds display limit"));
    }
    Ok(Some(PermissionPresentation {
        target_path: None,
        command: Some(shown),
        execution_details: None,
        tool_arguments: None,
        file_changes: Vec::new(),
        preview_omitted: false,
    }))
}

const _: () = assert!(limits::WEB_EVALUATE_BYTES <= limits::PERMISSION_COMMAND_BYTES);

/// The site a command is about: the address a navigation is sent to (the page the pane is on now
/// is not the one whose cookies it would send), else the page the pane is on.
pub(super) fn command_domain(params: &WebCommandParams, current: Option<&str>) -> Result<String> {
    let target = if params.command == WebCommandKind::Navigate {
        params.args.get("url").and_then(Value::as_str)
    } else {
        None
    };
    let url = target
        .or(current)
        .ok_or_else(|| errors::invalid("Web pane has no current URL"))?;
    Ok(NormalizedUrl::parse(url)?.host().to_owned())
}

pub(super) fn session_access(agent: bool, incognito: bool, granted: bool) -> SessionAccess {
    if !agent {
        SessionAccess::Human
    } else if incognito {
        SessionAccess::Incognito
    } else if granted {
        SessionAccess::Granted
    } else {
        SessionAccess::Probe
    }
}

pub(super) fn permission_decision(request: WebPermissionRequest) -> PermissionDecision {
    match request.result.as_ref() {
        None => PermissionDecision::Pending(Box::new(request)),
        Some(result)
            if result.result == PermissionResult::Selected
                && result.option_id.as_deref() != Some("deny") =>
        {
            PermissionDecision::Allowed
        }
        Some(_) => PermissionDecision::Denied,
    }
}

pub(super) fn permission_events(
    request: &WebPermissionRequest,
    saved: &crate::model::StoredPane,
    result: &PanePermissionAnswerResult,
) -> Result<Vec<(String, Value)>> {
    let mut events = vec![model::permission_answered(&request.pane_id, result)?];
    if request.kind == PermissionRequestKind::WebSession && !saved.closed {
        events.push(model::pane_updated(&saved.pane)?);
    }
    Ok(events)
}

pub(super) fn permission_answer(
    request: &WebPermissionRequest,
    params: &PanePermissionAnswerParams,
    now: i64,
    by: &DecisionBy,
) -> Result<(
    PanePermissionAnswerResult,
    bool,
    Option<WebSessionGrantScope>,
)> {
    let expired = request.expires_ms <= now;
    let option = request
        .public
        .options
        .iter()
        .find(|option| option.option_id == params.option_id)
        .ok_or_else(|| errors::invalid("Unknown web permission option"))?;
    let allowed = !expired
        && matches!(
            option.kind,
            PermissionOptionKind::AllowOnce | PermissionOptionKind::AllowAlways
        );
    let grant = session_grant(request, option, allowed)?;
    Ok((
        PanePermissionAnswerResult {
            request_id: request.request_id.clone(),
            result: if expired {
                PermissionResult::Expired
            } else {
                PermissionResult::Selected
            },
            option_id: (!expired).then(|| params.option_id.clone()),
            by: by.clone(),
        },
        allowed,
        grant,
    ))
}

fn session_grant(
    request: &WebPermissionRequest,
    option: &PermissionOption,
    allowed: bool,
) -> Result<Option<WebSessionGrantScope>> {
    if !allowed || request.kind != PermissionRequestKind::WebSession {
        return Ok(None);
    }
    match option.option_id.as_str() {
        "task" => request
            .task_id
            .clone()
            .map(WebSessionGrantScope::Task)
            .map(Some)
            .ok_or_else(|| errors::invalid("Web permission has no active task")),
        "workspace" => Ok(Some(WebSessionGrantScope::Workspace)),
        _ => Err(errors::invalid("Invalid web session permission option")),
    }
}

pub(super) fn permission_title(kind: &PermissionRequestKind) -> &'static str {
    match kind {
        PermissionRequestKind::WebSession => "Use the signed-in web session?",
        PermissionRequestKind::WebEvaluate => "Run page code?",
        PermissionRequestKind::Agent => "Agent permission",
    }
}

pub(super) fn permission_options(
    kind: &PermissionRequestKind,
    task: bool,
) -> Vec<PermissionOption> {
    let mut options = Vec::new();
    if *kind == PermissionRequestKind::WebSession {
        if task {
            options.push(permission_option(
                "task",
                PermissionOptionKind::AllowOnce,
                "This task only",
            ));
        }
        options.push(permission_option(
            "workspace",
            PermissionOptionKind::AllowAlways,
            "Always in this workspace",
        ));
    } else {
        options.push(permission_option(
            "allow",
            PermissionOptionKind::AllowOnce,
            "Allow once",
        ));
    }
    options.push(permission_option(
        "deny",
        PermissionOptionKind::RejectOnce,
        "Deny",
    ));
    options
}

fn permission_option(id: &str, kind: PermissionOptionKind, name: &str) -> PermissionOption {
    PermissionOption {
        option_id: id.into(),
        kind,
        name: name.into(),
    }
}

pub(super) fn decision_by_text(by: &DecisionBy) -> &'static str {
    match by {
        DecisionBy::Mac => "mac",
        DecisionBy::Iphone => "iphone",
        DecisionBy::Rule => "rule",
        DecisionBy::System => "system",
    }
}
