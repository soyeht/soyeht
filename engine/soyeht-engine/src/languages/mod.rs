//! Durable language-server lifecycle and protocol routing.

mod api;
mod checkpoint;
mod format;
mod incoming;
pub(crate) mod parking;
mod retry;
mod runtime;
mod state;
mod trust;
mod uri;
pub(crate) mod watching;
mod writes;

pub use incoming::DiagnosticUpdate;
pub use state::{Completed, Server, Service};
