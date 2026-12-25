//! The question before a quit loses what was typed (contract 09, item 14b), over everything else
//! of the window. Keeping the app open is the primary answer, which Return and Escape give.

use super::{cards::Role, prelude::*, sheet, trust_prompt::sheet_extent};
use crate::theme::{Palette, space};
use soyeht_client::quit_rule::Quit;
use soyeht_protocol::client_policy::{QUIT_UNSENT_CONFIRM, QUIT_UNSENT_KEEP, QUIT_UNSENT_QUESTION};

impl Workbench {
    pub(super) fn quit_question_sheet(
        &self,
        cx: &mut Context<Self>,
        palette: &'static Palette,
    ) -> Option<AnyElement> {
        let Quit::Asking(message) = &self.quit.rule else {
            return None;
        };
        let extent = sheet_extent((self.window.width, self.window.height));
        let header = sheet::header(
            palette,
            QUIT_UNSENT_QUESTION,
            message.clone(),
            close_button("quit-question-close", palette)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.answer_quit(false, cx))),
        );
        let answer = |key: &'static str, role, text: &'static str, quit: bool| {
            sheet::role_button(palette, key.into(), role)
                .debug_selector(move || key.to_owned())
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.answer_quit(quit, cx);
                }))
                .child(text)
        };
        let buttons = row()
            .flex_wrap()
            .justify_end()
            .gap(px(space::X8))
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
        let card = sheet::panel(palette, "quit-question", extent)
            .child(header)
            .child(buttons);
        Some(
            sheet::centered_layer(palette)
                .id("quit-question-overlay")
                .occlude()
                .child(card)
                .into_any_element(),
        )
    }
}
