//! The notice "Soyeht closed unexpectedly" (ADR 0127, contract 16): one quiet row under the top
//! bar with "Copy report", which is Copy diagnostics (the report is part of it), and "Dismiss".

use super::{preferences::hairline_button, prelude::*, ui::notice_row};
use crate::theme::{Palette, type_scale};
use soyeht_protocol::client_policy::{
    CRASH_NOTICE_COPY, CRASH_NOTICE_DISMISS, CRASH_NOTICE_SUMMARY, CRASH_NOTICE_TITLE,
};

impl Workbench {
    pub(super) fn crash_notice_row(
        &self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        // A crash report is this computer's: the program that wrote it is not the machine in view.
        if self.crash_notice.is_empty() || !self.machines.in_view_is_local() {
            return None;
        }
        let copy =
            self.diagnostics_button(palette, "crash-notice-copy".into(), CRASH_NOTICE_COPY, cx);
        let dismiss = hairline_button(
            palette,
            "crash-notice-dismiss".into(),
            None,
            CRASH_NOTICE_DISMISS,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.acknowledge_crash_notice(cx)));
        let words = column()
            .flex_1()
            .min_w_0()
            .gap(px(crate::theme::space::X2))
            .child(
                chrome_text(FontWeight::BOLD, type_scale::CONTROL)
                    .text_color(rgb(palette.ink))
                    .child(CRASH_NOTICE_TITLE),
            )
            .child(
                chrome_text(FontWeight::NORMAL, type_scale::CAPTION)
                    .text_color(rgb(palette.secondary))
                    .child(CRASH_NOTICE_SUMMARY),
            );
        Some(
            notice_row()
                .id("crash-notice")
                .items_start()
                .child(words)
                .children(self.diagnostics_message(palette))
                .child(copy)
                .child(dismiss),
        )
    }
}
