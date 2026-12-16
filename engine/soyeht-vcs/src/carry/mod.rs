//! Carrying the work of a folder to another machine as git (contract 26, sections 5 and 7.2).
//!
//! The source side reads a folder into commits without touching it ([`inspect`], [`capture`]);
//! the target side takes what a stranger sent ([`receive`], [`check_paths`]), picks the branch
//! ([`plan_branch`]) and writes the work into a worktree ([`apply`]). Every limit, every secret
//! name and the identity of the commits are arguments ([`Rules`]): the crate holds no number of
//! the contract. Git runs through `soyeht_process`, with every hook and every program the
//! repository configures switched off.
//!
//! Nothing here pushes: the branch reaches the target in a bundle that the carrier passes on.

mod apply;
mod branch;
mod bundle;
mod capture;
mod error;
mod git;
mod inspect;
mod lfs;
mod paths;
mod plan;
mod receive;
mod rules;
mod source;
mod submodule;

pub use apply::apply;
pub use branch::{BranchKind, BranchPlan, plan_branch};
pub use capture::{Capture, CaptureRequest, Manifest, capture, expire};
pub use error::{Error, Operation, Refusal, Result};
pub use inspect::{Inspection, inspect};
pub use paths::check_paths;
pub use plan::LeftBehind;
pub use receive::{Received, receive};
pub use rules::{Author, Limits, Listing, Rules};
