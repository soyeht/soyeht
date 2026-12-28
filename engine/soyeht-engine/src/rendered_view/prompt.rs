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
//! **An answer is held to the screen** ([`ShownDialog`], looked at in `look`): a hook may tell a
//! question before its dialog is shown (calls or subagents asking together), and a hook of one may
//! be late or lost, so the question held is not always the one the harness asks. The answers are
//! offered a while after the question is told, only once the screen shows that dialog for that
//! line, and an answer types only while it still does.
//!
//! **A harness that tells its questions at once** ([`soyeht_transcript::Dialog::at_once`]) holds
//! more back: when two were told together, one could not be read, or input ended one, which dialog
//! is next is not known from the hooks any more ([`Unsure`]), and no question has answers until
//! the turn ends or the tool of the last one told ran. The same holds for any harness after a
//! question whose line could not be shown as its program draws it: a program draws some hidden
//! characters as nothing, so that dialog reads as the line of the question that replaced it. Such
//! a call is never forgotten for another one: with two, only the end of the turn says both
//! dialogs are gone.
//!
//! The hook speaks for the pane by the binding of its process, as `pane.view.bind` does. A process
//! of the pane that is not the harness (a command the harness runs holds the same binding) could
//! tell a question that is not there; the answers it could type are the ones listed for the
//! harness's own dialog, into the pane it already runs in.

use super::{Entry, look::Looks, say, tell};
use crate::{
    core::Core,
    errors::{self, Result},
    model::{self, TerminalInstance},
    pane_binding::require_current,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;
use soyeht_protocol::{
    PaneViewAskEvent, PaneViewAskParams, PaneViewAskResult,
    client_policy::{RENDERED_INPUT_INTERRUPT, RENDERED_INPUT_INTERRUPT_REPORTED},
};
use soyeht_transcript::{Draft, Harness, PermissionChoice, ShownDialog};
use std::collections::{BTreeMap, btree_map};

/// A question a harness waits on.
pub(super) struct Prompt {
    /// The item's `localId`, and its call's id: the question is a call of its own.
    pub(super) id: String,
    /// The registry id of the harness that asked.
    pub(super) harness: &'static str,
    pub(super) terminal: TerminalInstance,
    tool: String,
    pub(super) summary: String,
    /// The line was cut before the person could see it whole: there is nothing to answer here.
    truncated: bool,
    pub(super) choices: Vec<PermissionChoice>,
    /// How the harness's screen draws the dialog; a question with answers has one.
    pub(super) shown: Option<&'static ShownDialog>,
    /// The harness tells its questions at once.
    at_once: bool,
    /// The looks for its dialog, which hold the answers back until it is seen.
    pub(super) looks: Looks,
}

/// A pane where which of its dialogs the screen shows is no longer known from its hooks.
pub(super) struct Unsure {
    terminal: TerminalInstance,
    /// The call whose tool's end says so again; `None` when only the end of the turn does.
    call: Option<Call>,
}

/// The call of a question waited for.
struct Call {
    /// The question's id: two questions about the same line are two calls.
    id: String,
    tool: String,
    summary: String,
    /// Its line was not [`Prompt::unseen`].
    seen: bool,
}

impl Prompt {
    pub(super) fn draft(&self) -> Draft {
        Draft::Permission {
            id: self.id.clone(),
            at: None,
            call_id: self.id.clone(),
            name: self.tool.clone(),
            summary: self.summary.clone(),
            truncated: self.truncated,
            choices: if self.looks.waiting() {
                Vec::new()
            } else {
                self.choices.clone()
            },
        }
    }

    /// Whether the person could not be shown this line as the program draws it: there is none,
    /// the view cuts it, or it holds a tab, which a dialog may draw as nothing.
    fn unseen(&self) -> bool {
        self.truncated || self.summary.contains('\t') || self.summary.trim().is_empty()
    }
}

/// Waits for the dialog of `prompt` to be over, in place of the call waited for, which was told
/// before it. When either of the two has a line that was not seen, neither dialog may be taken as
/// gone at the other's end: the pane waits for the end of the turn.
fn wait_for(unsure: &mut BTreeMap<String, Unsure>, pane_id: &str, prompt: &Prompt) {
    let call = Call {
        id: prompt.id.clone(),
        tool: prompt.tool.clone(),
        summary: prompt.summary.clone(),
        seen: !prompt.unseen(),
    };
    match unsure.entry(pane_id.to_owned()) {
        btree_map::Entry::Vacant(slot) => {
            slot.insert(Unsure {
                terminal: prompt.terminal.clone(),
                call: Some(call),
            });
        }
        btree_map::Entry::Occupied(mut slot) => {
            let held = &mut slot.get_mut().call;
            if held.as_ref().is_some_and(|held| held.id != call.id) {
                let both_seen = held.as_ref().is_some_and(|held| held.seen) && call.seen;
                *held = both_seen.then_some(call);
            }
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
            say::settled(core, &terminal, told.turn_ended == Some(true));
            if told.prompt_sent == Some(true) {
                say::prompt_sent(core, &terminal);
            }
            settle_told(core, &pane_id, &told)?;
            if told.turn_ended == Some(true) {
                say::turn_ended(core, &pane_id);
            }
        }
        // It ends no question: the one held may be of a call before the one that starts.
        PaneViewAskEvent::Working => say::settled(core, &terminal, false),
        PaneViewAskEvent::Asked => {
            let mut prompt = new_prompt(harness, terminal, &told);
            say::asked(core, &prompt.terminal);
            hold_back(core, &pane_id, &mut prompt, told.summary.is_none());
            if !prompt.choices.is_empty() {
                prompt.looks = Looks::from(core.now_ms());
            }
            // A question that is asked while another is held replaces it.
            settle(core, &pane_id)?;
            core.rendered_views_mut()
                .prompts
                .insert(pane_id.clone(), prompt);
            crate::terminal_status::question_changed(core, &pane_id);
            crate::terminal_inbox::reason_changed(core, &pane_id);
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
    let mut prompt = Prompt {
        shown: harness.dialog.shown,
        at_once: harness.dialog.at_once,
        looks: Looks::default(),
        harness: harness.id,
        // Never one an earlier start of the engine gave: a client may still hold that one.
        id: format!("ask-{}", uuid::Uuid::new_v4().simple()),
        terminal,
        choices: Vec::new(),
        truncated,
        summary,
        tool,
    };
    if !prompt.unseen() {
        prompt.choices = harness.answers(&prompt.tool);
    }
    prompt
}

/// Holds back for good the answers of a question when which dialog the screen shows next cannot
/// be known from the hooks:
///
/// - of any harness, one that replaces a question whose line was [`Prompt::unseen`], and every
///   one until that call's tool ran or the turn ended (two calls waited for, one of them unseen:
///   until the turn ended);
/// - of a harness that tells its questions at once, one told while another is held, after one
///   that was held back, or that could not be read.
fn hold_back(core: &mut Core, pane_id: &str, prompt: &mut Prompt, unread: bool) {
    let service = core.rendered_views_mut();
    let replaced = service.prompts.get(pane_id);
    // The dialog replaced may still be the one on the screen: one whose line was not seen, and,
    // told at once, any of them.
    if let Some(held) = replaced.filter(|held| held.unseen() || prompt.at_once) {
        wait_for(&mut service.unsure, pane_id, held);
    }
    // Told at once: which dialog comes next is not known.
    if prompt.at_once
        && (replaced.is_some()
            || service.unsure.contains_key(pane_id)
            || (unread && prompt.truncated))
    {
        wait_for(&mut service.unsure, pane_id, prompt);
    }
    if service.unsure.contains_key(pane_id) {
        prompt.choices.clear();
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
    crate::terminal_status::question_changed(core, pane_id);
    crate::terminal_inbox::reason_changed(core, pane_id);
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
    let waited_for_ran = service
        .unsure
        .get(pane_id)
        .and_then(|unsure| unsure.call.as_ref())
        .is_some_and(|call| names(&call.tool, &call.summary));
    if turn_over || waited_for_ran {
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

/// Whether the harness of the pane waits on a question the engine was told of.
pub(crate) fn holds_question(core: &Core, pane_id: &str) -> bool {
    core.rendered_views().prompts.contains_key(pane_id)
}

/// Input of any kind reached the pane: whatever question it held is over. What the terminal
/// itself sends back (a report of its focus, of the cursor, of the device), or a pointer that
/// moves over the pane with no button held or its wheel, is not input of a person: it must not
/// end a question that is still on the screen.
pub(crate) fn input_sent(core: &mut Core, pane_id: &str, bytes: &str) {
    let raw = STANDARD.decode(bytes);
    if passive(&raw) {
        return;
    }
    // Input ends a question without saying which of the dialogs it answered, and one whose
    // line was not seen may still be the dialog on the screen.
    let service = core.rendered_views_mut();
    if let Some(prompt) = service.prompts.get(pane_id)
        && (prompt.at_once || prompt.unseen())
    {
        wait_for(&mut service.unsure, pane_id, prompt);
    }
    errors::log_if_failed("engine.view_prompt_settle_failed", settle(core, pane_id));
    say::typed(core, pane_id, raw.is_ok_and(|raw| interrupts(&raw)));
}

/// `bytes` of `pane.input`, which only a person's client may call, reach the pane: what they type
/// is noted beside a message left in the input line.
pub(crate) fn person_typed(core: &mut Core, pane_id: &str, bytes: &str) {
    if !passive(&STANDARD.decode(bytes)) {
        say::person_typed(core, pane_id);
    }
}

/// A pointer that only moves over the pane, or its wheel, leaves the harness at its prompt.
fn passive(raw: &std::result::Result<Vec<u8>, base64::DecodeError>) -> bool {
    raw.as_ref().is_ok_and(|raw| {
        made_of(raw, |rest| {
            report_length(rest).or_else(|| pointer_length(rest))
        })
    })
}

/// Whether `raw` is the harness's interrupt: Esc, as a client or a terminal types it, also in the
/// form of the keyboard protocol a harness may turn on.
fn interrupts(raw: &[u8]) -> bool {
    [RENDERED_INPUT_INTERRUPT, RENDERED_INPUT_INTERRUPT_REPORTED]
        .iter()
        .any(|key| raw == key.as_bytes())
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
