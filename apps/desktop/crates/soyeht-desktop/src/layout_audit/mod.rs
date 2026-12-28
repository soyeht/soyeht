//! The audit of what the window draws: it renders the views headless, at the sizes people use,
//! and fails when two marks sit on each other or a container cuts a mark. It reads the finished
//! frame (`capture`), so it sees what is painted whatever way the view was put together, and
//! the rules are plain rectangles (`rules`, the cases of `contracts/vectors/layout-overlap.json`).

mod capture;
mod rules;
mod scenes;
#[cfg(test)]
mod vector_tests;

use self::{
    capture::{Frame, Reader},
    rules::{Pane, Rect},
};
use crate::{app::Setup, assets::Assets, fonts, workbench::Workbench};
use gpui::{
    Context, HeadlessAppContext, Pixels, PlatformTextSystem, Size, Window, WindowHandle, px, size,
};
use soyeht_protocol::{WorkspacePaneLayoutAxis as Axis, WorkspacePaneLayoutNode as Node};
use std::sync::{Arc, LazyLock};

/// The device pixels to a point of the headless window (GPUI's test window uses two).
const SCALE: f32 = 2.0;

/// The most frames drawn while the layout settles (a list measures its rows a few at a time).
const SETTLE: usize = 12;

/// The text system of every window of the audit. A platform keeps a thread and open files until
/// the process ends, and one per window reached the limit of open files of a Linux process.
static TEXT: LazyLock<Arc<dyn PlatformTextSystem>> =
    LazyLock::new(|| gpui_platform::current_platform(true).text_system());

/// One window of the audit, drawn headless.
struct Render {
    cx: HeadlessAppContext,
    handle: WindowHandle<Workbench>,
    reader: Reader,
}

impl Render {
    /// A window of `width` by `height` points on what `setup` says.
    fn open(setup: Setup, (width, height): (f32, f32)) -> Result<Render, String> {
        let reader = Reader::new(TEXT.clone(), SCALE);
        let for_window = reader.another();
        let mut cx = HeadlessAppContext::with_platform(TEXT.clone(), Arc::new(Assets), move || {
            Some(Box::new(for_window.another()))
        });
        cx.update(|app| {
            fonts::register(app);
            crate::app::bind_keys(app);
        });
        let extent: Size<Pixels> = size(px(width), px(height));
        let handle = cx
            .open_window(extent, |window, app| {
                crate::app::build_workbench(setup, window, app)
            })
            .map_err(|error| error.to_string())?;
        Ok(Render { cx, handle, reader })
    }

    /// Draws until two frames in a row are the same, and returns the last one.
    fn settled(&mut self) -> Result<Frame, String> {
        let mut last: Option<Vec<[f32; 4]>> = None;
        for _ in 0..SETTLE {
            self.cx.run_until_parked();
            self.cx
                .update_window(self.handle.into(), |_, window, app| {
                    window.draw(app).clear();
                    window.render_to_image()
                })
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())?;
            let shown = self.reader.frame.take();
            let key: Vec<[f32; 4]> = shown
                .marks
                .iter()
                .map(|mark| [mark.rect.x, mark.rect.y, mark.rect.w, mark.rect.h])
                .collect();
            if last.as_ref() == Some(&key) {
                return Ok(shown);
            }
            last = Some(key);
        }
        Err("the window never settled".into())
    }

    /// What the workbench says each pane was given, for a workspace laid out as one row or one
    /// column of panes: the slot of the pane (the shell the frame painted for it, found in the
    /// order of the layout) and the box of its body (transcript, screen or text). Nothing for another
    /// arrangement.
    fn panes(&mut self, shells: &[Rect]) -> Result<Vec<Pane>, String> {
        let layout = self
            .handle
            .update(&mut self.cx, |workbench, _, _| {
                let workspace = workbench.state.selected_workspace_id()?;
                let place = workbench.destination;
                let tree = workbench
                    .state
                    .layout(&workspace, |pane| place.shows(&pane.mode))?;
                let (vertical, ids) = match &tree {
                    Node::V0(leaf) => (true, vec![leaf.pane_id.clone()]),
                    Node::V1(split) => {
                        let ids: Option<Vec<String>> = split
                            .children
                            .iter()
                            .map(|branch| match &branch.node {
                                Node::V0(leaf) => Some(leaf.pane_id.clone()),
                                Node::V1(_) => None,
                            })
                            .collect();
                        (matches!(split.axis, Axis::Vertical), ids?)
                    }
                };
                // Each kind of pane keeps where its body was laid out: an agent its transcript's
                // scroll, a terminal its screen, an editor its text.
                let bodies: Vec<Option<Rect>> = ids
                    .iter()
                    .map(|id| {
                        let ui = workbench.panes.get(id)?;
                        let at = match (&ui.transcript, &ui.terminal.geometry, &ui.editor.bounds) {
                            (Some((handle, _)), _, _) => handle.bounds(),
                            (None, Some((bounds, _)), _) => *bounds,
                            (None, None, Some(bounds)) => *bounds,
                            (None, None, None) => return None,
                        };
                        Some(Rect {
                            x: f32::from(at.origin.x),
                            y: f32::from(at.origin.y),
                            w: f32::from(at.size.width),
                            h: f32::from(at.size.height),
                        })
                    })
                    .collect();
                Some((vertical, bodies))
            })
            .map_err(|error| error.to_string())?;
        let Some((vertical, bodies)) = layout else {
            return Ok(Vec::new());
        };
        // The panes' shells are the first the frame painted; a sheet or a menu over them paints
        // later, and a pane the stage has scrolled out of the window paints none.
        let mut slots: Vec<Rect> = shells.iter().take(bodies.len()).copied().collect();
        let key = |slot: &Rect| if vertical { slot.y } else { slot.x };
        slots.sort_by(|a, b| key(a).total_cmp(&key(b)));
        Ok(slots
            .into_iter()
            .zip(bodies)
            .filter_map(|(slot, body)| Some(Pane { slot, body: body? }))
            .collect())
    }

    /// Changes the window the way the scene asks, before it is drawn.
    fn update(
        &mut self,
        change: impl FnOnce(&mut Workbench, &mut Window, &mut Context<Workbench>),
    ) -> Result<(), String> {
        self.handle
            .update(&mut self.cx, |workbench, window, cx| {
                change(workbench, window, cx)
            })
            .map_err(|error| error.to_string())
    }

    /// Presses `keys`, which go the way the system's go: to what has the keyboard. `true` when something
    /// took them.
    fn press(&mut self, keys: &str) -> Result<bool, String> {
        let keys = gpui::Keystroke::parse(keys).map_err(|error| error.to_string())?;
        self.cx
            .update_window(self.handle.into(), |_, window, app| {
                window.dispatch_keystroke(keys, app)
            })
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests;
