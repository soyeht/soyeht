//! Language Server Protocol framing, correlation, and typed normalization.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod client;
mod config;
mod diagnostics;
mod error;
mod frame;
mod model;
mod restricted;
mod symbols;
mod transport;
mod unreadable;

pub use client::{
    Call, Client, Incoming, PositionValue, RequestKind, changed_document, did_change, did_close,
    did_open, edits, initialized, locations,
};
pub use config::{LanguageConfig, config, refusal};
pub use diagnostics::{Diagnostic, Publication};
pub use error::{Error, Result};
pub use frame::{DOCUMENT_BYTES, Decoder, Message, encode};
pub use model::{Location, Position, Range, Symbol, TextEdit};
pub use restricted::{LaunchError, Restricted, restricted_launch};
pub use symbols::symbols;
pub use transport::{MemoryTransport, TransportPort, drive_once};
