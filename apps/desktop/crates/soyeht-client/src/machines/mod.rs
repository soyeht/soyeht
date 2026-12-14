//! Machines other than the one the window runs on (contract 22, ADR 0178). A route is how a
//! client reaches one engine; this module holds the `ssh` route's side of the client.

mod gate;
mod greeting;
mod route_end;
mod ssh;
mod target;

pub use gate::{Admission, Gate, Held};
pub use greeting::{Greeting, Preamble};
pub use route_end::{Exit, Reason};
pub use ssh::{RouteEnd, Ssh, connect, program};
pub use target::Target;

#[cfg(test)]
mod tests;
