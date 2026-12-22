//! A session of the set for the tests: the local engine, which a scripted engine answers at
//! `listener`, and the machines an `ssh` of the test reaches, each by its own pipes.
#![allow(dead_code)]

use crate::fake_engine::{FakeEngine, wait_for};
use crate::fake_ssh::{Fake, Pipes, bridges};
use soyeht_client::{
    Event,
    autostart::Autostart,
    machines::{MachineId, Route, Set, Target},
    web_host::{Host, Page, Pages},
};
use soyeht_platform::local::Listener;
use std::{path::PathBuf, sync::Arc};

struct NoPane;

impl Pages for NoPane {
    fn page(&self, _: &str) -> Option<Arc<dyn Page>> {
        None
    }
}

/// A session of the local engine, which a scripted engine answers at `listener`, and the machines
/// `hosts` that an `ssh` of the test reaches; each machine has its own scripted engine.
pub struct Session {
    pub set: Set,
    pub listener: Listener,
    pub ssh: Fake,
    pub pipes: Vec<Pipes>,
    pub directory: PathBuf,
}

pub fn session(name: &str, hosts: &[&str]) -> Session {
    let directory = std::env::temp_dir().join(format!("soyeht-set-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let socket = directory.join("e.sock");
    let listener = Listener::bind(&socket).unwrap();
    let (ssh, pipes) = bridges(name, hosts);
    let host = Some(Arc::new(Host::new(Arc::new(NoPane))));
    let set = Set::open_with(socket, Autostart::Off, host, ssh.program.clone());
    Session {
        set,
        listener,
        ssh,
        pipes,
        directory,
    }
}

impl Session {
    pub fn add(&mut self, host: &str) -> MachineId {
        let target = Target::parse(&format!("ana@{host}")).unwrap();
        self.set.add(host, Route::Ssh { target }).unwrap()
    }

    /// A machine reached by the paired route with `credential`.
    pub fn add_paired(
        &mut self,
        name: &str,
        credential: soyeht_client::device::Credential,
    ) -> MachineId {
        self.set.add(name, Route::Paired { credential }).unwrap()
    }

    pub fn events(&self, id: &MachineId) -> async_channel::Receiver<Event> {
        self.set.machine(id).unwrap().events.clone()
    }

    pub fn finish(self) {
        drop(self.set);
        std::fs::remove_dir_all(&self.ssh.directory).unwrap();
        std::fs::remove_dir_all(&self.directory).unwrap();
    }
}

/// The local engine, answering with the id `engine_id`, once the client has reported it connected.
pub fn local_answers_as(session: &Session, engine_id: &str) -> FakeEngine {
    let mut local = FakeEngine::accept_as(&session.listener, engine_id);
    local.handshake();
    wait_for(&session.events(&MachineId::local()), |e| {
        matches!(e, Event::Connected(_))
    });
    local
}
