//! The check of which engine answered, before the client says anything to it (contract 22,
//! section 3). The client records the engine id of a saved machine at the first connection and
//! checks it at every later one; what the answer means is the set of machines' to decide, and the
//! connection only holds still while the person does.

use std::sync::Arc;

/// Why a connection was closed with nothing sent but what the client says first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    /// The machine answered with another engine id than the one recorded (`machineEngineChanged`):
    /// nothing kept for the old one is used until the person confirms.
    Changed { recorded: String, answered: String },
    /// The machine answered with the id of the local engine or of another saved machine
    /// (`machineSameEngine`): refused, not merged.
    SameEngine,
}

/// What the check says of an engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admission {
    Admit,
    Hold(Held),
}

/// Asked with the engine id of the greeting, on the thread that connects.
pub type Gate = Arc<dyn Fn(&str) -> Admission + Send + Sync>;
