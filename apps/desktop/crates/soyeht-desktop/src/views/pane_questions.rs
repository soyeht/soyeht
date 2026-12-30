//! The line that asks before something is lost: closing a pane or a workspace, starting an
//! avatar pane's conversation over and signing an agent out. It is the Mac's alert, with the same
//! words, Cancel and the word that answers yes.

use super::{
    cards::{Role, button},
    conflict::keyboard_button,
    editor::stacked_strip,
    ui::{OwnPress, id},
};
use crate::{
    agent_keys::{StripKeys, wrap_question_strip},
    pane_ui::Asked,
    theme::Palette,
    workbench::Workbench,
};
use gpui::{
    AnyElement, ClickEvent, Context, FocusHandle, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, div,
};
use soyeht_client::{State, pane_close::Closing};

/// Whether what `action` asks of the engine for this pane is already on its way.
pub(super) fn on_its_way(action: super::pane::Action, state: &State, pane_id: &str) -> bool {
    use super::pane::Action;
    match action {
        Action::Companion | Action::SplitColumns | Action::SplitRows => {
            state.split_pending(pane_id)
        }
        Action::Close => state.is_closing(pane_id),
        _ => false,
    }
}

/// The question a pane waits on, in a line under its header (`PaneUi::question`), with its
/// answers going to what asked.
pub(super) fn question_line(
    pane_id: &str,
    (question, asked): (Closing, Asked),
    keys: StripKeys,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let owner = pane_id.to_owned();
    let key = match asked {
        Asked::Close => owner.clone(),
        Asked::StartOver => format!("new-conversation-{pane_id}"),
        Asked::SignOut => format!("sign-out-{pane_id}"),
    };
    let keyed = [
        (keys.cancel.clone(), "pane-question-cancel"),
        (keys.confirm.clone(), "pane-question-confirm"),
    ];
    let answer = move |this: &mut Workbench, yes: bool, cx: &mut Context<Workbench>| match asked {
        Asked::Close => this.answer_close(&owner, yes, cx),
        Asked::StartOver => this.answer_start_over(&owner, yes, cx),
        Asked::SignOut => this.answer_sign_out(&owner, yes, cx),
    };
    let strip = close_question_strip(&key, &question, Some(keyed), palette, cx, answer.clone());
    wrap_question_strip(&key, keys, strip, cx, move |this, cx| {
        answer(this, false, cx)
    })
}

/// The line that asks `closing` and takes Cancel or the close word for an answer; `answer`
/// gets whether to close. `key` tells its buttons from those of other questions on the screen.
/// With `keyed`, the handles and the test names of the two answers, the keyboard reaches them
/// too, and the second press of a double click on whatever asked is not a yes.
pub(super) fn close_question_strip(
    key: &str,
    closing: &Closing,
    keyed: Option<[(FocusHandle, &'static str); 2]>,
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
        let mut control = button(id(text, key), role, text, palette);
        if let Some(keyed) = &keyed {
            let (handle, selector) = &keyed[usize::from(close)];
            control = keyboard_button(control, (handle, selector), palette);
        }
        let once = close && keyed.is_some();
        answers.push(control.own_press().on_click(cx.listener(
            move |this, event: &ClickEvent, _, cx| {
                if !once || soyeht_client::switch::may_end(event.click_count()) {
                    answer(this, close, cx);
                }
            },
        )));
    }
    stacked_strip(
        palette,
        div().child(SharedString::from(format!("{title} {message}"))),
        answers,
    )
    .into_any_element()
}
