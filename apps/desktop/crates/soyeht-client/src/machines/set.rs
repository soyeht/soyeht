//! The engines of one session: the local one, always first, and one handle for each saved machine
//! (contract 22, ADR 0178). Each is whole and separate behind its own connection, snapshot,
//! cursor and reconnect; the set only keeps the client's record of them and answers, before
//! anything is said to an engine, which engine it is.

use super::{
    Gate, Held, MachineId, Route, Saved, Target, registry::Registry, revoke, saved::Loaded,
};
use crate::{
    autostart::Autostart,
    engine::{CLIENT_NAME, Engine, Holder},
    event::Event,
    web_host::Host,
};
use soyeht_protocol::client_policy;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// One machine of the session: its engine handle and the events that engine alone produces. A
/// command goes to the machine whose ids it carries, through `engine`, and to no other.
pub struct Machine {
    pub id: MachineId,
    pub name: String,
    pub engine: Engine,
    pub events: async_channel::Receiver<Event>,
}

/// What the gates of the engines share.
struct Shared {
    registry: Mutex<Registry>,
    holders: Mutex<Holders>,
}

/// The ways to close the connection of a machine from outside, and the holds that came before its
/// handle was attached.
#[derive(Default)]
struct Holders {
    live: HashMap<MachineId, Holder>,
    pending: HashMap<MachineId, Held>,
}

impl Holders {
    fn hold(&mut self, id: &MachineId, held: Held) {
        match self.live.get(id) {
            Some(holder) => holder.hold(held),
            None => {
                self.pending.insert(id.clone(), held);
            }
        }
    }

    fn attach(&mut self, id: &MachineId, holder: Holder) {
        if let Some(held) = self.pending.remove(id) {
            holder.hold(held);
        }
        self.live.insert(id.clone(), holder);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The machine runs for this session and is not written to the file: it is gone at the next start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsaved(pub MachineId);

/// A machine that a pairing made and that could not be kept on this computer, and what taking it
/// out again left behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotKept {
    pub removal: Removal,
}

impl NotKept {
    /// What to tell the person: this computer could not save the machine, so it was not added, and
    /// when this computer stays in the machine's list of devices, that too.
    pub fn words(&self) -> String {
        let saved = client_policy::MACHINE_NOT_SAVED;
        match self.removal {
            Removal::StillListed => {
                format!("{saved} {}", client_policy::MACHINE_REMOVE_STILL_LISTED)
            }
            Removal::Removed | Removal::NotRemovable => saved.to_owned(),
        }
    }
}

/// What removing a machine left behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Removed,
    /// This computer's own engine is not a machine that is removed: nothing was done.
    NotRemovable,
    /// A paired machine that could not be asked to revoke this computer: the device stays in
    /// that machine's list until it is revoked there.
    StillListed,
}

pub struct Set {
    shared: Arc<Shared>,
    machines: Vec<Machine>,
    ssh: PathBuf,
}

impl Set {
    /// The local engine at `socket`, which offers the window's browser (`host`), and the machines
    /// the device keeps beside it. The local engine connects first; the others each on their own.
    pub fn open(socket: PathBuf, autostart: Autostart, host: Option<Arc<Host>>) -> Self {
        // No `ssh` is a program that cannot start: the route ends as `ssh_unusable`.
        Self::open_with(
            socket,
            autostart,
            host,
            super::program().unwrap_or_default(),
        )
    }

    /// [`open`](Self::open) with the program to start in place of the system's `ssh`.
    pub fn open_with(
        socket: PathBuf,
        autostart: Autostart,
        host: Option<Arc<Host>>,
        ssh: PathBuf,
    ) -> Self {
        let directory = crate::local_preferences::directory(&socket);
        let loaded = Saved::load(&directory);
        let saved = loaded.machines.clone();
        let shared = Arc::new(Shared {
            registry: Mutex::new(Registry::new(directory, loaded)),
            holders: Mutex::default(),
        });
        let mut set = Self {
            shared,
            machines: Vec::new(),
            ssh,
        };
        let local = MachineId::local();
        let gate = set.gate(&local);
        let (engine, events) = Engine::start_gated(socket, autostart, host, Some(gate));
        set.attach(local, "", engine, events);
        for record in saved {
            set.start(&record);
        }
        set
    }

    /// A set that holds only `engine`, whose events are `events`, and keeps nothing on disk: a
    /// window that replays a recorded state.
    pub fn replay(engine: Engine, events: async_channel::Receiver<Event>) -> Self {
        // Nothing is kept: the empty record says its file could not be read, which is never written
        // over, so no machine added in a replay is saved and no path is read or made.
        let none = Loaded {
            machines: Vec::new(),
            foreign: Vec::new(),
            intact: false,
        };
        let shared = Arc::new(Shared {
            registry: Mutex::new(Registry::new(PathBuf::new(), none)),
            holders: Mutex::default(),
        });
        let mut set = Self {
            shared,
            machines: Vec::new(),
            ssh: PathBuf::new(),
        };
        set.attach(MachineId::local(), "", engine, events);
        set
    }

    /// The local machine first, then the others in the order they were added.
    pub fn machines(&self) -> &[Machine] {
        &self.machines
    }

    pub fn machine(&self, id: &MachineId) -> Option<&Machine> {
        self.machines.iter().find(|machine| &machine.id == id)
    }

    /// The machines the device keeps, as the file holds them.
    pub fn saved(&self) -> Vec<Saved> {
        lock(&self.shared.registry).saved().cloned().collect()
    }

    /// The target of a machine reached by `ssh`: what the person runs once in a terminal when its
    /// route needs a sign-in or a host key.
    pub fn target(&self, id: &MachineId) -> Option<Target> {
        lock(&self.shared.registry)
            .saved()
            .find(|record| &record.id == id)
            .and_then(|record| match &record.route {
                Route::Ssh { target } => Some(target.clone()),
                Route::Paired { .. } => None,
            })
    }

    /// Pairs this computer with the engine a pairing link names, as a computer: the engine's
    /// owner is asked to allow it, and what they see says it is a computer with full control
    /// (contract 22, section 5; the questions of #387). It blocks until the person there decides,
    /// the window expires, the attempt fails or `cancel` stops it, so it is not for the
    /// interface's own thread, and it needs no set: the answer is the credential, which the caller
    /// keeps with [`Set::add`] and a [`Route::Paired`].
    pub fn pair(
        link: &str,
        device_name: &str,
        progress: &mut dyn FnMut(crate::device::Progress),
        cancel: &crate::device::Cancel,
    ) -> crate::Result<crate::device::Credential> {
        crate::device::pair(
            link,
            device_name,
            Some(soyeht_protocol::DeviceKind::Computer),
            progress,
            cancel,
        )
    }

    /// Keeps a machine the person adds and starts its route. When the machine could not be written
    /// to the file it still runs for this session, and the answer says so ([`Unsaved`]): it would
    /// be gone at the next start.
    pub fn add(&mut self, name: &str, route: Route) -> Result<MachineId, Unsaved> {
        let record = Saved::new(name, route);
        let kept = lock(&self.shared.registry).add(record.clone());
        self.start(&record);
        if kept {
            Ok(record.id)
        } else {
            Err(Unsaved(record.id))
        }
    }

    /// Keeps the machine a pairing made. The device is already in that machine's list, so a
    /// credential this computer could not save is of no use and leaves a device there that the
    /// person cannot see: the machine is removed again, which revokes the device
    /// (`Set::remove`), and the answer says what that left ([`NotKept`]). It waits for the
    /// engine like `remove`, so it is not for the interface's own thread.
    pub fn keep_paired(
        &mut self,
        machine_name: &str,
        credential: crate::device::Credential,
    ) -> Result<MachineId, NotKept> {
        match self.add(machine_name, Route::Paired { credential }) {
            Ok(id) => Ok(id),
            Err(Unsaved(id)) => Err(NotKept {
                removal: self.remove(&id),
            }),
        }
    }

    /// Forgets a machine: its engine is stopped and nothing is kept for it. A paired machine is
    /// first asked to revoke this computer's device (contract 22, section 5); one that cannot be
    /// reached, or that answers with an error, is forgotten all the same, and the answer says
    /// that this computer stays in that machine's list of devices (`machineRemoveStillListed`).
    /// It waits for the engine: up to `machineProbeMs` for the answer, and when the connection
    /// ends with none, for each of up to two new connections too, so a machine that is slow to
    /// answer can take tens of seconds. It is not for the interface's own thread. The local
    /// engine is not a machine that is removed ([`Removal::NotRemovable`]).
    pub fn remove(&mut self, id: &MachineId) -> Removal {
        if id == &MachineId::local() {
            return Removal::NotRemovable;
        }
        let revoked = self.revoke_own_device(id);
        if let Some(position) = self.machines.iter().position(|machine| &machine.id == id) {
            self.machines.remove(position).engine.stop();
        }
        lock(&self.shared.registry).remove(id);
        let mut holders = lock(&self.shared.holders);
        holders.live.remove(id);
        holders.pending.remove(id);
        if revoked {
            Removal::Removed
        } else {
            Removal::StillListed
        }
    }

    /// Whether this computer's device is no longer on the paired machine `id`: always so for a
    /// machine that was not paired.
    fn revoke_own_device(&self, id: &MachineId) -> bool {
        let route = lock(&self.shared.registry)
            .saved()
            .find(|record| &record.id == id)
            .map(|record| record.route.clone());
        let Some(Route::Paired { credential }) = route else {
            return true;
        };
        revoke::own_device(self.machine(id).map(|machine| &machine.engine), &credential)
    }

    /// What to tell the person before the paired machine `id` is removed, when there is something:
    /// an engine that asks for the person's code refuses the node of a revoked device for a day, so
    /// this computer cannot pair with it again that day (`machineRemoveWaitsADay`; ADR 0164).
    pub fn removal_warning(&self, id: &MachineId) -> Option<&'static str> {
        let paired = lock(&self.shared.registry)
            .saved()
            .any(|record| &record.id == id && matches!(record.route, Route::Paired { .. }));
        let asks = self.machine(id)?.engine.asks_for_code();
        (paired && asks).then_some(client_policy::MACHINE_REMOVE_WAITS_A_DAY)
    }

    /// The person confirms the machine that answered `answered` (`machineEngineChangedConfirm`):
    /// that is its engine now, what was kept for the old one is dropped, and the route is dialled.
    /// Returns the engine id it held before.
    pub fn confirm(&self, id: &MachineId, answered: &str) -> Option<String> {
        let old = lock(&self.shared.registry).confirm(id, answered);
        self.machine(id)?.engine.try_again();
        old
    }

    /// The system woke, or says that its network path changed: every route follows the rule of
    /// contract 22, section 8.
    pub fn wake(&self) {
        for machine in &self.machines {
            machine.engine.wake();
        }
    }

    fn start(&mut self, record: &Saved) {
        let gate = Some(self.gate(&record.id));
        let (engine, events) = match &record.route {
            Route::Ssh { target } => Engine::start_ssh(self.ssh.clone(), target.clone(), gate),
            Route::Paired { credential } => {
                Engine::start_device(credential.clone(), CLIENT_NAME, gate)
            }
        };
        self.attach(record.id.clone(), &record.name, engine, events);
    }

    fn attach(
        &mut self,
        id: MachineId,
        name: &str,
        engine: Engine,
        events: async_channel::Receiver<Event>,
    ) {
        lock(&self.shared.holders).attach(&id, engine.holder());
        self.machines.push(Machine {
            id,
            name: name.to_owned(),
            engine,
            events,
        });
    }

    /// The question an engine of this machine is asked with the id of its greeting.
    fn gate(&self, id: &MachineId) -> Gate {
        let (shared, id) = (Arc::clone(&self.shared), id.clone());
        Arc::new(move |answered: &str| {
            let verdict = lock(&shared.registry).admit(&id, answered);
            let mut holders = lock(&shared.holders);
            for displaced in &verdict.displaced {
                holders.hold(displaced, Held::SameEngine);
            }
            verdict.admission
        })
    }
}

impl Drop for Set {
    fn drop(&mut self) {
        // The gates reach the handles through `holders`, and the handles hold the gates.
        let mut holders = lock(&self.shared.holders);
        holders.live.clear();
        holders.pending.clear();
    }
}
