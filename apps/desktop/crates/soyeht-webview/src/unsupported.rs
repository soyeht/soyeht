//! Systems with no system web view of ours: every call says so.

use crate::{
    Error, Frame, KeyInput, Modifiers, Navigation, Placement, Pointer, Result, ScrollInput,
    ViewOptions, ViewSink,
    shared::{Shared, shared_view_calls},
};
use std::sync::Arc;

pub struct Backend;

impl Backend {
    pub fn get() -> Result<&'static Self> {
        Err(Error::Unsupported)
    }

    pub fn open(&'static self, _: &ViewOptions, _: ViewSink) -> Result<WebView> {
        Err(Error::Unsupported)
    }
}

/// Never made on this system: `Backend::open` does not make one.
pub struct WebView {
    shared: Arc<Shared>,
}

impl WebView {
    pub fn navigate(&self, _: Navigation<'_>) -> Result<()> {
        Err(Error::Unsupported)
    }
    pub fn resize(&self, _: u32, _: u32) {}
    pub fn place(&self, _: Placement) {}
    pub fn pointer(&self, _: Pointer, _: Modifiers) {}
    pub fn scroll(&self, _: ScrollInput, _: Modifiers) {}
    pub fn key(&self, _: KeyInput) {}
    pub fn focus(&self, _: bool) {}
    pub fn insert_text(&self, _: &str) {}
    pub fn select_all(&self) {}
    pub fn delete_selection(&self) {}
    shared_view_calls!();
    pub fn capture(&self) -> Result<Frame> {
        Err(Error::Unsupported)
    }
    pub fn run_script(&self, _: &str) -> Result<String> {
        Err(Error::Unsupported)
    }
    pub fn cookies_present(&self, _: &str) -> Result<bool> {
        Err(Error::Unsupported)
    }
}
