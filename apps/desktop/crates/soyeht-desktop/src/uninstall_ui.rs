//! What the person does with "Uninstall Soyeht…" (ADR 0118). The rules and the state are
//! `soyeht_client::uninstall`; this opens the question, carries the answer and closes the window.

use crate::{
    views::UninstallAct,
    workbench::{Workbench, quit},
};
use gpui::Context;
use soyeht_client::uninstall::{self, Refusal};
use soyeht_platform::log;

/// Opens the installer's uninstaller, or asks the question of the sheet and looks for project
/// folders to offer in it.
pub(crate) fn ask(workbench: &mut Workbench, cx: &mut Context<Workbench>) {
    if let Some(uninstaller) = workbench.uninstall.ask() {
        quit::before(workbench, cx, move |workbench, cx| {
            match uninstall::open_installer(&uninstaller) {
                // The uninstaller waits for the windows of the app to end, this one first.
                Ok(()) => cx.quit(),
                Err(error) => {
                    quit::stays(workbench);
                    log::failure("desktop.uninstaller_not_opened", &error);
                    workbench.uninstall.uninstaller_not_opened();
                    cx.notify();
                }
            }
        });
    } else if workbench.uninstall.shown() {
        list_projects(cx);
    }
    cx.notify();
}

fn list_projects(cx: &mut Context<Workbench>) {
    cx.spawn(async move |window, cx| {
        let found = cx
            .background_executor()
            .spawn(async move { uninstall::projects() })
            .await;
        // Once the window is gone nobody waits for the answer.
        window.update(cx, |workbench, cx| match found {
            Ok(projects) => {
                workbench.uninstall.found(projects);
                cx.notify();
            }
            // No choice is offered, so the project folders stay.
            Err(failure) => log::failure("desktop.uninstall_projects_unknown", &failure),
        })
    })
    .detach();
}

/// What the person pressed in the sheet.
pub(crate) fn act(workbench: &mut Workbench, act: UninstallAct, cx: &mut Context<Workbench>) {
    match act {
        UninstallAct::Cancel => {
            let waiting = workbench.uninstall.waiting();
            workbench.uninstall.cancel();
            if waiting {
                quit::stays(workbench);
            }
        }
        UninstallAct::ToggleProjects => workbench.uninstall.toggle_projects(),
        UninstallAct::Answer { delete_data } => answer(workbench, delete_data, cx),
    }
    cx.notify();
}

/// The person answered: `soyeht` is started, and the window closes once it has.
fn answer(workbench: &mut Workbench, delete_data: bool, cx: &mut Context<Workbench>) {
    answer_with(workbench, delete_data, uninstall::start, cx);
}

/// [`answer`] with `start` in the place of the command. The command cannot be called off, so
/// what was typed is sent, and asked about, before it starts.
pub(crate) fn answer_with(
    workbench: &mut Workbench,
    delete_data: bool,
    start: impl FnOnce(bool, bool) -> Result<(), Refusal> + Send + 'static,
    cx: &mut Context<Workbench>,
) {
    let Some(ticket) = workbench.uninstall.wait() else {
        return;
    };
    let started = quit::before(workbench, cx, move |workbench, cx| {
        // The sheet was closed while the text was on its way.
        if !workbench.uninstall.begin(ticket) {
            quit::stays(workbench);
            return;
        }
        // Read when it really starts; keeping data never deletes project folders.
        let delete_projects = delete_data && workbench.uninstall.deletes_projects();
        cx.spawn(async move |window, cx| {
            let started = cx
                .background_executor()
                .spawn(async move { start(delete_data, delete_projects) })
                .await;
            // Once the window is gone nobody waits for the answer.
            window.update(cx, |workbench, cx| match started {
                Ok(()) => {
                    workbench.uninstall.started();
                    cx.quit();
                }
                Err(refusal) => {
                    match &refusal {
                        Refusal::OtherWindow(_) => {
                            log::event("desktop.uninstall_other_window", &[])
                        }
                        Refusal::Failed(failure) => {
                            log::failure("desktop.uninstall_failed", failure)
                        }
                    }
                    quit::stays(workbench);
                    workbench.uninstall.refused(&refusal);
                    cx.notify();
                }
            })
        })
        .detach();
        cx.notify();
    });
    if !started {
        workbench.uninstall.stop_waiting();
    }
}

#[cfg(test)]
mod tests;
