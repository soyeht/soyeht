//! The Soyeht desktop client's connection to the engine, with no window system in sight.
//!
//! Layers, from the wire up: `transport` (a byte stream) -> `rpc` and `session` (requests,
//! handshake, routing of everything the engine sends) -> `engine` (a supervised connection and
//! a command queue) -> `state` (the replica an interface renders). Wire types, framing and
//! method names all come from `soyeht-protocol`; nothing about the protocol is defined here.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod account;
mod account_events;
pub mod agent;
mod agents;
pub mod attachments;
pub mod attention;
pub mod autostart;
pub mod avatar_build;
pub mod avatar_package;
pub mod avatar_settings;
pub mod avatars;
pub mod bounded_map;
pub mod cards;
pub mod catalogue;
pub mod commands;
pub mod composer;
pub mod crash_notice;
pub mod device;
pub mod diagnostics;
pub mod editor;
mod engine;
mod error;
mod event;
pub mod file_links;
pub mod folder_picker;
pub mod harness_picker;
mod input_send;
pub mod keep_awake;
pub mod keys;
pub mod layout;
pub mod local_preferences;
pub mod login_start;
pub mod loops;
pub mod machines;
pub mod markdown;
pub mod message_flow;
pub mod r#move;
pub mod needs_you;
pub mod new_agent;
pub mod new_terminal;
mod paging;
pub mod pairing;
pub mod pane_close;
pub mod pane_header;
pub mod pane_reset;
pub mod pane_zoom;
pub mod permission_preview;
mod preference_requests;
pub mod preferences;
pub mod profile;
pub mod quit_rule;
pub mod race;
pub mod readiness;
mod reconnect;
mod response_attachments;
mod rpc;
pub mod safe_defaults;
pub mod screen;
mod session;
pub mod slash;
mod snapshot;
pub mod state;
pub mod streams;
pub mod switch;
pub mod tasks;
pub mod terminal_input;
pub mod terminal_messages;
pub mod terminal_state;
#[cfg(test)]
mod testing;
pub mod text_input;
pub mod timestamp;
pub mod tool_row;
pub mod transcript_rows;
pub mod transport;
pub mod trust;
pub mod uninstall;
pub mod update;
pub mod usage;
pub mod web_host;
pub mod writing;

pub use account_events::HarnessList;
pub use commands::Command;
pub use engine::{CLIENT_NAME, Engine, PackageFolder, ServiceChange, Wire};
pub use error::{Error, Result};
pub use event::{Event, PackageOutcome, PackageReport};
pub use session::Session;
pub use snapshot::Snapshot;
pub use state::{Connection, Effect, InView, State};
