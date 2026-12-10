//! `soyeht connect [--start]`: the bridge a client on another computer reaches the engine
//! through, over `ssh` (contract 22, section 4.1). It prints no JSON: standard output is the
//! greeting and then the engine's bytes, and the exit status says how it ended.

use crate::args::invalid;
use soyeht_cli::{
    Result,
    bridge::{Bridge, Services, Started},
};
use soyeht_platform::log;
use soyeht_protocol::{
    client_policy::BRIDGE_START_MS,
    profile::{ENGINE_SOCKET, Profile},
};
use soyeht_service::{Component, Error, Layout, Manager, Real};
use std::{path::PathBuf, sync::Arc, time::Duration};

/// The services of this profile, started the way `soyeht service start` starts them.
struct LoginServices {
    layout: Layout,
}

impl LoginServices {
    /// Starts both services, when both are registered: a machine with one of the two is not
    /// registered, and nothing is started on it.
    fn start_both(&self) -> std::result::Result<bool, Error> {
        let manager = Manager::new(&self.layout, &Real);
        for component in Component::START_ORDER {
            if !manager.status(component)?.registered {
                return Ok(false);
            }
        }
        manager.start(&Component::START_ORDER).map(|()| true)
    }
}

impl Services for LoginServices {
    fn start(&self) -> Started {
        match self.start_both() {
            Ok(true) => Started::Asked,
            Ok(false) | Err(Error::NotRegistered) => Started::NotRegistered,
            // ignored: what the service manager printed may name paths; the line says only that it refused
            Err(_) => {
                log::event("cli.connect_start_refused", &[]);
                Started::Refused
            }
        }
    }
}

/// Runs the bridge on this program's standard streams and returns its exit status.
pub fn execute(profile: &'static Profile, directory: PathBuf, args: &[String]) -> Result<i32> {
    let start = match args {
        [] => false,
        [flag] if flag == "--start" => true,
        _ => return Err(invalid("Expected connect or connect --start")),
    };
    let services: Option<Arc<dyn Services>> = match start {
        true => Some(Arc::new(LoginServices {
            layout: Layout::current(profile, directory.clone())?,
        })),
        false => None,
    };
    let bridge = Bridge {
        endpoint: &directory.join(ENGINE_SOCKET),
        directory: &directory,
        services,
        wait: Duration::from_millis(BRIDGE_START_MS),
    };
    Ok(bridge
        .run(std::io::stdin(), std::io::stdout().lock())
        .status())
}
