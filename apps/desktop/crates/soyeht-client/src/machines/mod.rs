//! Machines other than the one the window runs on (contract 22, ADR 0178). A route is how a
//! client reaches one engine; this module holds the `ssh` route's side of the client.

mod gate;
mod greeting;
mod names;
mod presence;
mod registry;
mod route_end;
mod saved;
mod set;
mod ssh;
mod target;
mod wake;

pub use gate::{Admission, Gate, Held};
pub use greeting::{Greeting, Preamble};
pub use names::{is_local_address, linger_command, scrub};
pub use presence::{Linger, Named, Presence, Status};
pub use route_end::{Exit, Reason};
pub use saved::{MachineId, Route, Saved};
pub use set::{Machine, Set};
pub use ssh::{RouteEnd, Ssh, connect, program};
pub use target::Target;
pub use wake::Clock;

#[cfg(test)]
mod tests;
