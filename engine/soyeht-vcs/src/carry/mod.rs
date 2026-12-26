//! Carrying the work of a folder to another machine as git (contract 26, sections 5 and 7.2).
//!
//! The source side reads a folder into commits without touching it ([`inspect`], [`capture`]);
//! the target side takes what a stranger sent ([`receive`], [`check_paths`]), picks the branch
//! ([`plan_branch`]) and writes the work into a worktree ([`apply`]). Every limit, every secret
//! name and the identity of the commits are arguments ([`Rules`]): the crate holds no number of
//! the contract. Git runs through `soyeht_process`, with every hook and every program the
//! repository configures switched off.
//!
//! Git 2.31 or later is required on the target (`receive` and `apply` refuse an older one): the
//! hardening reads settings from the environment. The guarantee about paths does not rest on
//! git's own object checks (`transfer.fsckObjects`, which older versions apply less strictly): the
//! names and links of every carried tree, the head included, are read and checked before any
//! file is written.
//!
//! A move pushes nothing by itself: the branch reaches the target in a bundle that the carrier
//! passes on. [`push`] is the person's own step, "Push the branch", with their own credentials.

mod apply;
mod branch;
mod bundle;
mod capture;
mod clone;
mod error;
mod git;
mod identify;
mod inspect;
mod lfs;
mod paths;
mod plan;
mod push;
mod receive;
mod rules;
mod source;
mod submodule;

pub use apply::apply;
pub use branch::{BranchKind, BranchPlan, expect_branch, plan_branch};
pub use capture::{Capture, CaptureRequest, Manifest, capture, delete_references};
pub use clone::clone;
pub use error::{Error, Operation, Refusal, Result};
pub use git::{is_move_id, is_object_id};
pub use identify::{Identity, identify};
pub use inspect::{Inspection, inspect};
pub use lfs::{LfsLeft, pointers_left};
pub use paths::check_paths;
pub use plan::LeftBehind;
pub use push::{Pushed, push};
pub use receive::{Received, carried_work, receive};
pub use rules::{Author, Limits, Listing, Rules};
