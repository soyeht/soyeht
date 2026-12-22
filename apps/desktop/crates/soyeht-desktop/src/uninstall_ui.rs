//! What the person does with "Uninstall Soyeht…" (ADR 0118). The rules and the state are
//! `soyeht_client::uninstall`; this opens the question, carries the answer and closes the window.

use crate::workbench::Workbench;
use gpui::Context;
use soyeht_client::uninstall;
use soyeht_platform::log;

/// Opens the installer's uninstaller, or asks the question of the sheet.
pub(crate) fn ask(workbench: &mut Workbench, cx: &mut Context<Workbench>) {
    if let Some(uninstaller) = workbench.uninstall.ask()
        && let Err(error) = uninstall::open_installer(&uninstaller)
    {
        log::failure("desktop.uninstaller_not_opened", &error);
    }
    cx.notify();
}

pub(crate) fn cancel(workbench: &mut Workbench, cx: &mut Context<Workbench>) {
    workbench.uninstall.cancel();
    cx.notify();
}

/// The person answered: `soyeht` is started, and the window closes once it has.
pub(crate) fn answer(workbench: &mut Workbench, delete_data: bool, cx: &mut Context<Workbench>) {
    if !workbench.uninstall.begin() {
        return;
    }
    cx.notify();
    cx.spawn(async move |window, cx| {
        let started = cx
            .background_executor()
            .spawn(async move { uninstall::start(delete_data) })
            .await;
        // Once the window is gone nobody waits for the answer.
        window.update(cx, |workbench, cx| match started {
            Ok(()) => cx.quit(),
            Err(failure) => {
                log::failure("desktop.uninstall_failed", &failure);
                workbench.uninstall.not_started();
                cx.notify();
            }
        })
    })
    .detach();
}
