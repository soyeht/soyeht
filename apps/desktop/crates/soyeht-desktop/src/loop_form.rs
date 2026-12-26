//! The loop panel of an agent pane: what the person has edited and not applied yet, and what
//! applying it does. The words and the rules are `soyeht_client::loops`.

use crate::composer_field::{ComposerEvent, ComposerField, new_field};
use crate::open_menu::Menu;
use crate::workbench::Workbench;
use gpui::{Context, Entity};
use soyeht_client::loops::{Choice, Panel};
use soyeht_protocol::{AgentPaneRole, LoopStopWhen, Pane};

/// The panel being edited and the field of its prompt.
pub(crate) struct LoopForm {
    pub panel: Panel,
    pub prompt: Entity<ComposerField>,
    pub submitting: Option<u64>,
}

impl Workbench {
    pub(crate) fn loop_form(&self, pane_id: &str) -> Option<&LoopForm> {
        self.panes.get(pane_id)?.loop_form.as_ref()
    }

    fn loop_form_mut(&mut self, pane_id: &str) -> Option<&mut LoopForm> {
        self.panes.get_mut(pane_id)?.loop_form.as_mut()
    }

    /// Makes the panel of `pane` from its loop the first time it is drawn after opening.
    pub(crate) fn ensure_loop_form(&mut self, pane: &Pane, cx: &mut Context<Self>) {
        if self.loop_form(&pane.pane_id).is_none() {
            let panel = Panel::open(pane, self.state.loop_of(&pane.pane_id));
            let prompt = new_field(self.theme.palette(), cx);
            prompt.update(cx, |field, cx| field.insert(&panel.form.prompt, cx));
            // Return in the prompt adds a line, as in any text area.
            cx.subscribe(
                &prompt,
                |this, field, event: &ComposerEvent, cx| match event {
                    ComposerEvent::Submit => field.update(cx, |field, cx| field.insert("\n", cx)),
                    ComposerEvent::Dismiss => this.close_menu(cx),
                    // A prompt takes text only.
                    ComposerEvent::Attach => {}
                },
            )
            .detach();
            self.panes.of(&pane.pane_id).loop_form = Some(LoopForm {
                panel,
                prompt,
                submitting: None,
            });
        }
    }

    pub(crate) fn toggle_loop(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        self.edit_loop(pane_id, cx, Panel::toggle_enabled);
    }

    pub(crate) fn show_choices(&mut self, pane_id: &str, choice: Choice, cx: &mut Context<Self>) {
        self.edit_loop(pane_id, cx, |panel| panel.show_choices(choice));
    }

    pub(crate) fn pick_interval(&mut self, pane_id: &str, seconds: u32, cx: &mut Context<Self>) {
        self.edit_loop(pane_id, cx, |panel| panel.pick_interval(seconds));
    }

    pub(crate) fn pick_rounds(&mut self, pane_id: &str, rounds: u32, cx: &mut Context<Self>) {
        self.edit_loop(pane_id, cx, |panel| panel.pick_rounds(rounds));
    }

    pub(crate) fn pick_stop(
        &mut self,
        pane_id: &str,
        stop_when: LoopStopWhen,
        cx: &mut Context<Self>,
    ) {
        self.edit_loop(pane_id, cx, |panel| panel.pick_stop(stop_when));
    }

    pub(crate) fn pick_role(&mut self, pane_id: &str, role: AgentPaneRole, cx: &mut Context<Self>) {
        self.edit_loop(pane_id, cx, |panel| panel.pick_role(role));
    }

    fn edit_loop(
        &mut self,
        pane_id: &str,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Panel),
    ) {
        if let Some(form) = self.loop_form_mut(pane_id) {
            change(&mut form.panel);
            cx.notify();
        }
    }

    /// Applies the panel: the pane's role when it changed, then its loop.
    pub(crate) fn apply_loop(&mut self, pane: &Pane, cx: &mut Context<Self>) {
        let ticket = self.next_ticket();
        let Some(form) = self.loop_form(&pane.pane_id) else {
            return;
        };
        if form.submitting.is_some() {
            return;
        }
        let prompt = form.prompt.read(cx).draft().text().to_owned();
        let Some(requests) = form.panel.apply(pane, &prompt, ticket) else {
            return;
        };
        if requests.into_iter().all(|request| self.send(request))
            && let Some(form) = self.loop_form_mut(&pane.pane_id)
        {
            form.submitting = Some(ticket);
        }
        cx.notify();
    }

    pub(crate) fn loop_applied(&mut self, pane_id: &str, ticket: u64, cx: &mut Context<Self>) {
        if self
            .loop_form(pane_id)
            .is_some_and(|form| form.submitting == Some(ticket))
            && self.menus.is_open(&Menu::Loop(pane_id.to_owned()))
        {
            if let Some(ui) = self.panes.get_mut(pane_id) {
                ui.loop_form = None;
            }
            self.close_menu(cx);
        }
    }

    pub(crate) fn loop_apply_failed(&mut self, ticket: u64) {
        for pane in self.state.panes() {
            let ui = self.panes.get_mut(&pane.pane_id);
            if let Some(form) = ui.and_then(|ui| ui.loop_form.as_mut()) {
                form.submitting.take_if(|sent| *sent == ticket);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tasks_ui::tests::assert_ticketed_form, workbench::machines::testing};
    use gpui::TestAppContext;
    use serde_json::json;
    use soyeht_client::Event;
    use soyeht_protocol::LoopConfig;

    #[gpui::test]
    fn the_panel_keeps_its_text_after_a_refusal_and_closes_after_loop_set(cx: &mut TestAppContext) {
        let snapshot = testing::snapshot("agent");
        let pane = snapshot.panes[0].clone();
        let pane_id = pane.pane_id.clone();
        let menu = Menu::Loop(pane_id.clone());
        let config: LoopConfig = testing::typed(json!({
            "prompt": "keep me", "interval": 60, "maxRounds": 10,
            "stopWhen": "round_limit", "enabled": true,
        }));
        assert_ticketed_form(
            cx,
            {
                let pane = pane.clone();
                let menu = menu.clone();
                move |this, cx| {
                    testing::tell(this, vec![Event::Connected(snapshot)], cx);
                    this.toggle_menu(menu, cx);
                    this.ensure_loop_form(&pane, cx);
                    let prompt = this.loop_form(&pane.pane_id).unwrap().prompt.clone();
                    prompt.update(cx, |field, cx| field.replace("keep me", cx));
                    this.toggle_loop(&pane.pane_id, cx);
                }
            },
            move |this, cx| this.apply_loop(&pane, cx),
            {
                let pane_id = pane_id.clone();
                move |this| {
                    this.menus
                        .is_open(&menu)
                        .then(|| this.loop_form(&pane_id).map(|form| form.submitting))
                        .flatten()
                }
            },
            {
                let pane_id = pane_id.clone();
                move |this, cx| {
                    let form = this.loop_form(&pane_id).unwrap();
                    assert_eq!(form.prompt.read(cx).draft().text(), "keep me");
                }
            },
            move |ticket| Event::LoopSet {
                pane_id: pane_id.clone(),
                config: config.clone(),
                ticket,
            },
        );
    }
}
