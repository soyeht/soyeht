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
//! asked, or the next question. An answer after any of these is refused (`stale_reference`) and
//! types nothing.
//!
//! **An answer is held to the screen** ([`ShownDialog`]): a hook may tell a question before its
//! dialog is shown (calls or subagents asking together), and a hook of one may be late or lost, so
//! the question held is not always the one the harness asks. The answers are offered a while after
//! the question is told, only once the screen shows that dialog for that line, and an answer types
//! only while it still does.
//!
//! **A harness that tells its questions at once** ([`soyeht_transcript::Dialog::at_once`]) holds
//! more back: when two were told together, one could not be read, or input ended one, which dialog
//! is next is not known from the hooks any more ([`Unsure`]), and no question has answers until
//! the turn ends or the tool of the last one told ran. The same holds for any harness after a
//! question whose line could not be shown as its program draws it: a program draws some hidden
//! characters as nothing, so that dialog reads as the line of the question that replaced it.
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
    streak::{self, Streak},
    tick_due::Next,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;
use soyeht_platform::log;
use soyeht_protocol::{
    PaneInputParams, PaneViewAnswerParams, PaneViewAskEvent, PaneViewAskParams, PaneViewAskResult,
};
use soyeht_transcript::{Draft, Harness, PermissionChoice, ShownDialog};
use std::sync::Mutex;

/// How long the answers wait after a question is told: the time for the dialog to be drawn, and
/// for the hook of another question of the same reply to arrive (ADR 0194 has the measured times).
const OFFER_AFTER_MS: i64 = 750;
/// How many times, that far apart, the engine looks for the dialog on the screen before it leaves
/// the question to the terminal.
const OFFER_LOOKS: u8 = 3;
/// The failures to tell the clients of offered answers, so one that repeats is logged once.
static UNTOLD: Mutex<Streak> = Mutex::new(Streak::once());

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
    /// How the harness's screen draws the dialog; a question with answers has one.
    shown: Option<&'static ShownDialog>,
    /// The harness tells its questions at once.
    at_once: bool,
    /// Set while the answers are not offered yet.
    waiting: Option<Waiting>,
}

/// When the screen is looked at next for a question's dialog, and how many looks are left.
struct Waiting {
    at_ms: i64,
    looks: u8,
}

/// A pane where which of its dialogs the screen shows is no longer known from its hooks: the call
/// whose tool's end says so again.
pub(super) struct Unsure {
    terminal: TerminalInstance,
    tool: String,
    summary: String,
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
            choices: if self.waiting.is_some() {
                Vec::new()
            } else {
                self.choices.clone()
            },
        }
    }

    /// Whether the person could not be shown this line as the program draws it: the view cuts it,
    /// or it holds a tab, which a dialog may draw as nothing.
    fn unseen(&self) -> bool {
        self.truncated || self.summary.contains('\t')
    }

    fn unsure(&self) -> Unsure {
        Unsure {
            terminal: self.terminal.clone(),
            tool: self.tool.clone(),
            summary: self.summary.clone(),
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
        PaneViewAskEvent::Settled => settle_told(core, &pane_id, &told)?,
        PaneViewAskEvent::Asked => {
            let mut prompt = new_prompt(harness, terminal, &told);
            hold_back(core, &pane_id, &mut prompt, told.summary.is_none());
            if !prompt.choices.is_empty() {
                prompt.waiting = Some(Waiting {
                    at_ms: core.now_ms().saturating_add(OFFER_AFTER_MS),
                    looks: OFFER_LOOKS,
                });
            }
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

fn new_prompt(harness: &Harness, terminal: TerminalInstance, told: &PaneViewAskParams) -> Prompt {
    let tool = told.tool.clone().unwrap_or_default();
    let summary = told.summary.clone().unwrap_or_default();
    // What the person would allow is the line, and a person is only asked to allow what they saw:
    // a line that is missing, that the hook cut or that the view cuts leaves them the terminal.
    let truncated = told.truncated == Some(true) || soyeht_transcript::summary_cut(&summary);
    let answerable = !truncated && !summary.contains('\t') && !summary.trim().is_empty();
    Prompt {
        shown: harness.dialog.shown,
        at_once: harness.dialog.at_once,
        waiting: None,
        // Never one an earlier start of the engine gave: a client may still hold that one.
        id: format!("ask-{}", uuid::Uuid::new_v4().simple()),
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

/// Holds back for good the answers of a question when which dialog the screen shows next cannot
/// be known from the hooks:
///
/// - of any harness, one that replaces a question whose line was [`Prompt::unseen`], and every
///   one until that call's tool ran or the turn ended;
/// - of a harness that tells its questions at once, one told while another is held, after one
///   that was held back, or that could not be read.
fn hold_back(core: &mut Core, pane_id: &str, prompt: &mut Prompt, unread: bool) {
    let service = core.rendered_views_mut();
    let replaced = service.prompts.get(pane_id);
    let unsure = service.unsure.contains_key(pane_id);
    let waits_for = if prompt.at_once {
        (replaced.is_some() || unsure || (unread && prompt.truncated)).then(|| prompt.unsure())
    } else {
        replaced.filter(|held| held.unseen()).map(Prompt::unsure)
    };
    if unsure || waits_for.is_some() {
        prompt.choices.clear();
    }
    if let Some(call) = waits_for {
        service.unsure.insert(pane_id.to_owned(), call);
    }
}

/// Offers the answers of the questions whose wait is over and whose dialog is on the screen. A
/// client that could not be told reads them at its next change: the tick goes on.
pub(super) fn offer(core: &mut Core) {
    let now = core.now_ms();
    let due: Vec<String> = core
        .rendered_views()
        .prompts
        .iter()
        .filter(|(_, prompt)| prompt.waiting.as_ref().is_some_and(|w| now >= w.at_ms))
        .map(|(pane, _)| pane.clone())
        .collect();
    for pane_id in due {
        let shown = on_screen(core, &pane_id);
        let before = super::seen(core, &pane_id);
        let service = core.rendered_views_mut();
        let Some(prompt) = service.prompts.get_mut(&pane_id) else {
            continue;
        };
        if !shown {
            match prompt.waiting.as_mut() {
                Some(waiting) if waiting.looks > 1 => {
                    waiting.looks -= 1;
                    waiting.at_ms = now.saturating_add(OFFER_AFTER_MS);
                }
                // The screen never showed it: the person answers it in the terminal.
                _ => {
                    prompt.choices.clear();
                    prompt.waiting = None;
                }
            }
            continue;
        }
        prompt.waiting = None;
        if let Some(entry) = service.entries.get_mut(&pane_id)
            && entry.view.holds_item(&prompt.id)
        {
            entry.view.apply(vec![prompt.draft()], 0, false, false);
        }
        match tell(core, &pane_id, before) {
            Ok(()) => streak::recovered(&UNTOLD),
            Err(error) => {
                if streak::first_failure(&UNTOLD, &format!("{:?}", errors::kind(&error))) {
                    log::failure("engine.view_offer_untold", &error);
                }
            }
        }
    }
}

/// When the tick must run for the questions whose answers wait.
pub(super) fn dues(core: &Core, next: &mut Next, now: i64) {
    for prompt in core.rendered_views().prompts.values() {
        if let Some(waiting) = &prompt.waiting {
            next.at_ms(now, waiting.at_ms);
        }
    }
}

/// Whether the screen of the pane shows the dialog of the question held, for its line.
fn on_screen(core: &Core, pane_id: &str) -> bool {
    let (Some(prompt), Some(running)) = (
        core.rendered_views().prompts.get(pane_id),
        core.panes.get(pane_id),
    ) else {
        return false;
    };
    let pane = &running.stored.pane;
    let (Some(dialog), Ok(rows), Ok(cols)) = (
        prompt.shown,
        u16::try_from(pane.rows),
        u16::try_from(pane.cols),
    ) else {
        return false;
    };
    dialog.shows(&running.screen.shown_rows(rows, cols), &prompt.summary)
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

/// A `settled` of a harness: the end of a turn (it names no call) ends what is held. The end of a
/// tool ends only the question of that call, by its tool and line: an earlier call's end can arrive
/// after the next question was asked (the hooks are separate processes), and a call that needed no
/// question ends too, with a line or with none.
fn settle_told(core: &mut Core, pane_id: &str, told: &PaneViewAskParams) -> Result<()> {
    let turn_over = told.tool.is_none() && told.summary.is_none();
    let names = |tool: &str, summary: &str| {
        told.tool.as_deref() == Some(tool) && told.summary.as_deref().unwrap_or("") == summary
    };
    let service = core.rendered_views_mut();
    if turn_over
        || service
            .unsure
            .get(pane_id)
            .is_some_and(|unsure| names(&unsure.tool, &unsure.summary))
    {
        service.unsure.remove(pane_id);
    }
    let other = !turn_over
        && service
            .prompts
            .get(pane_id)
            .is_some_and(|held| !names(&held.tool, &held.summary));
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
    let reports = STANDARD
        .decode(bytes)
        .is_ok_and(|raw| only_terminal_reports(&raw));
    if reports {
        return;
    }
    // Input ends a question without saying which of the dialogs it answered, and one whose line
    // was not seen may still be the dialog on the screen.
    let service = core.rendered_views_mut();
    if let Some(prompt) = service.prompts.get(pane_id)
        && (prompt.at_once || prompt.unseen())
    {
        service.unsure.insert(pane_id.to_owned(), prompt.unsure());
    }
    errors::log_if_failed("engine.view_prompt_settle_failed", settle(core, pane_id));
}

/// Whether `raw` is made only of what a terminal answers on its own: the focus reports
/// (`ESC [ I`, `ESC [ O`), the position of the cursor (`ESC [ row ; column R`), the device and
/// status reports (`ESC [ ? ... c`, `ESC [ > ... c`, `ESC [ 0 n`, `ESC [ ? ... $ y`) and the
/// answers to a colour query (`ESC ] 1 0 ; ... BEL`, with `ESC \` as the terminator too). A key
/// of a person (Esc alone, an arrow, a letter) is never one, so it ends the question.
fn only_terminal_reports(raw: &[u8]) -> bool {
    let mut rest = raw;
    while !rest.is_empty() {
        let Some(length) = report_length(rest) else {
            return false;
        };
        rest = &rest[length..];
    }
    !raw.is_empty()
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
    let mut unsure = std::mem::take(&mut core.rendered_views_mut().unsure);
    unsure.retain(|_, held| require_current(&core.panes, &held.terminal).is_ok());
    core.rendered_views_mut().unsure = unsure;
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
    if prompt.waiting.is_some()
        || !prompt
            .choices
            .iter()
            .any(|choice| choice.keys == chosen.option_id)
    {
        return Err(errors::invalid("The question has no such answer"));
    }
    if !on_screen(core, &chosen.pane_id) {
        return Err(errors::stale_reference(
            "The pane's screen does not show this question",
        ));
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
