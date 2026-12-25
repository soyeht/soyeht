//! Language Server Protocol framing, correlation, and typed normalization.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod client;
mod config;
mod error;
mod frame;
mod model;
mod restricted;
mod symbols;
mod transport;

pub use client::{
    Call, Client, Incoming, PositionValue, Publication, RequestKind, changed_document, did_change,
    did_open, edits, initialized, locations,
};
pub use config::{LanguageConfig, config, refusal};
pub use error::{Error, Result};
pub use frame::{DOCUMENT_BYTES, Decoder, encode};
pub use model::{Diagnostic, Location, Position, Range, Symbol, TextEdit};
pub use restricted::{LaunchError, Restricted, restricted_launch};
pub use symbols::symbols;
pub use transport::{MemoryTransport, TransportPort, drive_once};
