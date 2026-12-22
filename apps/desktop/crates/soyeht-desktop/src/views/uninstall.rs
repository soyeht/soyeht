//! "Uninstall Soyeht…" (ADR 0118): the block of the Setup page and the sheet that asks what to do
//! with the data. The words are the shared client policy's, which the Mac's sheet says too; what
//! is run is `soyeht_client::uninstall`. Removing the data is not the primary answer.

use super::{cards::Role, preferences::hairline_button, prelude::*, sheet, ui::section};
use crate::theme::{Palette, pane_interior, space, type_scale};
use gpui::AppContext as _;
use soyeht_client::uninstall::{self, Way};
use soyeht_platform::log;
use soyeht_protocol::client_policy::{
    CANCEL, UNINSTALL_DELETE, UNINSTALL_DELETE_SUMMARY, UNINSTALL_KEEP, UNINSTALL_KEEP_SUMMARY,
    UNINSTALL_MENU, UNINSTALL_SECTION_SUMMARY, UNINSTALL_SUMMARY, UNINSTALL_TITLE,
};

/// The heading of the Setup page's block.
const HEADING: &str = "Uninstall";

impl Workbench {
    /// The block of the Setup page, when this copy of the app can be removed from here.
    pub(super) fn uninstall_section(
        &self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.uninstall_way == Way::Unavailable {
            return None;
        }
        let button = hairline_button(palette, "uninstall-open".into(), None, UNINSTALL_MENU)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_uninstall(cx)));
        Some(section(palette, HEADING, UNINSTALL_SECTION_SUMMARY).child(row().child(button)))
    }

    /// Opens the installer's uninstaller, or asks the question of the sheet.
    pub(crate) fn ask_uninstall(&mut self, cx: &mut Context<Self>) {
        match &self.uninstall_way {
            Way::Installer(uninstaller) => {
                if let Err(error) = uninstall::open_installer(uninstaller) {
                    log::failure("desktop.uninstaller_not_opened", &error);
                }
            }
            Way::Ask { .. } => self.uninstall.ask(),
            Way::Unavailable => {}
        }
        cx.notify();
    }

    pub(crate) fn cancel_uninstall(&mut self, cx: &mut Context<Self>) {
        self.uninstall.cancel();
        cx.notify();
    }

    /// The person answered: `soyeht` is started, and the window closes once it has.
    fn answer_uninstall(&mut self, delete_data: bool, cx: &mut Context<Self>) {
        if !self.uninstall.begin() {
            return;
        }
        cx.notify();
        let work = cx.background_spawn(async move { uninstall::start(delete_data) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            // Once the window is gone nobody waits for the answer.
            this.update(cx, |this, cx| match result {
                Ok(()) => cx.quit(),
                Err(failure) => {
                    log::failure("desktop.uninstall_failed", &failure);
                    this.uninstall.not_started();
                    cx.notify();
                }
            })
        })
        .detach();
    }

    /// The sheet while the question is open, drawn over the whole window.
    pub(super) fn uninstall_sheet(
        &self,
        cx: &mut Context<Self>,
        palette: &'static Palette,
    ) -> Option<AnyElement> {
        let Way::Ask { afterwards } = &self.uninstall_way else {
            return None;
        };
        if !self.uninstall.shown() {
            return None;
        }
        let (width, height) =
            super::trust_prompt::sheet_extent((self.window.width, self.window.height));
        let close = close_button("uninstall-close", palette)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_uninstall(cx)));
        let sentence = |text: &'static str, color: u32| {
            ui_text(FontWeight::NORMAL, type_scale::CONTROL)
                .text_color(rgb(color))
                .child(text)
        };
        let answer = |key: &'static str, label: &'static str, role, delete_data: bool| {
            let working = self.uninstall == uninstall::Phase::Working;
            sheet::role_button(palette, key.into(), role)
                .when(working, |button| {
                    button.opacity(pane_interior::DISABLED_OPACITY)
                })
                .active(|style| style.opacity(pane_interior::PRESSED_OPACITY))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.answer_uninstall(delete_data, cx)
                }))
        };
        let delete = answer(
            "uninstall-delete",
            UNINSTALL_DELETE,
            Role::Destructive,
            true,
        );
        let keep = answer("uninstall-keep", UNINSTALL_KEEP, Role::Primary, false);
        let cancel = sheet::role_button(palette, "uninstall-cancel".into(), Role::Secondary)
            .child(CANCEL)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_uninstall(cx)));
        let buttons = row()
            .flex_wrap()
            .justify_end()
            .gap(px(space::X8))
            .child(cancel)
            .child(delete)
            .child(keep);
        let message = self.uninstall.message().map(|(text, problem)| {
            let color = if problem {
                palette.warning()
            } else {
                palette.secondary
            };
            sentence(text, color)
        });
        let card = sheet::panel(palette, "uninstall", (width, height))
            .child(sheet::header(
                palette,
                UNINSTALL_TITLE,
                UNINSTALL_SUMMARY,
                close,
            ))
            .child(sentence(UNINSTALL_KEEP_SUMMARY, palette.secondary))
            .child(sentence(UNINSTALL_DELETE_SUMMARY, palette.secondary))
            .children(afterwards.map(|note| sentence(note, palette.secondary)))
            .children(message)
            .child(buttons);
        Some(
            sheet::centered_layer(palette)
                .id("uninstall-overlay")
                .occlude()
                .child(card)
                .into_any_element(),
        )
    }
}
