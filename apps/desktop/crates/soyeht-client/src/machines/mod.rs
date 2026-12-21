//! Machines other than the one the window runs on (contract 22, ADR 0178). A route is how a
//! client reaches one engine; this module holds the `ssh` route's side of the client.

mod gate;
mod greeting;
mod own_address;
mod paired;
mod registry;
mod revoke;
mod route_end;
mod saved;
mod set;
mod ssh;
mod target;

pub use gate::{Admission, Gate, Held};
pub use greeting::{Greeting, Preamble};
pub use own_address::remote_own_address;
pub(crate) use paired::{dial_failed, reason as paired_reason};
pub use route_end::{Exit, Reason};
pub use saved::{MachineId, Route, Saved};
pub use set::{Cause, Machine, NotAdded, NotKept, Pairing, Removal, Set};
pub use ssh::{RouteEnd, Ssh, connect, program};
pub use target::Target;

#[cfg(test)]
mod tests;
