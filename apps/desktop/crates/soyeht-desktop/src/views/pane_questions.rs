//! The line that asks before something is lost: closing a pane or a workspace, and starting an
//! avatar pane's conversation over. It is the Mac's alert, with the same words, Cancel and the
//! word that answers yes.

use super::{
    cards::{Role, button},
    editor::strip,
    ui::{grow, id, pressable},
};
use crate::{theme::Palette, workbench::Workbench};
use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, div};
use soyeht_client::pane_close::Closing;

/// The question a pane waits on, in a line under its header (`PaneUi::question`), with its
/// answers going to what asked.
pub(super) fn question_line(
    pane_id: &str,
    (question, starting_over): (Closing, bool),
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let owner = pane_id.to_owned();
    let key = match starting_over {
        true => format!("new-conversation-{pane_id}"),
        false => owner.clone(),
    };
    close_question_strip(
        &key,
        &question,
        palette,
        cx,
        move |this, yes, cx| match starting_over {
            true => this.answer_start_over(&owner, yes, cx),
            false => this.answer_close(&owner, yes, cx),
        },
    )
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
