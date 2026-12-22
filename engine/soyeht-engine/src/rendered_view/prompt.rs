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

use super::{Entry, say, tell};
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
    /// The line was cut before the person could see it whole: there is nothing to answer here.
    truncated: bool,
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
            truncated: self.truncated,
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
    // The harness the pane was started with or told it runs: another one's hook says nothing here.
    if super::harness_of(core, &pane_id) != Some(harness.id) {
        return Err(errors::invalid("The pane does not run this harness"));
    }
    match told.event {
        PaneViewAskEvent::Settled => {
            say::settled(core, &terminal, step(&told));
            settle_told(core, &pane_id, &told)?;
        }
        PaneViewAskEvent::Asked => {
            let prompt = new_prompt(core, harness, terminal, &told);
            say::asked(core, &prompt.terminal);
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

/// What a `settled` says the turn of the harness does.
fn step(told: &PaneViewAskParams) -> say::Step {
    if told.turn_ended == Some(true) {
        say::Step::Ended
    } else if told.prompt_sent == Some(true) {
        say::Step::Sent
    } else {
        say::Step::Working
    }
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
    let summary = told.summary.clone().unwrap_or_default();
    // What the person would allow is the line, and a person is only asked to allow what they saw:
    // a line that is missing, that the hook cut or that the view cuts leaves them the terminal.
    let truncated = told.truncated == Some(true) || soyeht_transcript::summary_cut(&summary);
    let answerable = !truncated && !summary.trim().is_empty();
    Prompt {
        id: format!("ask-{}", service.asked),
        terminal,
        choices: if answerable {
            harness.answers(&tool)
        } else {
            Vec::new()
        },
        truncated,
        summary,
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

/// A `settled` of a harness: it ends what is held, unless it names a call (a tool and a line) that is
/// not the held question's (the end of an earlier call, arriving after the next question was
/// asked: the hooks are separate processes, so their order is not the harness's).
fn settle_told(core: &mut Core, pane_id: &str, told: &PaneViewAskParams) -> Result<()> {
    let other = told.summary.as_deref().is_some_and(|line| {
        core.rendered_views()
            .prompts
            .get(pane_id)
            .is_some_and(|held| {
                told.tool.as_deref() != Some(held.tool.as_str()) || line != held.summary
            })
    });
    if other { Ok(()) } else { settle(core, pane_id) }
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

/// Input of any kind reached the pane: whatever question it held is over. What the terminal
/// itself sends back (a report of its focus, of the cursor, of the device) is not input of a
/// person: a window that gains focus or a screen that answers a query of the harness must not end
/// a question that is still on the screen.
pub(crate) fn input_sent(core: &mut Core, pane_id: &str, bytes: &str) {
    let raw = STANDARD.decode(bytes);
    // The first input after a dialog is told goes to the dialog, not to the input line.
    let left = if is_held(core, pane_id) {
        say::Left::Nothing
    } else if raw.as_ref().is_ok_and(|raw| ends_with_enter(raw)) {
        say::Left::Sent
    } else {
        say::Left::Text
    };
    let reports = raw.as_ref().is_ok_and(|raw| made_of(raw, report_length));
    if !reports {
        errors::log_if_failed("engine.view_prompt_settle_failed", settle(core, pane_id));
    }
    // A pointer that only moves over the pane, or its wheel, leaves the harness at its prompt.
    if !raw.is_ok_and(|raw| made_of(&raw, passive_length)) {
        say::typed(core, pane_id, left);
    }
}

/// Whether an Enter is the last key of `raw`: a carriage return, or its form for a program that
/// asked for every key as a sequence. With Alt it starts a line of the message instead.
fn ends_with_enter(raw: &[u8]) -> bool {
    const AS_SEQUENCE: &[u8] = b"\x1b[13u";
    let plain = raw
        .iter()
        .rposition(|byte| *byte == b'\r')
        .filter(|at| !raw[..*at].ends_with(b"\x1b"))
        .map(|at| at + 1);
    let sequence = raw
        .windows(AS_SEQUENCE.len())
        .rposition(|key| key == AS_SEQUENCE)
        .map(|at| at + AS_SEQUENCE.len());
    plain
        .max(sequence)
        .is_some_and(|end| end == raw.len() || made_of(&raw[end..], passive_length))
}

/// The length of what `raw` starts with that no key made: a report, or a pointer that passes.
fn passive_length(raw: &[u8]) -> Option<usize> {
    report_length(raw).or_else(|| pointer_length(raw))
}

/// Whether the process the pane runs now waits on a question.
pub(super) fn is_held(core: &Core, pane_id: &str) -> bool {
    core.rendered_views()
        .prompts
        .get(pane_id)
        .is_some_and(|prompt| require_current(&core.panes, &prompt.terminal).is_ok())
}

/// Whether `raw` is made only of pieces `length_of` knows. With [`report_length`] that is only
/// what a terminal answers on its own: the focus reports
/// (`ESC [ I`, `ESC [ O`), the position of the cursor (`ESC [ row ; column R`), the device and
/// status reports (`ESC [ ? ... c`, `ESC [ > ... c`, `ESC [ 0 n`, `ESC [ ? ... $ y`) and the
/// answers to a colour query (`ESC ] 1 0 ; ... BEL`, with `ESC \` as the terminator too). A key
/// of a person (Esc alone, an arrow, a letter) is never one, so it ends the question.
fn made_of(raw: &[u8], length_of: impl Fn(&[u8]) -> Option<usize>) -> bool {
    let mut rest = raw;
    while !rest.is_empty() {
        let Some(length) = length_of(rest) else {
            return false;
        };
        rest = &rest[length..];
    }
    !raw.is_empty()
}

/// The length of the report `raw` starts with of a pointer that moves with no button held, or of
/// its wheel (the SGR form, `ESC [ < button ; column ; row M`), when it starts with one.
fn pointer_length(raw: &[u8]) -> Option<usize> {
    const WHEEL: u16 = 64;
    const MOVING_WITH_NO_BUTTON: u16 = 35;
    let [0x1b, b'[', b'<', rest @ ..] = raw else {
        return None;
    };
    let end = rest
        .iter()
        .position(|byte| !matches!(byte, b'0'..=b'9' | b';'))?;
    let button = rest[..end].split(|byte| *byte == b';').next()?;
    let button: u16 = std::str::from_utf8(button)
        .ok()
        .and_then(|digits| digits.parse().ok())?;
    let passive = button & WHEEL != 0 || button & MOVING_WITH_NO_BUTTON == MOVING_WITH_NO_BUTTON;
    (rest[end] == b'M' && passive).then_some(3 + end + 1)
}

/// The length of the report `raw` starts with, when it starts with one.
fn report_length(raw: &[u8]) -> Option<usize> {
    match raw {
        [0x1b, b'[', rest @ ..] => {
            let parameters = rest
                .iter()
                .take_while(|byte| matches!(byte, b'0'..=b'9' | b';' | b'?' | b'>' | b'$'))
                .count();
            let (&last, _) = rest[parameters..].split_first()?;
            let given = &rest[..parameters];
            let numbers = given.iter().all(|byte| matches!(byte, b'0'..=b'9' | b';'));
            let report = match last {
                b'I' | b'O' => parameters == 0,
                b'R' => numbers && !given.is_empty(),
                b'n' => numbers && !given.is_empty(),
                b'c' => given
                    .iter()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b';' | b'?' | b'>')),
                b'y' => given.last() == Some(&b'$'),
                _ => false,
            };
            report.then_some(2 + parameters + 1)
        }
        [0x1b, b']', b'1', b'0'..=b'2', b';', ..] => {
            let end = raw
                .iter()
                .position(|byte| *byte == 0x07)
                .map(|at| at + 1)
                .or_else(|| {
                    raw.windows(2)
                        .position(|pair| pair == [0x1b, b'\\'])
                        .map(|at| at + 2)
                })?;
            Some(end)
        }
        _ => None,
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
    // The key is the answer's own, for this question: it is not a key of `pane.input` (the input
    // would otherwise be matched against a retry of this answer, which the question being over
    // refuses as `stale_reference` before it could be matched), and it is not a key a retry
    // against another question can find.
    let input = PaneInputParams {
        pane_id: chosen.pane_id,
        bytes: STANDARD.encode(chosen.option_id.as_bytes()),
        idempotency_key: format!("view-answer:{}:{}", chosen.item_id, chosen.idempotency_key),
    };
    core.pane_input(connection, &model::to_value(&input)?)
}
