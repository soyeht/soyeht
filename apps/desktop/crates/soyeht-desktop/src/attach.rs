//! Attaching files to the composer of an agent pane: from the "+" button's file picker, dropped on
//! the pane and pasted. Staging a file (reading it, preparing an image for the agent) happens off
//! the interface's thread; the chips appear when it is done.

use crate::workbench::Workbench;
use gpui::{AppContext, ClipboardEntry, ClipboardItem, Context, PathPromptOptions, Task};
use soyeht_client::attachments::{Draft, PasteOffer, Rejection, Staged, stage_image};
use soyeht_client::{machines, state::problem::kind};
use std::path::PathBuf;

type Staging = Vec<Result<Draft, Rejection>>;

enum Pasted<'a> {
    Files(Vec<PathBuf>),
    Image(&'a [u8]),
}

/// What a paste offers to attach: copied files, or a copied picture without text
/// (`PasteOffer::offers_attachments`).
fn pasted_attachments(item: &ClipboardItem) -> Option<Pasted<'_>> {
    let mut files = Vec::new();
    let (mut image, mut text) = (None, false);
    for entry in item.entries() {
        match entry {
            ClipboardEntry::ExternalPaths(paths) => files.extend(paths.paths().iter().cloned()),
            ClipboardEntry::Image(held) if image.is_none() => {
                image = Some(held.bytes.as_slice());
            }
            ClipboardEntry::String(held) if !held.text().is_empty() => text = true,
            _ => {}
        }
    }
    let offer = PasteOffer {
        files: files.len(),
        image: image.is_some(),
        text,
    };
    if !offer.offers_attachments() {
        return None;
    }
    if !files.is_empty() {
        Some(Pasted::Files(files))
    } else {
        image.map(Pasted::Image)
    }
}

/// Whether a paste carries files or a picture to attach, rather than text to insert.
pub(crate) fn carries_files(item: &ClipboardItem) -> bool {
    pasted_attachments(item).is_some()
}

impl Workbench {
    pub(crate) fn staged(&self, pane_id: &str) -> Option<&Staged> {
        self.panes.get(pane_id)?.staged.as_ref()
    }

    /// The "+" of the composer: the system's file picker.
    pub(crate) fn pick_attachments(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let pane_id = pane_id.to_owned();
        self.pick_files(true, cx, move |this, paths, cx| {
            this.attach_paths(&pane_id, paths, cx);
        });
    }

    /// The system's file picker, for one file or many: `chosen` gets the files picked. A picker
    /// that could not open or closed without answering is told to the person; one that was
    /// cancelled does nothing.
    pub(crate) fn pick_files(
        &mut self,
        multiple: bool,
        cx: &mut Context<Self>,
        chosen: impl FnOnce(&mut Self, Vec<PathBuf>, &mut Context<Self>) + 'static,
    ) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple,
            prompt: None,
        });
        let asked_on = self.machines.in_view().clone();
        cx.spawn(async move |this, cx| {
            let outcome = picked.await;
            // Once the window is gone the update fails, and nobody waits for the answer.
            this.update(cx, |this, cx| match outcome {
                // The files were picked for a pane of another machine than the one in view now.
                _ if this.machines.in_view() != &asked_on => {}
                Ok(Ok(Some(paths))) => chosen(this, paths, cx),
                Ok(Ok(None)) => {}
                Ok(Err(error)) => this.report(
                    kind::ATTACH_PICKER_FAILED,
                    format!("The file picker could not open: {error}"),
                    cx,
                ),
                // ignored: the picker was dropped before it answered: the person is told so.
                Err(_) => this.report(
                    kind::ATTACH_PICKER_CLOSED,
                    "The file picker closed without answering.".to_owned(),
                    cx,
                ),
            })
        })
        .detach();
    }

    /// Files picked, dropped or pasted. For a pane of this computer's engine a file is linked
    /// where it is, as the Mac links the files of the machine its engine runs on; for another
    /// machine's it goes as its bytes (`machines::stage_file`).
    pub(crate) fn attach_paths(
        &mut self,
        pane_id: &str,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() || self.state.pane(pane_id).is_none() {
            return;
        }
        let machine = self.machines.in_view().clone();
        let work = cx.background_spawn(async move {
            paths
                .iter()
                .map(|path| machines::stage_file(Some(&machine), path))
                .collect()
        });
        self.finish_staging(pane_id, work, cx);
    }

    /// Pastes into an agent's composer: copied files and pictures become attachments; anything
    /// else is text.
    pub(crate) fn paste_into_composer(
        &mut self,
        pane_id: &str,
        item: &ClipboardItem,
        cx: &mut Context<Self>,
    ) {
        if self.attach_pasted(pane_id, item, cx) {
            return;
        }
        if let Some(text) = item.text() {
            let field = self.composer_field(pane_id, cx);
            field.update(cx, |field, cx| field.insert(&text, cx));
        }
    }

    /// A paste that carries files or a picture. False leaves it to the text field.
    pub(crate) fn attach_pasted(
        &mut self,
        pane_id: &str,
        item: &ClipboardItem,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pasted) = pasted_attachments(item) else {
            return false;
        };
        match pasted {
            Pasted::Files(files) => self.attach_paths(pane_id, files, cx),
            Pasted::Image(bytes) => {
                let bytes = bytes.to_vec();
                let work = cx.background_spawn(async move { vec![stage_image(&bytes)] });
                self.finish_staging(pane_id, work, cx);
            }
        }
        true
    }

    pub(crate) fn remove_attachment(&mut self, pane_id: &str, id: &str, cx: &mut Context<Self>) {
        if let Some(staged) = self
            .panes
            .get_mut(pane_id)
            .and_then(|ui| ui.staged.as_mut())
        {
            staged.remove(id);
            cx.notify();
        }
    }

    fn finish_staging(&mut self, pane_id: &str, work: Task<Staging>, cx: &mut Context<Self>) {
        if self.state.pane(pane_id).is_none() {
            return;
        }
        let pane_id = pane_id.to_owned();
        let machine = self.machines.in_view().clone();
        self.panes
            .of(&pane_id)
            .staged
            .get_or_insert_default()
            .begin_preparing();
        self.sync_submit_blocked(&pane_id, cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let results = work.await;
            // Once the window is gone the update fails, and nobody waits for the files.
            this.update(cx, |this, cx| {
                // Deliver to the machine and pane that asked, even if parked; drop if gone.
                let in_view = this.machines.in_view() == &machine;
                let (state, panes) = if in_view {
                    (&this.state, &mut this.panes)
                } else {
                    let Some(parked) = this.machines.parked_panes_mut(&machine) else {
                        return;
                    };
                    parked
                };
                if state.pane(&pane_id).is_none() {
                    if let Some(ui) = panes.get_mut(&pane_id) {
                        ui.staged = None;
                        if let Some(field) = ui.field.as_ref() {
                            field.update(cx, |field, _| field.set_submit_blocked(false));
                        }
                    }
                    return;
                }
                let ui = panes.of(&pane_id);
                let staged = ui.staged.get_or_insert_default();
                staged.finish_preparing(results);
                let preparing = staged.is_preparing();
                if let Some(field) = ui.field.as_ref() {
                    field.update(cx, |field, _| field.set_submit_blocked(preparing));
                }
                if in_view {
                    cx.notify();
                }
            })
        })
        .detach();
    }

    fn sync_submit_blocked(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let preparing = self.staged(pane_id).is_some_and(Staged::is_preparing);
        let field = self.composer_field(pane_id, cx);
        field.update(cx, |field, _| field.set_submit_blocked(preparing));
    }

    /// Says something went wrong with a request the person made, in the banner under the top bar.
    pub(crate) fn report(&mut self, kind: &str, message: String, cx: &mut Context<Self>) {
        self.state.report(kind, message);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::machines::testing;
    use gpui::{Entity, ExternalPaths, TestAppContext};
    use soyeht_client::attachments::Source;

    /// The three ways a file of this computer reaches a composer.
    type Way = fn(&Entity<Workbench>, &mut TestAppContext, PathBuf);

    fn dropped(workbench: &Entity<Workbench>, cx: &mut TestAppContext, file: PathBuf) {
        workbench.update(cx, |this, cx| this.attach_paths("t", vec![file], cx));
    }

    fn pasted(workbench: &Entity<Workbench>, cx: &mut TestAppContext, file: PathBuf) {
        let item = ClipboardItem {
            entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(
                [file].into_iter().collect(),
            ))],
        };
        workbench.update(cx, |this, cx| this.attach_pasted("t", &item, cx));
    }

    fn picked(workbench: &Entity<Workbench>, cx: &mut TestAppContext, file: PathBuf) {
        workbench.update(cx, |this, cx| this.pick_attachments("t", cx));
        cx.simulate_path_prompt_response(|_| Some(vec![file]));
    }

    /// Where the file a composer took comes from.
    fn taken(cx: &mut TestAppContext, remote: bool, way: Way, file: &std::path::Path) -> Source {
        let workbench = testing::window(cx, remote);
        way(&workbench, cx, file.to_owned());
        cx.run_until_parked();
        cx.read(|cx| {
            let staged = workbench.read(cx).staged("t").unwrap();
            staged.items()[0].source.clone()
        })
    }

    #[gpui::test]
    fn a_remote_pane_gets_the_bytes_of_a_file_and_never_its_path(cx: &mut TestAppContext) {
        let file = std::env::temp_dir().join(format!("soyeht-attach-{}.txt", std::process::id()));
        std::fs::write(&file, "words").unwrap();
        for way in [dropped as Way, pasted, picked] {
            assert_eq!(
                taken(cx, true, way, &file),
                Source::Bytes(b"words".to_vec())
            );
            assert!(matches!(taken(cx, false, way, &file), Source::HostFile(_)));
        }
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn text_with_an_image_pastes_as_text_while_an_image_or_file_attaches() {
        let image = || {
            ClipboardEntry::Image(gpui::Image::from_bytes(
                gpui::ImageFormat::Png,
                vec![1, 2, 3],
            ))
        };
        let text = |s: &str| {
            ClipboardItem::new_string(s.to_owned())
                .entries
                .pop()
                .unwrap()
        };
        let file = ClipboardEntry::ExternalPaths(ExternalPaths(
            [PathBuf::from("a.txt")].into_iter().collect(),
        ));

        let cell = ClipboardItem {
            entries: vec![image(), text("42")],
        };
        assert!(!carries_files(&cell));

        let picture = ClipboardItem {
            entries: vec![image()],
        };
        assert!(carries_files(&picture));

        let picture_blank = ClipboardItem {
            entries: vec![image(), text("")],
        };
        assert!(carries_files(&picture_blank));

        let file_with_name = ClipboardItem {
            entries: vec![file, text("a.txt")],
        };
        assert!(carries_files(&file_with_name));
    }

    #[gpui::test]
    fn attaching_after_the_pane_closed_leaves_no_staged_file(cx: &mut TestAppContext) {
        let file =
            std::env::temp_dir().join(format!("soyeht-attach-gone-{}.txt", std::process::id()));
        std::fs::write(&file, "words").unwrap();
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, cx| this.pick_attachments("t", cx));
        workbench.update(cx, |this, cx| {
            let closed = soyeht_protocol::EventName::PaneClosed;
            testing::tell(this, crate::rename::tests::closed_elsewhere(closed), cx);
        });
        cx.simulate_path_prompt_response(|_| Some(vec![file.clone()]));
        cx.run_until_parked();
        workbench.read_with(cx, |this, _| {
            assert!(this.panes.get("t").is_none());
            assert!(this.staged("t").is_none());
        });
        std::fs::remove_file(file).unwrap();
    }
}
