//! "Trust this folder?": the sheet the window puts over the stage the first time a workspace whose
//! folder has no answer yet is the one in front. Keep restricted is the default answer (the filled
//! button); closing the sheet puts the question off until the application restarts and leaves the
//! folder restricted. The words are the shared client policy's, and which workspace is asked about
//! is the client state's (`State::trust_prompt`).

use super::{conflict::approval_button, prelude::*, sheet};
use crate::{
    theme::{desktop, pane_interior, sheet as sheet_tokens, type_scale},
    workbench::approval::Approval,
};
use gpui::FocusHandle;
use soyeht_client::Command;
use soyeht_protocol::{
    ProjectTrustChoice as Trust,
    client_policy::{
        PROJECT_TRUST_RESTRICT, PROJECT_TRUST_SUMMARY, PROJECT_TRUST_TITLE, PROJECT_TRUST_TRUST,
    },
};

/// The sheet's width and the most it may be tall in a window of `window` points: as wide as the
/// other sheets of the window, and never more than the window less its margins.
pub(crate) fn sheet_extent(window: (f32, f32)) -> (f32, f32) {
    let room = |side: f32| (side - 2.0 * desktop::PREFERENCES_INSET).max(0.0);
    (sheet_tokens::WIDTH.min(room(window.0)), room(window.1))
}

/// Focus handles for the buttons of "Trust this folder?" for one workspace.
#[derive(Clone)]
pub(crate) struct TrustKeys {
    workspace_id: String,
    pub(crate) trust: FocusHandle,
    pub(crate) restrict: FocusHandle,
}

impl TrustKeys {
    pub(crate) fn owns(&self, handle: &FocusHandle) -> bool {
        self.trust == *handle || self.restrict == *handle
    }
}

impl Workbench {
    /// Focus handles for the trust prompt of `workspace_id`, recreated when the workspace changes
    /// so focus always resets to "Keep restricted".
    pub(crate) fn trust_keys(&mut self, workspace_id: &str, cx: &mut Context<Self>) -> TrustKeys {
        if let Some(keys) = self
            .trust_keys
            .as_ref()
            .filter(|keys| keys.workspace_id == workspace_id)
        {
            return keys.clone();
        }
        let keys = TrustKeys {
            workspace_id: workspace_id.to_owned(),
            trust: cx.focus_handle(),
            restrict: cx.focus_handle(),
        };
        self.trust_keys = Some(keys.clone());
        keys
    }

    /// The sheet while the person has to decide about the workspace in front, drawn over the
    /// whole window.
    pub(super) fn trust_prompt_sheet(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (workspace_id, path) = {
            let workspace = self.state.trust_prompt()?;
            (workspace.workspace_id.clone(), workspace.path.clone())
        };
        let keys = self.trust_keys(&workspace_id, cx);
        let palette = self.theme.palette();
        if self.front_modal() == Some(crate::workbench::Modal::Trust) {
            self.approvals.shown(
                Approval::Trust(workspace_id.clone()),
                cx.background_executor().now(),
            );
        }
        let (width, height) = sheet_extent((self.window.width, self.window.height));
        let header = sheet::header(
            palette,
            PROJECT_TRUST_TITLE,
            path,
            close_button("trust-prompt-close", palette)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.defer_trust_prompt(cx))),
        );
        let buttons = sheet::footer()
            .child(self.trust_choice(&workspace_id, Trust::Trusted, &keys.trust, cx))
            .child(self.trust_choice(&workspace_id, Trust::Restricted, &keys.restrict, cx));
        let card = sheet::panel(palette, "trust-prompt", (width, height))
            .child(header)
            .child(
                ui_text(FontWeight::NORMAL, type_scale::CONTROL)
                    .text_color(rgb(palette.secondary))
                    .child(PROJECT_TRUST_SUMMARY),
            )
            .child(buttons);
        Some(
            sheet::centered_layer(palette)
                .id("trust-prompt-overlay")
                .occlude()
                .child(card)
                .into_any_element(),
        )
    }

    /// An answer of the sheet: the default one filled, the other raised, keyed to the workspace.
    fn trust_choice(
        &self,
        ws: &str,
        trust: Trust,
        handle: &FocusHandle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme.palette();
        let (kind, text, default) = match trust {
            Trust::Trusted => ("trust-prompt-trust", PROJECT_TRUST_TRUST, false),
            Trust::Restricted => ("trust-prompt-restrict", PROJECT_TRUST_RESTRICT, true),
        };
        let workspace_id = ws.to_owned();
        let button = sheet::button(palette, id(kind, ws), default)
            .cursor_pointer()
            .active(|style| style.opacity(pane_interior::PRESSED_OPACITY));
        approval_button(
            button,
            (handle, kind),
            (Approval::Trust(workspace_id.clone()), kind.to_owned()),
            palette,
            cx,
            move |this, cx| this.answer_trust_prompt(&workspace_id, trust.clone(), cx),
        )
        .child(text)
        .into_any_element()
    }

    /// The person answered for `id`: ignored if the sheet now asks about another workspace or has
    /// not armed yet.
    pub(crate) fn answer_trust_prompt(&mut self, id: &str, trust: Trust, cx: &mut Context<Self>) {
        let asked = self
            .state
            .trust_prompt()
            .is_some_and(|workspace| workspace.workspace_id == id);
        if asked {
            let workspace_id = id.to_owned();
            let answer = Command::SetProjectTrust {
                workspace_id,
                trust,
            };
            self.send_answer(Approval::Trust(id.to_owned()), answer, cx);
        }
    }

    /// The person asked, from the marker beside the tabs, to be asked again.
    pub(crate) fn reopen_trust_prompt(&mut self, cx: &mut Context<Self>) {
        self.state.reopen_trust_prompt();
        cx.notify();
    }

    /// The person closed the sheet without answering.
    pub(crate) fn defer_trust_prompt(&mut self, cx: &mut Context<Self>) {
        self.state.defer_trust_prompt();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window_size::MINIMUM;

    #[test]
    fn the_sheet_has_its_width_in_a_window_with_room() {
        let (width, height) = sheet_extent((1280.0, 800.0));
        assert_eq!(width, sheet_tokens::WIDTH);
        assert_eq!(height, 800.0 - 2.0 * desktop::PREFERENCES_INSET);
    }

    #[test]
    fn the_sheet_fits_the_smallest_window_the_app_opens_in() {
        let (width, height) = sheet_extent(MINIMUM);
        assert!(width + 2.0 * desktop::PREFERENCES_INSET <= MINIMUM.0);
        assert!(height + 2.0 * desktop::PREFERENCES_INSET <= MINIMUM.1);
        assert!(width > 0.0 && height > 0.0);
    }

    #[test]
    fn the_sheet_shrinks_with_a_window_narrower_than_it_and_never_goes_negative() {
        let (width, _) = sheet_extent((400.0, 440.0));
        assert_eq!(width, 400.0 - 2.0 * desktop::PREFERENCES_INSET);
        assert_eq!(sheet_extent((10.0, 10.0)), (0.0, 0.0));
    }
}
