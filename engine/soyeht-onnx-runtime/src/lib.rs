#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
//! The ONNX Runtime as the person's own file: the one place that pins it, installs it and loads it
//! (ADR 0166, section 8). Nothing of it is linked into a program of ours or fetched by itself.
//!
//! - `pins`: what is pinned for each system, from `scripts/third_party/onnxruntime.json`: the wheel
//!   of Microsoft's `onnxruntime` package on the Python Package Index (MIT), and the library, the
//!   license and the third-party notices taken out of it, each with its size and SHA-256.
//! - `install`: the opt-in download. The wheel is checked against its pin, only the three files are
//!   taken out and each is checked again, and the library is written last (its presence says the
//!   runtime is installed).
//! - `load`: the library is checked against its pin once for the process, immediately before it is
//!   first loaded: its folder must hold only the pinned files, and the file that was hashed is held
//!   open until it loads (`soyeht_platform::library`: on Linux it loads through that open file and
//!   its system needs are opened first by soname, so its `$ORIGIN` run path is never searched; on
//!   Windows only the system folder is searched for what it imports). It is handed to `ort`; a
//!   refusal says its cause.
//!
//! The runtime sits in one folder under the models folder of a data directory
//! (`<models>/onnxruntime-<version>`): the avatar build and the voice models of the Windows and
//! Linux app share it.

mod install;
mod load;
mod pins;

pub use install::{Curl, Fetch, InstallError, REDIRECTS, download, install, install_with, remove};
pub use load::{Cause, LoadError, environment};
/// `ort`, whose version only this crate pins.
pub use ort;
pub use pins::{
    ID, Pinned, folder, installed_library, license, pinned, sha256_hex, verified_library,
};
