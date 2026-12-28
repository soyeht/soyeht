//! The flat strip at the top of a terminal pane showing a waiting, held, or needs-you message
//! from another agent (contract 29, R25). Selection, wording, and button eligibility live in
//! `soyeht_client::terminal_messages`; this module only draws and forwards actions.

use super::{
    cards::{Role, button},
    prelude::*,
    ui,
};
use crate::theme::{Palette, desktop, pane_interior, radius, space, type_scale};
use gpui::MouseButton;
use soyeht_client::{Command, terminal_messages::Strip};

/// Draws the terminal-messages strip over the top of a terminal's screen, or `None` when empty.
pub(super) fn strip(
    pane_id: &str,
    palette: &'static Palette,
    workbench: &Workbench,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    let shown = Shown {
        strip: workbench.state.terminal_message_strip(pane_id)?,
        pane_id,
        palette,
    };
    Some(
        row()
            .id(id("terminal-messages", pane_id))
            .debug_selector(|| "terminal-message-strip".to_owned())
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .occlude()
            .cursor_default()
            .min_w_0()
            .items_start()
            .gap(px(space::X8))
            .px(px(space::X10))
            .py(px(space::X7))
            .bg(rgb(palette.canvas))
            .border_b_1()
            .border_color(rgb(palette.well))
            .own_press()
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(shown.summary().children(shown.dismiss_all(cx)))
            .child(shown.actions(cx))
            .into_any_element(),
    )
}

/// The strip of one pane, as it is drawn now.
struct Shown<'a> {
    strip: Strip,
    pane_id: &'a str,
    palette: &'static Palette,
}

impl Shown<'_> {
    fn summary(&self) -> Div {
        let (strip, palette) = (&self.strip, self.palette);
        let line = div()
            .truncate()
            .flex_1()
            .min_w_0()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(type_scale::CONTROL))
            .text_color(rgb(palette.ink))
            .child(SharedString::from(strip.line.clone()));
        let more = (strip.more > 0)
            .then(|| small(palette.secondary, format!("+{} more", strip.more)).flex_none());
        let why = if strip.needs_you {
            palette.accent
        } else {
            palette.secondary
        };
        let failure = strip.failure.clone().map(|failure| {
            small(palette.warning(), failure)
                .debug_selector(|| "terminal-message-failure".to_owned())
        });
        column()
            .gap(px(space::X2))
            .flex_1()
            .min_w_0()
            .child(
                row()
                    .min_w_0()
                    .gap(px(space::X6))
                    .child(line)
                    .children(more),
            )
            .child(small(why, strip.reason))
            .children(failure)
    }

    fn actions(&self, cx: &mut Context<Workbench>) -> Div {
        let (strip, palette, enabled) = (&self.strip, self.palette, !self.strip.busy);
        let paste = strip.can_paste.then(|| {
            let (owner, message_id) = (self.pane_id.to_owned(), strip.message_id.clone());
            let tip = format!("Paste message from {}", strip.sender_name);
            button(id("tm-paste", &owner), Role::Primary, "Paste", palette)
                .debug_selector(|| "terminal-message-paste".to_owned())
                .tooltip(ui::hint(tip, palette))
                .when(!enabled, |b| b.opacity(pane_interior::DISABLED_OPACITY))
                .own_press()
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if enabled {
                        call(this, &owner, |ticket| paste_of(&owner, &message_id, ticket));
                        this.focus_pane(&owner, window, cx);
                    }
                }))
        });
        let dismiss = strip.can_dismiss.then(|| {
            let key = id("tm-dismiss", self.pane_id);
            let tip = format!("Dismiss message from {}", strip.sender_name);
            let control = button(key, Role::Secondary, "Dismiss", palette)
                .debug_selector(|| "terminal-message-dismiss".to_owned())
                .tooltip(ui::hint(tip, palette));
            self.dismisses(control, Some(strip.message_id.clone()), None, cx)
        });
        row()
            .flex_none()
            .gap(px(space::X6))
            .children(paste)
            .children(dismiss)
    }

    /// Dismiss for every message of the shown sender, when it has several.
    fn dismiss_all(&self, cx: &mut Context<Workbench>) -> Option<gpui::Stateful<Div>> {
        let (palette, enabled) = (self.palette, !self.strip.busy);
        let sender = self.strip.dismiss_all_from.as_ref()?;
        let tip = format!("Dismiss all messages from {sender}");
        let label = small(palette.secondary, format!("Dismiss all from {sender}")).truncate();
        let control = row()
            .id(id("tm-dismiss-all", self.pane_id))
            .flex_none()
            .self_start()
            .max_w(px(desktop::PANE_TITLE_MAX_WIDTH))
            .px(px(space::X6))
            .py(px(space::X2))
            .rounded(px(radius::COMPACT))
            .when(enabled, |b| {
                b.cursor_pointer().hover(|s| s.bg(rgb(palette.hover)))
            })
            .debug_selector(|| "terminal-message-dismiss-all".to_owned())
            .tooltip(ui::hint(tip, palette))
            .child(label);
        Some(self.dismisses(control, None, Some(self.strip.source_pane_id.clone()), cx))
    }

    /// `control` dismisses the message `message_id`, or every one of the pane `source_pane_id`.
    fn dismisses(
        &self,
        control: gpui::Stateful<Div>,
        message_id: Option<String>,
        source_pane_id: Option<String>,
        cx: &mut Context<Workbench>,
    ) -> gpui::Stateful<Div> {
        let owner = self.pane_id.to_owned();
        ui::pressable(control, !self.strip.busy, cx, move |this, cx| {
            call(this, &owner, |ticket| Command::DismissTerminalMessage {
                pane_id: owner.clone(),
                message_id: message_id.clone(),
                source_pane_id: source_pane_id.clone(),
                ticket,
            });
            cx.notify();
        })
    }
}

/// A line of the strip in the small size.
fn small(color: u32, text: impl Into<SharedString>) -> Div {
    let line = div().min_w_0().text_size(px(type_scale::SMALL));
    line.text_color(rgb(color)).child(text.into())
}

/// Sends the Paste or Dismiss that `command` makes, and holds the strip's buttons until it ends.
fn call(this: &mut Workbench, pane_id: &str, command: impl FnOnce(u64) -> Command) {
    let ticket = this.next_ticket();
    this.state.begin_terminal_message_call(pane_id, ticket);
    this.send_telling(command(ticket));
}

fn paste_of(pane_id: &str, message_id: &str, ticket: u64) -> Command {
    Command::PasteTerminalMessage {
        pane_id: pane_id.to_owned(),
        message_id: message_id.to_owned(),
        ticket,
    }
}

#[cfg(test)]
mod tests {
    use crate::workbench::machines::testing;

    use super::*;
    use gpui::{Entity, Modifiers, TestAppContext};
    use soyeht_client::{Error, Event};
    use soyeht_protocol::{
        AgentMessageReason, AgentMessageSource, EngineCapability, ErrorData, ErrorKind, RpcError,
        TerminalMessageItem, TerminalMessageState, error_code,
    };

    fn queued_message() -> TerminalMessageItem {
        TerminalMessageItem {
            message_id: "m:F8C1".to_owned(),
            prompt_id: "p1".to_owned(),
            source: AgentMessageSource {
                pane_id: "sender".to_owned(),
                name: "Chief".to_owned(),
                harness: "worker-harness".to_owned(),
                kind: None,
                workspace_name: None,
            },
            state: TerminalMessageState::Queued,
            reason: Some(AgentMessageReason::ByHand),
            preview: "Check the failing test".to_owned(),
            accepted_at: "2026-12-28T00:00:00Z".to_owned(),
            attempts: 0,
        }
    }

    fn snapshot_with(capable: bool) -> soyeht_client::Snapshot {
        let mut shot = testing::snapshot("terminal");
        shot.panes[0].terminal_messages = Some(vec![queued_message()]);
        if capable {
            shot.capabilities =
                vec![serde_json::to_value(EngineCapability::TerminalMessages).unwrap()];
        }
        shot
    }

    /// A window on a terminal with a message, of an engine that offers the strip or does not.
    fn window_of(cx: &mut TestAppContext, capable: bool) -> Entity<Workbench> {
        let wb = testing::window(cx, false);
        connect(&wb, cx, capable);
        wb
    }

    fn connect(wb: &Entity<Workbench>, cx: &mut TestAppContext, capable: bool) {
        let connected = Event::Connected(snapshot_with(capable));
        wb.update(cx, |this, cx| testing::tell(this, vec![connected], cx));
    }

    #[gpui::test]
    fn strip_draws_only_when_engine_offers_capability(cx: &mut TestAppContext) {
        let wb = window_of(cx, false);
        assert!(!testing::draws(cx, &wb, "terminal-message-strip"));
        connect(&wb, cx, true);
        assert!(testing::draws(cx, &wb, "terminal-message-strip"));
    }

    #[gpui::test]
    fn strip_overlays_terminal_without_changing_its_bounds(cx: &mut TestAppContext) {
        let wb = window_of(cx, false);
        let window = testing::draw(cx, &wb);
        assert!(window.debug_bounds("terminal-message-strip").is_none());
        let without = window.debug_bounds("terminal-screen").unwrap();

        wb.update_in(window, |this, _, cx| {
            testing::tell(this, vec![Event::Connected(snapshot_with(true))], cx);
        });
        window.run_until_parked();
        let with = window.debug_bounds("terminal-screen").unwrap();
        let strip = window.debug_bounds("terminal-message-strip").unwrap();
        assert_eq!(with, without);
        assert_eq!(strip.top(), with.top());
        assert_eq!(strip.left(), with.left());
        assert_eq!(strip.right(), with.right());
    }

    #[gpui::test]
    fn paste_sends_command_focuses_terminal_and_refusal_stays_on_screen(cx: &mut TestAppContext) {
        let wb = window_of(cx, true);
        let window = testing::draw(cx, &wb);
        let paste = window.debug_bounds("terminal-message-paste").unwrap();
        window.simulate_click(paste.center(), Modifiers::default());

        let sent = wb.update_in(window, |this, window, _| {
            assert!(this.focus.is_focused(window));
            assert!(this.state.terminal_message_strip("t").unwrap().busy);
            this.sent
                .iter()
                .find(|cmd| matches!(cmd, Command::PasteTerminalMessage { .. }))
                .cloned()
                .unwrap()
        });
        assert!(matches!(
            &sent,
            Command::PasteTerminalMessage { pane_id, message_id, .. }
                if pane_id == "t" && message_id == "m:F8C1"
        ));

        let refusal = Error::Remote(RpcError {
            code: error_code(&ErrorKind::HarnessBusy),
            message: "A question is open in the terminal".to_owned(),
            data: ErrorData {
                kind: ErrorKind::HarnessBusy,
                detail: None,
                retry_after_sec: None,
                move_reason: None,
                side: None,
            },
        });
        assert!(sent.failure_is_shown_in_place(&refusal));
        let failed = sent.failure(&refusal).unwrap();
        wb.update_in(window, |this, _, cx| {
            testing::tell(this, vec![failed], cx);
            assert!(this.state.problem().is_none());
            let strip = this.state.terminal_message_strip("t").unwrap();
            assert!(!strip.busy);
            assert_eq!(strip.message_id, "m:F8C1");
            assert_eq!(
                strip.failure.as_deref(),
                Some("A question is open in the terminal")
            );
        });
        window.run_until_parked();
        assert!(window.debug_bounds("terminal-message-failure").is_some());
    }
}
