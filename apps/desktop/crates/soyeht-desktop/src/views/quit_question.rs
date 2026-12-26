//! The question before a quit loses what was typed (contract 09, item 14a), over everything else
//! of the window. Keeping the app open is the primary answer, which Return and Escape give.

use super::{cards::Role, prelude::*, sheet};
use crate::workbench::quit;
use soyeht_client::quit_rule::Quit;
use soyeht_protocol::client_policy::{QUIT_UNSENT_CONFIRM, QUIT_UNSENT_KEEP, QUIT_UNSENT_QUESTION};

pub(super) fn quit_question(
    workbench: &Workbench,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    let Quit::Asking(message) = &workbench.quit.rule else {
        return None;
    };
    let palette = workbench.theme.palette();
    let header = sheet::header(
        palette,
        QUIT_UNSENT_QUESTION,
        message.clone(),
        close_button("quit-question-close", palette)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| quit::answer(this, false, cx))),
    );
    let answer = |key: &'static str, role, text: &'static str, quit: bool| {
        sheet::role_button(palette, key.into(), role)
            .debug_selector(move || key.to_owned())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                quit::answer(this, quit, cx);
            }))
            .child(text)
    };
    let buttons = sheet::footer()
        .child(answer(
            "quit-question-quit",
            Role::Destructive,
            QUIT_UNSENT_CONFIRM,
            true,
        ))
        .child(answer(
            "quit-question-keep",
            Role::Primary,
            QUIT_UNSENT_KEEP,
            false,
        ));
    Some(sheet::over_window(
        workbench,
        "quit-question-overlay",
        |palette, extent| {
            sheet::panel(palette, "quit-question", extent)
                .child(header)
                .child(buttons)
        },
    ))
}
