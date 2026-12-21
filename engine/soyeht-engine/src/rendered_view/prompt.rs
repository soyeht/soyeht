//! The question a harness waits on, in the rendered view of its pane (contract 28, section 7).
//!
//! A harness that asks its person to allow a tool shows a dialog and writes nothing of it to its
//! record until the tool runs. Its hook says the dialog is there (`pane.view.ask`), and the engine
//! shows it as a `permission_request` item with the answers of that harness's dialog, which the
//! phone sends back with `pane.view.answer`: the engine types the keys of the answer chosen into
//! the pane, only while that item is still the question the harness shows.
//!
//! **A question lasts until something says it is over**: the hook of the harness (the tool ran, a
//! turn ended, the person sent a prompt), input of any kind into the pane (`pane.input`, whoever
//! sent it: the computer's keys reach the harness the same way), the end of the process that
//! asked, or the next question. Whatever is left unsaid leaves the item shown for a dialog that is
//! gone, so the answer is checked against the question held and never against the screen: an
//! answer after any of these is refused (`stale_reference`) and types nothing.
//!
//! The hook speaks for the pane by the binding of its process, as `pane.view.bind` does. A process
//! of the pane that is not the harness (a command the harness runs holds the same binding) could
//! tell a question that is not there; the answers it could type are the ones listed for the
//! harness's own dialog, into the pane it already runs in.

use super::{Entry, tell};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model::{self, TerminalInstance},
    pane_binding::require_current,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;
use soyeht_protocol::{
    PaneInputParams, PaneViewAnswerParams, PaneViewAskEvent, PaneViewAskParams, PaneViewAskResult,
};
use soyeht_transcript::{Draft, Harness, PermissionChoice};

/// A question a harness waits on.
pub(super) struct Prompt {
    /// The item's `localId`, and its call's id: the question is a call of its own.
    id: String,
    terminal: TerminalInstance,
    tool: String,
    summary: String,
    choices: Vec<PermissionChoice>,
}

impl Prompt {
    fn draft(&self) -> Draft {
        Draft::Permission {
            id: self.id.clone(),
            at: None,
            call_id: self.id.clone(),
            name: self.tool.clone(),
            summary: self.summary.clone(),
            choices: self.choices.clone(),
        }
    }
}

/// `pane.view.ask`: the hook of a harness in a terminal pane tells the engine its dialog is shown
/// or is over.
pub(crate) fn ask(core: &mut Core, connection: &str, params: &Value) -> Result<Value> {
    let told: PaneViewAskParams = model::typed_params(params)?;
    let terminal = super::terminal_of(
        core,
        connection,
        "Only the harness of a terminal pane tells its question",
    )?;
    let harness = soyeht_transcript::harness(&told.harness)
        .ok_or_else(|| errors::invalid("No rendered view for this harness"))?;
    let pane_id = terminal.pane_id.clone();
    match told.event {
        PaneViewAskEvent::Settled => settle(core, &pane_id)?,
        PaneViewAskEvent::Asked => {
            let prompt = new_prompt(core, harness, terminal, &told);
            // A question that is asked while another is held replaces it.
            settle(core, &pane_id)?;
            core.rendered_views_mut()
                .prompts
                .insert(pane_id.clone(), prompt);
            show(core, &pane_id);
            tell(core, &pane_id, None)?;
        }
    }
    model::to_value(&PaneViewAskResult {
        shown: core.rendered_views().prompts.contains_key(&pane_id),
        pane_id,
    })
}

fn new_prompt(
    core: &mut Core,
    harness: &Harness,
    terminal: TerminalInstance,
    told: &PaneViewAskParams,
) -> Prompt {
    let service = core.rendered_views_mut();
    service.asked += 1;
    let tool = told.tool.clone().unwrap_or_default();
    Prompt {
        id: format!("ask-{}", service.asked),
        terminal,
        choices: harness.answers(&tool),
        summary: told.summary.clone().unwrap_or_default(),
        tool,
    }
}

/// Puts the pane's question into its view, when the view holds a record and not the question yet.
/// It runs whenever the view may have been made again (a record replaced, a view let go).
pub(super) fn show(core: &mut Core, pane_id: &str) {
    let service = core.rendered_views_mut();
    let (Some(prompt), Some(entry)) = (
        service.prompts.get(pane_id),
        service.entries.get_mut(pane_id),
    ) else {
        return;
    };
    if !entry.view.holds_item(&prompt.id) {
        entry.view.apply(vec![prompt.draft()], 0, false, false);
    }
}

/// The question of the pane is over: the item is settled, and nothing can answer it.
pub(super) fn settle(core: &mut Core, pane_id: &str) -> Result<()> {
    let Some(prompt) = core.rendered_views_mut().prompts.remove(pane_id) else {
        return Ok(());
    };
    let before = super::seen(core, pane_id);
    if let Some(entry) = core.rendered_views_mut().entries.get_mut(pane_id) {
        close(entry, &prompt);
    }
    tell(core, pane_id, before)
}

fn close(entry: &mut Entry, prompt: &Prompt) {
    if entry.view.holds_item(&prompt.id) {
        let settled = Draft::ToolResult {
            call_id: prompt.id.clone(),
            failed: false,
        };
        entry.view.apply(vec![settled], 0, false, false);
    }
}

/// Input of any kind reached the pane: whatever question it held is over. The focus reports a
/// terminal sends when its window gains or loses focus are not input of a person.
pub(crate) fn input_sent(core: &mut Core, pane_id: &str, bytes: &str) {
    const FOCUS: [&[u8]; 2] = [b"\x1b[I", b"\x1b[O"];
    let focus = STANDARD
        .decode(bytes)
        .is_ok_and(|raw| FOCUS.contains(&raw.as_slice()));
    if !focus {
        errors::log_if_failed("engine.view_prompt_settle_failed", settle(core, pane_id));
    }
}

/// Lets go of the questions of the panes that closed or run another process now.
pub(super) fn forget_stale(core: &mut Core) {
    let stale: Vec<String> = core
        .rendered_views()
        .prompts
        .iter()
        .filter(|(_, prompt)| require_current(&core.panes, &prompt.terminal).is_err())
        .map(|(pane, _)| pane.clone())
        .collect();
    for pane in stale {
        errors::log_if_failed("engine.view_prompt_settle_failed", settle(core, &pane));
    }
}

/// `pane.view.answer`: types the keys of the answer chosen while its question is the one held.
pub(crate) fn answer(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let chosen: PaneViewAnswerParams = model::typed_params(params)?;
    let prompt = core
        .rendered_views()
        .prompts
        .get(&chosen.pane_id)
        .filter(|prompt| prompt.id == chosen.item_id)
        .filter(|prompt| require_current(&core.panes, &prompt.terminal).is_ok())
        .ok_or_else(|| errors::stale_reference("The question is over or is not this one"))?;
    if !prompt
        .choices
        .iter()
        .any(|choice| choice.keys == chosen.option_id)
    {
        return Err(errors::invalid("The question has no such answer"));
    }
    // The input settles the question as it is recorded (`input_sent`), and a refusal of it leaves
    // the question held.
    let input = PaneInputParams {
        pane_id: chosen.pane_id,
        bytes: STANDARD.encode(chosen.option_id.as_bytes()),
        idempotency_key: chosen.idempotency_key,
    };
    core.pane_input(connection, &model::to_value(&input)?)
}
