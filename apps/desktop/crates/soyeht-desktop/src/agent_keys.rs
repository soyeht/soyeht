//! Keyboard navigation inside an agent pane (Tab ring, transcript paging) and close-question
//! strips (`question_line`, `workspace_close_question`).

use crate::{
    pane_ui::{Asked, PaneUi},
    theme::{desktop, pane_interior},
    workbench::Workbench,
};
use gpui::{
    AnyElement, ClickEvent, Context, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use soyeht_client::{
    agent::{Action, Controls},
    attachments::Staged,
    composer::can_send,
};
use soyeht_protocol::{Pane, PaneMode};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

/// The "Show more" buttons of a pane's transcript: the handles of those drawn in the last frame.
#[derive(Default)]
pub(crate) struct ShowMoreKeys {
    handles: HashMap<String, FocusHandle>,
    drawn: Vec<String>,
    previous: Vec<String>,
    vanished: Vec<FocusHandle>,
}

/// Focus handles for the controls drawn inside one agent pane.
#[derive(Clone)]
pub(crate) struct PaneKeys {
    pub(crate) attach: FocusHandle,
    pub(crate) send: FocusHandle,
    pub(crate) stop: FocusHandle,
    pub(crate) load_earlier: FocusHandle,
    permissions: HashMap<(String, String), FocusHandle>,
    show_more: Rc<RefCell<ShowMoreKeys>>,
}

impl PaneKeys {
    fn new(cx: &mut Context<Workbench>) -> Self {
        Self {
            attach: cx.focus_handle(),
            send: cx.focus_handle(),
            stop: cx.focus_handle(),
            load_earlier: cx.focus_handle(),
            permissions: HashMap::new(),
            show_more: Rc::default(),
        }
    }

    fn owns(&self, handle: &FocusHandle) -> bool {
        self.attach == *handle
            || self.send == *handle
            || self.stop == *handle
            || self.load_earlier == *handle
            || self.permissions.values().any(|h| h == handle)
            || self
                .show_more
                .borrow()
                .handles
                .values()
                .any(|h| h == handle)
    }

    #[cfg(test)]
    pub(crate) fn has_permissions(&self) -> bool {
        !self.permissions.is_empty()
    }
}

/// The two focus handles of a close-question strip (Cancel, Confirm).
#[derive(Clone)]
pub(crate) struct StripKeys {
    pub(crate) cancel: FocusHandle,
    pub(crate) confirm: FocusHandle,
}

impl StripKeys {
    fn new(cx: &mut Context<Workbench>) -> Self {
        Self {
            cancel: cx.focus_handle(),
            confirm: cx.focus_handle(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum StripId {
    Workspace(String),
    Pane(String, u8),
}

/// The close-question strip currently holding keyboard focus.
pub(crate) struct OpenStrip {
    id: StripId,
    keys: StripKeys,
    previous: Option<FocusHandle>,
}

fn asked_tag(asked: Asked) -> u8 {
    match asked {
        Asked::Close => 0,
        Asked::StartOver => 1,
        Asked::SignOut => 2,
    }
}

/// The key of `event`, when it is not a shortcut of the window.
pub(crate) fn plain_key(event: &KeyDownEvent) -> Option<&str> {
    let modifiers = event.keystroke.modifiers;
    let shortcut = modifiers.control || modifiers.alt || modifiers.platform;
    (!shortcut).then_some(event.keystroke.key.as_str())
}

/// Moves the keyboard to the button after the one that has it, or before it; from outside them,
/// to the first or the last.
pub(crate) fn step_focus(
    buttons: &[&FocusHandle],
    back: bool,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    let count = buttons.len();
    let at = buttons.iter().position(|button| button.is_focused(window));
    let next = match at {
        Some(at) if back => at + count - 1,
        Some(at) => at + 1,
        None if back => count.saturating_sub(1),
        None => 0,
    };
    if let Some(button) = buttons.get(next % count.max(1)) {
        window.focus(button, cx);
    }
}

fn pane_keys_mut<'a>(
    this: &'a mut Workbench,
    pane_id: &str,
    cx: &mut Context<Workbench>,
) -> &'a mut PaneKeys {
    this.panes
        .of(pane_id)
        .agent_keys
        .get_or_insert_with(|| PaneKeys::new(cx))
}

/// The focus handles of an agent pane, created on first use.
pub(crate) fn pane_keys(
    this: &mut Workbench,
    pane_id: &str,
    cx: &mut Context<Workbench>,
) -> PaneKeys {
    pane_keys_mut(this, pane_id, cx).clone()
}

/// Focus handle for one option of a permission request, unique per `(request_id, option_id)`.
pub(crate) fn permission_handle(
    this: &mut Workbench,
    pane_id: &str,
    request_id: &str,
    option_id: &str,
    cx: &mut Context<Workbench>,
) -> FocusHandle {
    let opt_key = (request_id.to_owned(), option_id.to_owned());
    let keys = pane_keys_mut(this, pane_id, cx);
    keys.permissions.retain(|(req, _), _| req == request_id);
    keys.permissions
        .entry(opt_key)
        .or_insert_with(|| cx.focus_handle())
        .clone()
}

/// The "Show more" buttons of an agent pane, with none drawn yet in this frame.
pub(crate) fn begin_agent_frame(
    this: &mut Workbench,
    pane_id: &str,
    cx: &mut Context<Workbench>,
) -> Rc<RefCell<ShowMoreKeys>> {
    let show_more = pane_keys_mut(this, pane_id, cx).show_more.clone();
    let mut state = show_more.borrow_mut();
    state.previous = std::mem::take(&mut state.drawn);
    drop(state);
    show_more
}

/// Focus handle for a "Show more" button, recording it as drawn in this frame.
pub(crate) fn show_more_handle(
    show_more: &RefCell<ShowMoreKeys>,
    message_id: &str,
    cx: &mut Context<Workbench>,
) -> FocusHandle {
    let mut state = show_more.borrow_mut();
    if !state.drawn.iter().any(|id| id == message_id) {
        state.drawn.push(message_id.to_owned());
    }
    state
        .handles
        .entry(message_id.to_owned())
        .or_insert_with(|| cx.focus_handle())
        .clone()
}

#[cfg(test)]
pub(crate) fn show_more_key(
    this: &Workbench,
    pane_id: &str,
    message_id: &str,
) -> Option<FocusHandle> {
    this.panes
        .get(pane_id)?
        .agent_keys
        .as_ref()?
        .show_more
        .borrow()
        .handles
        .get(message_id)
        .cloned()
}

/// Drops handles of "Show more" buttons not drawn in this frame and schedules a frame if the list
/// changed so focus settles.
pub(crate) fn after_agent_body(this: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    let Some(keys) = this
        .panes
        .get(pane_id)
        .and_then(|ui| ui.agent_keys.as_ref())
    else {
        return;
    };
    let mut state = keys.show_more.borrow_mut();
    let drawn = state.drawn.clone();
    let mut dropped = Vec::new();
    state.handles.retain(|id, handle| {
        let keep = drawn.iter().any(|d| d == id);
        if !keep {
            dropped.push(handle.clone());
        }
        keep
    });
    if !dropped.is_empty() {
        state.vanished.extend(dropped);
    }
    if state.drawn != state.previous {
        let workbench = cx.entity();
        cx.defer(move |cx| workbench.update(cx, |_, cx| cx.notify()));
    }
}

fn strip_keys(slot: &mut Option<StripKeys>, cx: &mut Context<Workbench>) -> StripKeys {
    slot.get_or_insert_with(|| StripKeys::new(cx)).clone()
}

/// Focus handles for a pane's close/start-over/sign-out question strip.
pub(crate) fn pane_strip_keys(
    this: &mut Workbench,
    pane_id: &str,
    cx: &mut Context<Workbench>,
) -> StripKeys {
    strip_keys(&mut this.panes.of(pane_id).strip_keys, cx)
}

/// Focus handles for a workspace close question strip.
pub(crate) fn workspace_strip_keys(this: &mut Workbench, cx: &mut Context<Workbench>) -> StripKeys {
    strip_keys(&mut this.workspace_strip_keys, cx)
}

/// Wraps a close-question strip so Tab/Left/Right step between Cancel and Confirm and Escape
/// cancels.
pub(crate) fn wrap_question_strip(
    key: &str,
    keys: StripKeys,
    strip: AnyElement,
    cx: &mut Context<Workbench>,
    cancel: impl Fn(&mut Workbench, &mut Context<Workbench>) + 'static,
) -> AnyElement {
    div()
        .id(SharedString::from(format!("question-strip-{key}")))
        .flex_none()
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
            let Some(pressed) = plain_key(event) else {
                return;
            };
            match pressed {
                "tab" | "left" | "right" => {
                    let back =
                        pressed == "left" || (pressed == "tab" && event.keystroke.modifiers.shift);
                    step_focus(&[&keys.cancel, &keys.confirm], back, window, cx);
                    cx.notify();
                }
                "escape" => cancel(this, cx),
                _ => return,
            }
            cx.stop_propagation();
        }))
        .child(strip)
        .into_any_element()
}

/// Tooltip for the composer's Stop / Send button in every state.
pub(crate) fn send_tooltip(stopping: bool, can_race: bool) -> &'static str {
    if stopping {
        "Stop agent"
    } else if can_race {
        "Send message \u{00b7} Right-click to race this prompt"
    } else {
        "Send message"
    }
}

/// Whether `pane_id` has earlier transcript messages beyond `limit`.
pub(crate) fn has_earlier(this: &Workbench, pane_id: &str, limit: usize) -> bool {
    this.state
        .agent(pane_id)
        .is_some_and(|view| view.cards.has_earlier(view.tail(limit).1))
}

/// Wraps a pane's "Load earlier" button so Tab reaches it and Enter/Space activates it.
pub(crate) fn wrap_load_earlier(
    this: &mut Workbench,
    pane_id: &str,
    inner: AnyElement,
    palette: &'static crate::theme::Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let handle = pane_keys(this, pane_id, cx).load_earlier;
    let owner = pane_id.to_owned();
    let key = SharedString::from(format!("load-earlier-key-{owner}"));
    let wrap = div().id(key).child(inner);
    crate::views::keyboard_button(wrap, (&handle, "load-earlier"), palette)
        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
            if matches!(event, ClickEvent::Keyboard(_)) {
                this.load_earlier(&owner, cx);
            }
        }))
        .into_any_element()
}

/// Computes the composer's `Controls` for `pane` to know which buttons are drawn.
pub(crate) fn composer_controls(
    this: &mut Workbench,
    pane: &Pane,
    cx: &mut Context<Workbench>,
) -> Option<Controls> {
    let pane_id = &pane.pane_id;
    let field = this.composer_field(pane_id, cx);
    let context = this
        .state
        .agent(pane_id)
        .and_then(|view| view.context_fraction());
    let connected = this.state.connection == soyeht_client::Connection::Connected;
    let harness_name = pane
        .agent
        .as_ref()
        .and_then(|agent| this.state.harness_name(&agent.harness))
        .map(str::to_owned);
    let has_draft = !field.read(cx).draft().is_blank();
    let preparing = this.staged(pane_id).is_some_and(Staged::is_preparing);
    let switching = this.state.switch_status(pane_id);
    Controls::new(
        pane,
        context,
        harness_name.as_deref(),
        can_send(has_draft, preparing),
        connected,
    )
    .map(|controls| controls.during_switch(switching.as_ref()))
}

/// The ordered Tab ring of an agent pane: composer, then drawn buttons of that pane.
pub(crate) fn pane_ring(
    this: &mut Workbench,
    pane_id: &str,
    cx: &mut Context<Workbench>,
) -> Vec<FocusHandle> {
    let Some(pane) = this.state.pane(pane_id).cloned() else {
        return Vec::new();
    };
    if pane.mode != PaneMode::Agent {
        return Vec::new();
    }
    let composer = this.input_focus(pane_id, cx);
    let keys = pane_keys(this, pane_id, cx);
    let mut ring = vec![composer];
    if let Some(req) = this
        .state
        .agent(pane_id)
        .and_then(|view| view.permission.clone())
    {
        for option in &req.options {
            ring.push(permission_handle(
                this,
                pane_id,
                &req.request_id,
                &option.option_id,
                cx,
            ));
        }
    }
    if let Some(controls) = composer_controls(this, &pane, cx) {
        ring.push(keys.attach.clone());
        match controls.action {
            Action::Stop { .. } => ring.push(keys.stop.clone()),
            Action::Send { .. } => ring.push(keys.send.clone()),
        }
    }
    let limit = this.transcript_limit(pane_id);
    if has_earlier(this, pane_id, limit) {
        ring.push(keys.load_earlier.clone());
    }
    let show_more = keys.show_more.borrow();
    for id in &show_more.drawn {
        if let Some(handle) = show_more.handles.get(id) {
            ring.push(handle.clone());
        }
    }
    ring
}

/// Scrolls an agent pane's transcript by most of a page, keeping the same pinning rule as the
/// mouse wheel.
pub(crate) fn scroll_transcript(this: &mut Workbench, pane_id: &str, up: bool) {
    let count = this
        .state
        .agent(pane_id)
        .map_or(0, |view| view.messages().len());
    let (scroll, _) = this.transcript_scroll(pane_id, count);
    let view_height = scroll.bounds().size.height;
    let max_y = scroll.max_offset().y;
    if view_height <= px(0.0) || max_y <= px(0.0) {
        return;
    }
    let line = px(pane_interior::BODY_POINT_SIZE * desktop::LINE_HEIGHT_UI);
    let step = (view_height - line).max(line);
    let mut offset = scroll.offset();
    offset.y = if up {
        (offset.y + step).min(px(0.0))
    } else {
        (offset.y - step).max(-max_y)
    };
    scroll.set_offset(offset);
}

/// Whether a sheet, menu, rename field or form currently owns the keyboard.
fn keys_blocked(this: &Workbench) -> bool {
    this.stage_covered() || this.rename.is_some() || this.form_open()
}

/// Active close-question strip on screen, if any.
fn active_strip(this: &mut Workbench, cx: &mut Context<Workbench>) -> Option<(StripId, StripKeys)> {
    if let Some((workspace_id, losing)) = this.closing_workspace.clone()
        && this
            .state
            .workspace_close_question(&workspace_id, &losing)
            .is_some()
    {
        let keys = workspace_strip_keys(this, cx);
        return Some((StripId::Workspace(workspace_id), keys));
    }
    let pane_id = this.focused_pane_shown()?.pane_id.clone();
    let (_, asked) = this.panes.get(&pane_id).and_then(PaneUi::question)?;
    let keys = pane_strip_keys(this, &pane_id, cx);
    Some((StripId::Pane(pane_id, asked_tag(asked)), keys))
}

/// Whether `handle` is of a control the agent pane on the stage draws now.
fn drawn_on_stage(this: &mut Workbench, handle: &FocusHandle, cx: &mut Context<Workbench>) -> bool {
    this.focused_pane_shown()
        .map(|pane| pane.pane_id.clone())
        .is_some_and(|pane_id| pane_ring(this, &pane_id, cx).contains(handle))
}

/// Keeps only the permission option handles of the request on screen for each pane.
fn prune_permissions(this: &mut Workbench) {
    for (pane_id, ui) in this.panes.iter_mut() {
        let Some(keys) = ui.agent_keys.as_mut() else {
            continue;
        };
        match this
            .state
            .agent(pane_id)
            .and_then(|v| v.permission.as_ref())
        {
            Some(req) => keys.permissions.retain(|(id, opt), _| {
                id == &req.request_id && req.options.iter().any(|o| &o.option_id == opt)
            }),
            None => keys.permissions.clear(),
        }
    }
}

/// Called at the start of each frame: focuses Cancel when a close-question strip opens, restores
/// focus when it closes, and returns focus to an agent pane's composer if a focused control went
/// away or belongs to a hidden pane.
pub(crate) fn settle_agent_keys(
    this: &mut Workbench,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    if settle_strip(this, window, cx) {
        prune_permissions(this);
        return;
    }
    let mut vanished = Vec::new();
    for (_, ui) in this.panes.iter_mut() {
        if let Some(keys) = ui.agent_keys.as_ref() {
            vanished.extend(std::mem::take(&mut keys.show_more.borrow_mut().vanished));
        }
    }
    let focused = window.focused(cx);
    let refocus = match &focused {
        Some(held) => {
            vanished.contains(held)
                || this
                    .panes
                    .iter()
                    .filter_map(|(_, ui)| ui.agent_keys.as_ref())
                    .any(|keys| keys.owns(held))
        }
        None => !vanished.is_empty(),
    };
    if refocus && !keys_blocked(this) {
        if let Some(pane) = this.focused_pane_shown().cloned() {
            let kept = focused.as_ref().is_some_and(|held| {
                pane.mode == PaneMode::Agent && pane_ring(this, &pane.pane_id, cx).contains(held)
            });
            if !kept {
                this.focus_input(&pane.pane_id, window, cx);
            }
        } else {
            window.focus(&this.focus, cx);
        }
    }
    prune_permissions(this);
}

/// Manages focus entry/exit for close-question strips. Returns true while a strip owns focus.
fn settle_strip(this: &mut Workbench, window: &mut Window, cx: &mut Context<Workbench>) -> bool {
    if keys_blocked(this) {
        return false;
    }
    if let Some((id, keys)) = active_strip(this, cx) {
        let same = this.open_strip.as_ref().is_some_and(|open| open.id == id);
        if !same {
            let previous = this
                .open_strip
                .as_ref()
                .map(|open| open.previous.clone())
                .unwrap_or_else(|| window.focused(cx));
            this.open_strip = Some(OpenStrip {
                id,
                keys: keys.clone(),
                previous,
            });
            window.focus(&keys.cancel, cx);
        }
        return true;
    }
    if let Some(closed) = this.open_strip.take() {
        let on_strip = window
            .focused(cx)
            .is_none_or(|held| held == closed.keys.cancel || held == closed.keys.confirm);
        if on_strip {
            if let Some(prev) = closed.previous
                && drawn_on_stage(this, &prev, cx)
            {
                window.focus(&prev, cx);
            } else if let Some(pane_id) = this.focused_pane_shown().map(|p| p.pane_id.clone()) {
                this.focus_input(&pane_id, window, cx);
            } else {
                window.focus(&this.focus, cx);
            }
        }
    }
    false
}
