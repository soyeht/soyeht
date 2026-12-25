//! Machines other than the one the window runs on (contract 22, ADR 0178). A route is how a
//! client reaches one engine; this module holds the `ssh` route's side of the client.

mod engine_in_view;
mod gate;
mod greeting;
mod host_files;
mod leave;
mod names;
mod own_address;
mod paired;
mod pane_links;
mod presence;
mod registry;
mod removal;
mod revoke;
mod route_end;
mod saved;
mod set;
mod ssh;
mod target;
mod wake;

pub use engine_in_view::EngineInView;
pub use gate::{Admission, Gate, Held};
pub use greeting::{Greeting, Preamble};
pub use host_files::{FolderChooser, folder_chooser, paths_dialect, stage_file, web_pane_refusal};
pub use leave::leave_paired;
pub use names::{linger_command, scrub};
pub use own_address::remote_own_address;
pub(crate) use paired::{dial_failed, reason as paired_reason};
pub use pane_links::{address_refusal, file_opening};
pub use presence::{Linger, Named, PRESS_SHOWN, Presence, Status};
pub use removal::RemovalRule;
pub use route_end::{Exit, Reason};
pub use saved::{MachineId, Route, Saved};
pub use set::{Cause, Machine, NotAdded, NotKept, Pairing, Removal, Set};
pub use ssh::{RouteEnd, Ssh, connect, program};
pub use target::Target;
pub use wake::Clock;

/// What the window calls the computer it runs on, in its list of machines.
pub const THIS_COMPUTER: &str = "This computer";

#[cfg(test)]
mod tests;
