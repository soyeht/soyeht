//! What a click on a pane's text opens: a web address, or a `path:line` reference.
//!
//! A click on a reference in terminal output or in an agent's reply opens the file in the editor at
//! that line. What a reference is lives in `soyeht_client::file_links` (the Mac's rule,
//! `contracts/vectors/file-paths.json`); this asks whether the file is in the pane's workspace, so
//! that text that only looks like a reference is not drawn as a link, and opens the ones that are.
//!
//! This is also the one way an address that a pane shows reaches this computer's browser (contract
//! 22, section 7). The rule is `machines::address_refusal`; every click on something a pane shows
//! goes through `open_pane_address` or the pane's `Browser`, never `open_url` itself. The app's own
//! addresses (an update, a page that fixes a voice setting) are not pane content.

use crate::{destination::Destination, workbench::Workbench};
use gpui::{App, AsyncApp, Context, WeakEntity};
use soyeht_client::{
    file_links::{
        Opening, Reference,
        probes::{Key, Known, Probes},
    },
    machines::{self, MachineId},
    state::problem::kind,
};
use soyeht_protocol::TextPosition;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    time::Instant,
};

/// What the disk said about a reference, once it has said it.
pub(crate) struct Probed {
    pub opening: Option<Opening>,
}

/// What a reply needs to draw the references in it and open them: the window, the machine and the
/// workspace the pane belongs to and its folder. This is the one way to resolve a reference, and
/// the disk is asked off the UI thread (`machines::file_opening` does blocking IO, for this
/// computer's files only).
#[derive(Clone)]
pub(crate) struct Files {
    workbench: WeakEntity<Workbench>,
    app: AsyncApp,
    machine: MachineId,
    workspace_id: String,
    root: PathBuf,
    probes: Rc<RefCell<Probes>>,
}

/// A reference that points at a file of the workspace, ready to open.
#[derive(Clone)]
pub(crate) struct OpenFile {
    workbench: WeakEntity<Workbench>,
    workspace_id: String,
    opening: Opening,
}

impl Files {
    /// Where `reference` points, when the file is in the workspace, from what the window learned
    /// a moment ago: for drawing and hovering, which happen on every frame. An answer that is
    /// missing or old is asked for in the background and the window is drawn again if it
    /// changed, so a reference becomes a link a moment after it appears.
    pub fn resolve(&self, reference: &Reference) -> Option<OpenFile> {
        let known = self.known(reference);
        if !known.fresh && self.probes.borrow_mut().begin(&self.key(reference)) {
            self.check(reference, |_, _, _| {});
        }
        Some(OpenFile {
            workbench: self.workbench.clone(),
            workspace_id: self.workspace_id.clone(),
            opening: known.opening?,
        })
    }

    /// Whether the window knows that the file is not in the workspace.
    pub fn known_missing(&self, reference: &Reference) -> bool {
        let known = self.known(reference);
        known.fresh && known.opening.is_none()
    }

    /// Asks the disk, off the UI thread, whether the file `reference` names is in the workspace,
    /// keeps the answer, draws the window again when it changed, and hands it to `then`.
    pub fn check(
        &self,
        reference: &Reference,
        then: impl FnOnce(&mut Workbench, Probed, &mut Context<Workbench>) + 'static,
    ) {
        let (workbench, probes) = (self.workbench.clone(), self.probes.clone());
        let (root, reference) = (self.root.clone(), reference.clone());
        let machine = self.machine.clone();
        let asked_at = Instant::now();
        self.app
            .spawn(async move |cx| {
                let (asked_root, asked) = (root.clone(), reference.clone());
                let found = cx
                    .background_executor()
                    .spawn(async move { machines::file_opening(&machine, &asked_root, &asked) })
                    .await;
                let answered = workbench.update(cx, |this, cx| {
                    let changed = probes.borrow_mut().record(
                        (root, reference.path),
                        asked_at,
                        found.as_ref().map(|found| found.path.clone()),
                    );
                    if changed {
                        cx.notify();
                    }
                    then(this, Probed { opening: found }, cx);
                });
                // The window closed while the disk was answering: nothing is left to tell.
                if answered.is_err() {
                    soyeht_platform::log::event("desktop.file_open_window_closed", &[]);
                }
            })
            .detach();
    }

    /// Opens the file `reference` names, if the disk says it is in the workspace.
    pub fn open(&self, reference: &Reference) {
        let workspace_id = self.workspace_id.clone();
        self.check(reference, move |this, probed, cx| {
            if let Some(opening) = probed.opening {
                this.open_reference(&workspace_id, opening, cx);
            }
        });
    }

    fn known(&self, reference: &Reference) -> Known {
        let probes = self.probes.borrow();
        probes.known((&self.root, reference), Instant::now())
    }

    fn key(&self, reference: &Reference) -> Key {
        (self.root.clone(), reference.path.clone())
    }
}

impl OpenFile {
    pub fn open(&self, cx: &mut gpui::App) {
        let (workspace_id, opening) = (self.workspace_id.clone(), self.opening.clone());
        // The window closed since it was drawn: there is nowhere to open it.
        if self
            .workbench
            .update(cx, |this, cx| {
                this.open_reference(&workspace_id, opening, cx)
            })
            .is_err()
        {
            soyeht_platform::log::event("desktop.file_open_window_closed", &[]);
        }
    }
}

impl Workbench {
    /// The workspace a pane belongs to.
    fn pane_workspace(&self, pane_id: &str) -> Option<&soyeht_protocol::Workspace> {
        self.state
            .workspace(&self.state.pane(pane_id)?.workspace_id)
    }

    /// The workspace a pane belongs to and its folder.
    pub(crate) fn pane_root(&self, pane_id: &str) -> Option<(String, PathBuf)> {
        let workspace = self.pane_workspace(pane_id)?;
        Some((
            workspace.workspace_id.clone(),
            PathBuf::from(&workspace.path),
        ))
    }

    /// The folder of the pane's workspace.
    pub(crate) fn pane_folder(&self, pane_id: &str) -> Option<&Path> {
        Some(Path::new(&self.pane_workspace(pane_id)?.path))
    }

    /// The references of the pane's text, which resolve in its workspace.
    pub(crate) fn files_of(
        &self,
        pane_id: &str,
        probes: Rc<RefCell<Probes>>,
        cx: &mut Context<Self>,
    ) -> Option<Files> {
        let (workspace_id, root) = self.pane_root(pane_id)?;
        Some(Files {
            workbench: cx.entity().downgrade(),
            app: cx.to_async(),
            machine: self.machines.in_view().clone(),
            workspace_id,
            root,
            probes,
        })
    }

    /// Opens a file of the workspace in the editor with the caret at the reference's place.
    pub(crate) fn open_reference(
        &mut self,
        workspace_id: &str,
        opening: Opening,
        cx: &mut Context<Self>,
    ) {
        self.state.select_workspace(workspace_id);
        let at = TextPosition {
            line: opening.line,
            column: opening.column.unwrap_or(0),
        };
        let effects = self.state.editor_open_at(workspace_id, &opening.path, at);
        self.select_destination(Destination::Editor, cx);
        self.run_effects(effects);
        cx.notify();
    }

    /// Opens `address`, which a pane of `machine` shows, or says in the failure line why not.
    pub(crate) fn open_pane_address(
        &mut self,
        machine: &MachineId,
        address: &str,
        cx: &mut Context<Self>,
    ) {
        match machines::address_refusal(machine, address) {
            None => cx.open_url(address),
            Some(words) => {
                self.state.report(kind::LINK_NOT_OPENED, words);
                cx.notify();
            }
        }
    }

    /// What opens the addresses of the pane being drawn, which is of the machine in view, from a
    /// click that has no hold of the window.
    pub(crate) fn browser(&self, cx: &mut Context<Self>) -> Browser {
        Browser {
            workbench: cx.entity().downgrade(),
            machine: self.machines.in_view().clone(),
        }
    }
}

/// The addresses of one machine's pane, opened through the window.
#[derive(Clone)]
pub(crate) struct Browser {
    workbench: WeakEntity<Workbench>,
    machine: MachineId,
}

impl Browser {
    pub fn open(&self, address: &str, cx: &mut App) {
        let opened = self.workbench.update(cx, |this, cx| {
            this.open_pane_address(&self.machine, address, cx)
        });
        // The window closed since it was drawn: there is nothing to say it in.
        if opened.is_err() {
            soyeht_platform::log::event("desktop.link_window_closed", &[]);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::test_sources::rust_sources;

    /// A new `open_url` is either the app's own address or goes through this file.
    #[test]
    fn only_the_apps_own_addresses_are_opened_past_the_rule() {
        const OWN: [&str; 3] = ["file_open.rs", "views/avatar.rs", "views/updates.rs"];
        let opens = ["open_url(", "open_with_system(", "reveal_path("];
        for (name, text) in rust_sources("") {
            assert!(
                OWN.contains(&name.as_str()) || !opens.iter().any(|call| text.contains(call)),
                "{name} opens something on this computer past the rule of the pane's machine"
            );
        }
    }
}
