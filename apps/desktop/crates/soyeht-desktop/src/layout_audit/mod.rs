//! The audit of what the window draws: it renders the views headless, at the sizes people use,
//! and fails when two marks sit on each other or a container cuts a mark. It reads the finished
//! frame (`capture`), so it sees what is painted whatever way the view was put together, and
//! the rules are plain rectangles (`rules`, the cases of `contracts/vectors/layout-overlap.json`).

mod capture;
mod rules;
mod scenes;
#[cfg(test)]
mod vector_tests;

use self::capture::{Frame, Reader};
use crate::{app::Setup, assets::Assets, fonts, workbench::Workbench};
use gpui::{Context, HeadlessAppContext, Pixels, Size, Window, WindowHandle, px, size};
use std::sync::Arc;

/// The device pixels to a point of the headless window (GPUI's test window uses two).
const SCALE: f32 = 2.0;

/// The most frames drawn while the layout settles (a list measures its rows a few at a time).
const SETTLE: usize = 12;

/// One window of the audit, drawn headless.
struct Render {
    cx: HeadlessAppContext,
    handle: WindowHandle<Workbench>,
    reader: Reader,
}

impl Render {
    /// A window of `width` by `height` points on what `setup` says.
    fn open(setup: Setup, (width, height): (f32, f32)) -> Result<Render, String> {
        let platform = gpui_platform::current_platform(true);
        let reader = Reader::new(platform.text_system(), SCALE);
        let for_window = reader.another();
        let mut cx = HeadlessAppContext::with_platform(
            platform.text_system(),
            Arc::new(Assets),
            move || Some(Box::new(for_window.another())),
        );
        cx.update(|app| fonts::register(app));
        let extent: Size<Pixels> = size(px(width), px(height));
        let handle = cx
            .open_window(extent, |window, app| {
                crate::app::build_workbench(setup, |_| {}, window, app)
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
}

#[cfg(test)]
mod tests;
