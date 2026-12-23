//! Durable language-server lifecycle and protocol routing.

mod api;
mod format;
pub(crate) mod parking;
mod retry;
mod runtime;
mod state;
mod trust;
mod uri;
pub(crate) mod watching;
mod writes;

pub use state::{Completed, DiagnosticUpdate, Server, Service};
