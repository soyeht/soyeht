//! The questions asked in a line before something is lost: closing a pane or a workspace, and
//! starting an avatar pane's conversation over. They are the Mac's alerts, with the same words,
//! Cancel and the word that answers yes.

use super::{
    cards::{Role, button},
    editor::strip,
    ui::{grow, id, pressable},
};
use crate::{theme::Palette, workbench::Workbench};
use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, div};
use soyeht_client::{pane_close::Closing, pane_reset};

impl Workbench {
    /// The question closing a pane asks, in a line under its header: the Mac's alert, with the
    /// same words, and Cancel and the close word for answers.
    pub(super) fn close_question(
        &mut self,
        pane_id: &str,
        closing: &Closing,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = pane_id.to_owned();
        close_question_strip(pane_id, closing, palette, cx, move |this, close, cx| {
            this.answer_close(&owner, close, cx);
        })
    }

    /// The question starting an avatar pane's conversation over asks, where closing asks.
    pub(super) fn start_over_question(
        &mut self,
        pane_id: &str,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = pane_id.to_owned();
        let key = format!("new-conversation-{pane_id}");
        let question = pane_reset::confirmation();
        close_question_strip(&key, &question, palette, cx, move |this, start, cx| {
            this.answer_start_over(&owner, start, cx);
        })
    }

    /// The question closing a workspace asks, in a line under the top bar, while the person has
    /// not answered it. A workspace the engine closed meanwhile takes its question with it.
    pub(super) fn workspace_close_question(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let palette = self.theme.palette();
        let workspace_id = self.closing_workspace.clone()?;
        let Some(closing) = self.workspace_question(&workspace_id) else {
            self.closing_workspace = None;
            return None;
        };
        Some(close_question_strip(
            &format!("workspace-close-{workspace_id}"),
            &closing,
            palette,
            cx,
            |this, close, cx| this.answer_workspace_close(close, cx),
        ))
    }
}

/// The line that asks `closing` and takes Cancel or the close word for an answer; `answer`
/// gets whether to close. `key` tells its buttons from those of other questions on the screen.
pub(super) fn close_question_strip(
    key: &str,
    closing: &Closing,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
    answer: impl Fn(&mut Workbench, bool, &mut Context<Workbench>) + Clone + 'static,
) -> AnyElement {
    let Closing::Confirm {
        title,
        message,
        confirm_title,
    } = closing
    else {
        return div().into_any_element();
    };
    let mut answers = Vec::new();
    for (close, role, text) in [
        (false, Role::Secondary, "Cancel"),
        (true, Role::Destructive, confirm_title.as_str()),
    ] {
        let answer = answer.clone();
        answers.push(pressable(
            button(id(text, key), role, text, palette),
            true,
            cx,
            move |this, cx| answer(this, close, cx),
        ));
    }
    strip(palette)
        .child(grow().child(SharedString::from(format!("{title} {message}"))))
        .children(answers)
        .into_any_element()
}
