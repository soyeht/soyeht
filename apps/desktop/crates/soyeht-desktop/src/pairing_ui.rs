//! What the window keeps for the pairing sheet and the list of devices (ADR 0164): the field each
//! request's code is typed in and the "Copied" mark of the link. The rules are
//! `soyeht_client::pairing`; this holds the widgets and carries what the person does to the
//! replica, through [`act`], which also sends what the replica then asks of the engine.

use crate::{
    composer_field::{ComposerEvent, ComposerField, new_field},
    theme::Palette,
    workbench::{Workbench, approval::Approval},
};
use gpui::{App, ClipboardItem, Context, Entity, FocusHandle, Focusable, Task};
use soyeht_client::{Effect, State, pairing::Rejected, timestamp};
use soyeht_protocol::client_policy::COPIED_FEEDBACK_MS;
use std::{collections::HashMap, time::Duration};

/// How long "Copied" shows after the link is copied.
const COPIED_FOR: Duration = Duration::from_millis(COPIED_FEEDBACK_MS);

#[derive(Default)]
pub(crate) struct PairingUi {
    /// The field of each request that is asked a code, made when the request first shows.
    codes: HashMap<String, Entity<ComposerField>>,
    /// Timer holding the "Copied" mark; replacing or clearing it cancels the earlier timer.
    link_copied: Option<Task<()>>,
    /// Whether the sheet was open at the last check, to restore focus when an event closes it.
    was_shown: bool,
}

impl PairingUi {
    /// The link was copied a moment ago, and the button says so.
    pub(crate) fn link_copied(&self) -> bool {
        self.link_copied.is_some()
    }

    /// The field the code of `request_id` is typed in.
    pub(crate) fn code_field(
        &mut self,
        request_id: &str,
        palette: &'static Palette,
        cx: &mut Context<Workbench>,
    ) -> Entity<ComposerField> {
        if let Some(field) = self.codes.get(request_id) {
            return field.clone();
        }
        let field = new_field(palette, cx);
        let id = request_id.to_owned();
        cx.subscribe(&field, move |this, _, event: &ComposerEvent, cx| {
            if *event == ComposerEvent::Submit {
                decide(this, &id, true, cx);
            } else if *event == ComposerEvent::Dismiss {
                close(this, cx);
            }
        })
        .detach();
        self.codes.insert(request_id.to_owned(), field.clone());
        field
    }

    /// Allows or denies `request_id`, with the code in its field. A decision the replica does not
    /// send (not six digits, no code to compare) says why in the request itself.
    fn decide(
        &mut self,
        state: &mut State,
        request_id: &str,
        approve: bool,
        cx: &mut App,
    ) -> Vec<Effect> {
        let typed = self
            .codes
            .get(request_id)
            .map(|field| field.read(cx).draft().text().to_owned())
            .unwrap_or_default();
        match state.decide_pairing(request_id, approve, &typed) {
            Ok(effects) => {
                // The code has gone to the engine: it is not kept in a field.
                if let Some(field) = self.codes.get(request_id) {
                    field.update(cx, |field, cx| field.clear(cx));
                }
                effects
            }
            Err(Rejected::MalformedCode | Rejected::NoComparison | Rejected::Unavailable) => {
                Vec::new()
            }
        }
    }

    /// Puts the link of the window on the clipboard and shows "Copied" for a moment.
    fn copy_link(&mut self, link: String, cx: &mut Context<Workbench>) {
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        // Replacing the task cancels any earlier timer so it cannot clear the newer mark.
        self.link_copied = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED_FOR).await;
            // ignored: once the window is gone nobody waits for the mark to go.
            let _ = this.update(cx, |this, cx| {
                this.pairing_ui.link_copied = None;
                cx.notify();
            });
        }));
    }
}

/// Whether this window decides who pairs with the machine in view, who is revoked there and when the
/// notice of the devices added goes. A machine reached by `ssh` decides that itself (contract 22,
/// section 3): the view offers none of it, and the actions below do nothing, whatever asked for them.
pub(crate) fn decides_here(this: &Workbench) -> bool {
    !this.machines.in_view_by_ssh()
}

/// Carries out what the person did: `change` alters the replica and the widgets, and what it
/// returns is what the replica now asks of the engine.
fn act(
    this: &mut Workbench,
    cx: &mut Context<Workbench>,
    change: impl FnOnce(&mut PairingUi, &mut State, &mut Context<Workbench>) -> Vec<Effect>,
) {
    let effects = change(&mut this.pairing_ui, &mut this.state, cx);
    this.run_effects(effects);
    cx.notify();
}

/// Whether `key` closes the sheet. Every other key is the field's, or nobody's.
pub(crate) fn closes_sheet(key: &str) -> bool {
    key == "escape"
}

/// The focus handle of the open pairing sheet: the first waiting request's code field, or the
/// window so Escape reaches the sheet.
pub(crate) fn sheet_focus(this: &mut Workbench, cx: &mut Context<Workbench>) -> FocusHandle {
    let waiting = this.state.pairing.offers_code().then(|| {
        this.state
            .pairing
            .requests()
            .iter()
            .find(|request| !request.closed && request.comparison.is_some())
            .map(|request| request.request_id.clone())
    });
    match waiting.flatten() {
        Some(id) => this
            .pairing_ui
            .code_field(&id, this.theme.palette(), cx)
            .focus_handle(cx),
        None => this.focus.clone(),
    }
}

/// The person chose "Pair a phone", or asked for a new window.
pub(crate) fn open(this: &mut Workbench, cx: &mut Context<Workbench>) {
    if decides_here(this) {
        act(this, cx, |ui, state, _| {
            let effects = state.open_pairing();
            ui.was_shown = state.pairing.shown();
            effects
        });
        this.focus_pane_or_window(cx);
    }
}

/// The person confirmed the tailnet change a pairing was refused for.
pub(crate) fn confirm_tailnet(this: &mut Workbench, cx: &mut Context<Workbench>) {
    if decides_here(this) {
        act(this, cx, |_, state, _| state.confirm_tailnet());
    }
}

/// The person closed the sheet. A request still waiting stays in the list of devices.
pub(crate) fn close(this: &mut Workbench, cx: &mut Context<Workbench>) {
    act(this, cx, |ui, state, _| {
        state.pairing.close();
        ui.link_copied = None;
        ui.was_shown = false;
        Vec::new()
    });
    this.focus_pane_or_window(cx);
}

pub(crate) fn decide(wb: &mut Workbench, id: &str, approve: bool, cx: &mut Context<Workbench>) {
    if !decides_here(wb) {
        return;
    }
    let card = Approval::Pairing(id.to_owned());
    let now = cx.background_executor().now();
    // Denying a device never waits: it gives nothing away, and the list denies too.
    if !approve || wb.approvals.may_answer(&card, now) {
        act(wb, cx, |ui, state, cx| ui.decide(state, id, approve, cx));
    }
}

/// The person dismisses a request that is over.
pub(crate) fn dismiss(this: &mut Workbench, request_id: &str, cx: &mut Context<Workbench>) {
    act(this, cx, |_, state, _| {
        state.pairing.dismiss(request_id);
        Vec::new()
    });
}

pub(crate) fn ask_to_revoke(this: &mut Workbench, device_id: &str, cx: &mut Context<Workbench>) {
    if decides_here(this) {
        act(this, cx, |_, state, _| state.ask_to_revoke(device_id));
    }
}

pub(crate) fn cancel_revoke(this: &mut Workbench, cx: &mut Context<Workbench>) {
    act(this, cx, |_, state, _| {
        state.pairing.cancel_revoke();
        Vec::new()
    });
}

pub(crate) fn dismiss_revoke_failure(this: &mut Workbench, cx: &mut Context<Workbench>) {
    act(this, cx, |_, state, _| {
        state.pairing.dismiss_revoke_failure();
        Vec::new()
    });
}

/// The person confirmed revoking the device, and whether the panes it made are closed with it.
pub(crate) fn confirm_revoke(this: &mut Workbench, close_panes: bool, cx: &mut Context<Workbench>) {
    if decides_here(this) {
        act(this, cx, |_, state, _| state.confirm_revoke(close_panes));
    }
}

/// The person dismissed the notice of devices added.
pub(crate) fn dismiss_notice(this: &mut Workbench, cx: &mut Context<Workbench>) {
    if decides_here(this) {
        act(this, cx, |_, state, _| state.dismiss_notice());
    }
}

pub(crate) fn copy_link(this: &mut Workbench, link: String, cx: &mut Context<Workbench>) {
    this.pairing_ui.copy_link(link, cx);
    cx.notify();
}

/// Called each time the window applies events: the window's end is looked at, the fields of
/// requests that are gone are dropped, and the first request that asks for a code takes the
/// keyboard when it arrives, so that the person can type at once.
pub(crate) fn settle(this: &mut Workbench, cx: &mut Context<Workbench>) {
    this.state.pairing.tick(timestamp::now());
    let live = |id: &str| {
        this.state.pairing.requests().iter().any(|request| {
            request.request_id == id && !request.closed && request.comparison.is_some()
        })
    };
    let before = this.pairing_ui.codes.len();
    this.pairing_ui.codes.retain(|id, _| live(id));
    let shown = this.state.pairing.shown();
    let closed = std::mem::replace(&mut this.pairing_ui.was_shown, shown) && !shown;
    if closed {
        this.pairing_ui.link_copied = None;
    }
    if closed || (shown && this.pairing_ui.codes.len() < before) {
        this.focus_pane_or_window(cx);
    }
    if !shown || !this.state.pairing.offers_code() {
        return;
    }
    let waiting = this
        .state
        .pairing
        .requests()
        .iter()
        .find(|request| {
            !request.closed
                && request.comparison.is_some()
                && !this.pairing_ui.codes.contains_key(&request.request_id)
        })
        .map(|request| request.request_id.clone());
    if let Some(id) = waiting {
        let palette = this.theme.palette();
        let field = this.pairing_ui.code_field(&id, palette, cx);
        this.focus_field_when_drawn(&field, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Context, Workbench, ask_to_revoke, closes_sheet, confirm_revoke, confirm_tailnet, decide,
        dismiss_notice, open,
    };
    use crate::workbench::machines::testing;
    use gpui::TestAppContext;
    use soyeht_client::pairing::{Event, Phase, Refusal};

    #[gpui::test]
    fn nothing_is_paired_or_revoked_from_here_on_a_machine_reached_by_ssh(cx: &mut TestAppContext) {
        for (by_ssh, happens) in [(true, false), (false, true)] {
            testing::window(cx, by_ssh).update(cx, |this, cx| {
                testing::tell_of_devices(this, cx);
                // What is asked of the engine is asked with a change of the replica, so a replica
                // that did not change asked for nothing.
                let asks = |this: &mut Workbench, cx: &mut Context<Workbench>| {
                    confirm_tailnet(this, cx);
                    let confirmed = this.state.pairing.phase() != &Phase::Closed;
                    this.state.pairing.close();
                    open(this, cx);
                    let opened = this.state.pairing.phase() != &Phase::Closed;
                    decide(this, "r", false, cx);
                    let decided = this.state.pairing.requests()[0].deciding;
                    ask_to_revoke(this, "d", cx);
                    let asked = this.state.pairing.revoking().is_some();
                    let _command = this.state.pairing.ask_to_revoke("d");
                    confirm_revoke(this, false, cx);
                    let revoked = this.state.pairing.revoking().is_none();
                    let refusal = Refusal {
                        kind: None,
                        message: "gone".to_owned(),
                    };
                    this.state.pairing.apply(Event::NoticeFailed { refusal });
                    dismiss_notice(this, cx);
                    let dismissed = this.state.pairing.notice_failure().is_none();
                    [confirmed, opened, decided, asked, revoked, dismissed]
                };
                assert_eq!(asks(this, cx), [happens; 6]);
            });
        }
    }

    #[test]
    fn only_escape_is_taken_from_the_field_the_code_is_typed_in() {
        assert!(closes_sheet("escape"));
        for key in ["1", "backspace", "enter", "tab", "v", "left"] {
            assert!(!closes_sheet(key), "{key}");
        }
    }
}

#[cfg(test)]
mod copy_tests;
