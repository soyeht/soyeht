#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use soyeht_engine::{errors::startup_failure, hooks::NoHooks, launch};
use std::{process::ExitCode, sync::Arc};

#[tokio::main]
async fn main() -> ExitCode {
    // The one thing the program does other than being the engine, and then it is not one.
    if let Some(done) = soyeht_engine::helper_removal::asked(std::env::args().skip(1)) {
        return done;
    }
    match launch::run(|_| Arc::new(NoHooks)).await {
        Ok(why) => ExitCode::from(soyeht_process::leave(why)),
        Err(error) => {
            // Copy diagnostics keeps only structured lines, so the reason it will not start is one:
            // its kind, never the text, which can carry a path (ADR 0088).
            soyeht_platform::log::failure("engine.startup_failed", &error);
            // The text a person reads in the terminal or the log: not the `Debug` form.
            eprintln!("soyeht-engine: {}", startup_failure(&error));
            ExitCode::FAILURE
        }
    }
}
