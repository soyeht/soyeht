//! The engines of one session: the local one, always first, and one handle for each saved machine
//! (contract 22, ADR 0178). Each is whole and separate behind its own connection, snapshot,
//! cursor and reconnect; the set only keeps the client's record of them and answers, before
//! anything is said to an engine, which engine it is.

use super::{
    Gate, Held, MachineId, Route, Saved, THIS_COMPUTER, Target,
    gate::Admission,
    registry::{ConfirmError, Registry},
    revoke,
    saved::Loaded,
    scrub,
};
use crate::{
    autostart::Autostart,
    engine::{CLIENT_NAME, Engine, Holder, PackageFolder},
    event::Event,
    r#move::{Computer, Computers},
    web_host::Host,
};
use soyeht_protocol::{
    MovePeer,
    client_policy::{self, MOVE_ANOTHER_COMPUTER, MOVE_THIS_COMPUTER},
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// One machine of the session: its engine handle and the events that engine alone produces. A
/// command goes to the machine whose ids it carries, through `engine`, and to no other.
pub struct Machine {
    pub id: MachineId,
    pub name: String,
    pub engine: Arc<Engine>,
    pub events: async_channel::Receiver<Event>,
}

impl Machine {
    /// This machine as an end of a move, its engine being `engine_id`. The other engine keeps the
    /// name and shows it on its own machine, where "This computer" would be another one: this
    /// computer goes by the name its own engine gives it, and with none it is only another one
    /// there and this one here.
    fn computer(&self, engine_id: String) -> Computer {
        let (name, listed) = if self.id == MachineId::local() {
            let said = self.engine.machine_name().map(|name| scrub(&name));
            (said.filter(|name| !name.is_empty()), THIS_COMPUTER)
        } else {
            (Some(self.name.clone()), self.name.as_str())
        };
        Computer {
            peer: MovePeer {
                engine_id,
                name: name
                    .clone()
                    .unwrap_or_else(|| MOVE_ANOTHER_COMPUTER.to_owned()),
            },
            name: name.unwrap_or_else(|| MOVE_THIS_COMPUTER.to_owned()),
            listed: listed.to_owned(),
            machine: Arc::new(self.engine.wire()),
        }
    }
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
    /// The machines closed because another one reaches their engine.
    beside: HashSet<MachineId>,
}

impl Holders {
    fn hold(&mut self, id: &MachineId, held: Held) {
        self.note(id, &held);
        match self.live.get(id) {
            Some(holder) => holder.hold(held),
            None => {
                self.pending.insert(id.clone(), held);
            }
        }
    }

    fn note(&mut self, id: &MachineId, held: &Held) {
        if *held == Held::SameEngine {
            self.beside.insert(id.clone());
        } else {
            self.beside.remove(id);
        }
    }

    fn attach(&mut self, id: &MachineId, holder: Holder) {
        if let Some(held) = self.pending.remove(id) {
            holder.hold(held);
        }
        self.live.insert(id.clone(), holder);
    }

    fn take_beside(&mut self) -> HashSet<MachineId> {
        let freed = std::mem::take(&mut self.beside);
        self.pending.retain(|other, _| !freed.contains(other));
        freed
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why a machine was not added as asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotAdded {
    /// It is in the set and not written to the file, so it would be gone at the next start: the
    /// caller takes it out again ([`Set::remove`]).
    Unsaved(MachineId),
    /// A paired route to an engine this client holds already (its own, or a paired machine's):
    /// nothing was added, and this is what revoking the new device there left.
    SameEngine(Removal),
}

/// Why a machine that a pairing made is not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    NotSaved,
    SameEngine,
}

/// A machine that a pairing made and that is not kept on this computer: why, and what taking it
/// out again left behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotKept {
    pub cause: Cause,
    pub removal: Removal,
}

impl NotKept {
    /// What to tell the person: why the machine was not added, and when this computer stays in
    /// the machine's list of devices, that too.
    pub fn words(&self) -> String {
        let why = match self.cause {
            Cause::NotSaved => client_policy::MACHINE_NOT_SAVED,
            Cause::SameEngine => client_policy::MACHINE_SAME_ENGINE,
        };
        match self.removal {
            Removal::StillListed => {
                format!("{why} {}", client_policy::MACHINE_REMOVE_STILL_LISTED)
            }
            Removal::Removed | Removal::NotRemovable | Removal::NotSaved => why.to_owned(),
        }
    }
}

/// What a revocation that was tried (`revoked`, or not) leaves.
fn left_by(revoked: bool) -> Removal {
    if revoked {
        Removal::Removed
    } else {
        Removal::StillListed
    }
}

/// What removing a machine left behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Removed,
    /// This computer's own engine is not a machine that is removed: nothing was done.
    NotRemovable,
    /// The updated list could not be written to disk, so the machine was not removed.
    NotSaved,
    /// A paired machine that could not be asked to revoke this computer: the device stays in
    /// that machine's list until it is revoked there.
    StillListed,
}

/// A pairing of this computer from a session of machines ([`Set::pairing`]).
pub struct Pairing(Arc<Shared>);

impl Pairing {
    /// Pairs this computer with the engine a pairing link names, as a computer: the engine's
    /// owner is asked to allow it, and what they see says it is a computer with full control
    /// (contract 22, section 5; the questions of #387). It blocks until the person there decides,
    /// the window expires, the attempt fails or `cancel` stops it, so it is not for the
    /// interface's own thread. The answer is the credential, which the caller keeps with
    /// [`Set::keep_paired`].
    ///
    /// A link that names this computer's own engine, or a machine it is paired with already, is
    /// refused before anything is sent (`machineSameEngine`): the other side would keep a device
    /// that this computer cannot use. An id that only an `ssh` route claims is not refused: a
    /// paired route wins over it (section 3).
    pub fn pair(
        &self,
        link: &str,
        device_name: &str,
        progress: &mut dyn FnMut(crate::device::Progress),
        cancel: &crate::device::Cancel,
    ) -> crate::Result<crate::device::Credential> {
        let named = crate::device::parse_link(link).map_err(crate::Error::Pairing)?;
        if lock(&self.0.registry).holds_as_own_or_paired(&named.engine_id) {
            return Err(crate::Error::NotOffered(client_policy::MACHINE_SAME_ENGINE));
        }
        crate::device::pair(
            link,
            device_name,
            Some(soyeht_protocol::DeviceKind::Computer),
            progress,
            cancel,
        )
    }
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

    /// Puts another machine beside the one of a [`replay`](Self::replay), in the same way.
    pub fn replay_beside(
        &mut self,
        name: &str,
        route: Route,
        (engine, events): (Engine, async_channel::Receiver<Event>),
    ) -> MachineId {
        let record = Saved::new(name, route);
        // Nothing of a replay is kept, so there is nothing to say of it not being saved.
        lock(&self.shared.registry).push(record.clone());
        self.attach(record.id.clone(), name, engine, events);
        record.id
    }

    /// The local machine first, then the others in the order they were added.
    pub fn machines(&self) -> &[Machine] {
        &self.machines
    }

    pub fn machine(&self, id: &MachineId) -> Option<&Machine> {
        self.machines.iter().find(|machine| &machine.id == id)
    }

    /// The computers a session of the machine `source` can move between (contract 26, section
    /// 10.2): `source`, and every other machine whose engine this client has recorded, one that
    /// is away included.
    pub fn computers(&self, source: &MachineId) -> Computers {
        let engines = lock(&self.shared.registry).engines();
        let mut computers = Computers::default();
        for (id, engine_id) in engines {
            let Some(machine) = self.machine(&id) else {
                continue;
            };
            let computer = machine.computer(engine_id);
            if &id == source {
                computers.source = Some(computer);
            } else {
                computers.others.push(computer);
            }
        }
        computers
    }

    /// Has the machine `id` be the engine `engine_id`, called `name` and offering `capabilities`,
    /// for a window that replays a recorded state ([`replay`](Self::replay)): nothing is asked.
    pub fn replay_engine(
        &self,
        id: &MachineId,
        (engine_id, name): (&str, &str),
        capabilities: Vec<serde_json::Value>,
    ) {
        lock(&self.shared.registry).admit(id, engine_id);
        if let Some(machine) = self.machine(id) {
            machine.engine.replay_said(name, capabilities);
        }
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

    /// What a pairing from this session is made with. It is owned, so that the pairing, which
    /// waits for the person, runs off the interface's thread.
    pub fn pairing(&self) -> Pairing {
        Pairing(Arc::clone(&self.shared))
    }

    /// Keeps a machine the person adds and starts its route. When the machine could not be written
    /// to the file the answer says so ([`NotAdded::Unsaved`]) and the machine is in the set until
    /// the caller takes it out again with [`remove`](Self::remove), which every caller does: it
    /// would be gone at the next start.
    ///
    /// A paired route is checked again for the engine it names, as [`Pairing::pair`] checked
    /// before it began: a pairing waits for a person, and the id of the local engine is unknown
    /// until it first connects. One that is refused has its device revoked
    /// ([`NotAdded::SameEngine`]), which waits for the engine, so a paired route is not added on
    /// the interface's own thread.
    pub fn add(&mut self, name: &str, route: Route) -> Result<MachineId, NotAdded> {
        let record = Saved::new(name, route);
        let mut registry = lock(&self.shared.registry);
        if let Route::Paired { credential } = &record.route
            && registry.holds_as_own_or_paired(credential.engine_id())
        {
            // The very access that is kept already is one device: revoking it would cut that
            // machine off.
            let again = registry.saved().any(|kept| kept.route == record.route);
            drop(registry);
            let removal = if again {
                Removal::Removed
            } else {
                Self::revoke_paired(None, credential)
            };
            return Err(NotAdded::SameEngine(removal));
        }
        let kept = registry.add(record.clone());
        let displaced: Vec<MachineId> = match (kept, &record.route) {
            (true, Route::Paired { credential }) => registry
                .saved()
                .filter(|other| {
                    other.id != record.id
                        && other.engine_id.as_deref() == Some(credential.engine_id())
                })
                .map(|other| other.id.clone())
                .collect(),
            _ => Vec::new(),
        };
        if kept {
            let mut holders = lock(&self.shared.holders);
            for id in &displaced {
                holders.hold(id, Held::SameEngine);
            }
            drop(holders);
        }
        drop(registry);
        if kept {
            self.start(&record);
            Ok(record.id)
        } else {
            Err(NotAdded::Unsaved(record.id))
        }
    }

    /// Keeps the machine a pairing made. The device is already in that machine's list, so a
    /// credential this computer could not save is of no use and leaves a device there that the
    /// person cannot see: the device is revoked and the answer says what that left ([`NotKept`]).
    /// The same goes for one whose engine the client holds by now (see [`add`](Self::add)). It
    /// waits for the engine like `remove`, so it is not for the interface's own thread.
    pub fn keep_paired(
        &mut self,
        machine_name: &str,
        credential: crate::device::Credential,
    ) -> Result<MachineId, NotKept> {
        match self.add(
            machine_name,
            Route::Paired {
                credential: credential.clone(),
            },
        ) {
            Ok(id) => Ok(id),
            Err(NotAdded::Unsaved(_)) => Err(NotKept {
                cause: Cause::NotSaved,
                removal: Self::revoke_paired(None, &credential),
            }),
            Err(NotAdded::SameEngine(removal)) => Err(NotKept {
                cause: Cause::SameEngine,
                removal,
            }),
        }
    }

    /// Forgets a machine: a paired machine is first asked to revoke this computer's device
    /// (contract 22, section 5), then the machine is taken off disk and stopped. One that cannot
    /// be reached, or that answers with an error, is forgotten all the same, and the answer says
    /// that this computer stays in that machine's list of devices (`machineRemoveStillListed`).
    /// If the updated list cannot be written to disk, nothing is removed ([`Removal::NotSaved`]).
    /// It waits for the engine: up to `machineProbeMs` for the answer, and when the connection
    /// ends with none, for each of up to two new connections too, so a machine that is slow to
    /// answer can take tens of seconds. It is not for the interface's own thread. The local
    /// engine is not a machine that is removed ([`Removal::NotRemovable`]).
    pub fn remove(&mut self, id: &MachineId) -> Removal {
        let revocation = match self.prepare_revoke(id) {
            None => Removal::Removed,
            Some((engine, credential)) => Self::revoke_paired(Some(&engine), &credential),
        };
        match self.finish_remove(id) {
            Removal::Removed => revocation,
            other => other,
        }
    }

    /// Prepares a paired machine for revocation while keeping it in the set and on disk so that
    /// quitting in between leaves it in the list. Returns the retired engine handle and credential
    /// to pass to [`revoke_paired`](Self::revoke_paired) off the interface's thread, or `None` for
    /// a non-paired or absent machine.
    pub fn prepare_revoke(
        &self,
        id: &MachineId,
    ) -> Option<(Arc<Engine>, crate::device::Credential)> {
        let credential = lock(&self.shared.registry)
            .saved()
            .find(|record| &record.id == id)
            .and_then(|record| match &record.route {
                Route::Paired { credential } => Some(credential.clone()),
                Route::Ssh { .. } => None,
            })?;
        let machine = self.machine(id)?;
        // The revocation ends the connection, and a new one would be refused: the route is
        // not dialled again, and says nothing of it.
        machine.engine.retire();
        Some((Arc::clone(&machine.engine), credential))
    }

    /// Revokes this computer's device on a paired machine. Blocks on the network, so it is not for
    /// the interface's own thread.
    pub fn revoke_paired(
        engine: Option<&Engine>,
        credential: &crate::device::Credential,
    ) -> Removal {
        left_by(revoke::own_device(engine, credential))
    }

    /// The machine stays after [`prepare_revoke`](Self::prepare_revoke): it is dialled again.
    pub fn keep(&self, id: &MachineId) {
        if let Some(machine) = self.machine(id) {
            machine.engine.reinstate();
        }
    }

    /// Removes `id` from disk first and then from this set, stopping its engine. Returns
    /// [`Removal::NotSaved`] when the disk refuses, leaving the machine in place.
    pub fn finish_remove(&mut self, id: &MachineId) -> Removal {
        if id == &MachineId::local() {
            return Removal::NotRemovable;
        }
        // Kept over the holds, so that no machine is closed for one that is just gone.
        let mut registry = lock(&self.shared.registry);
        if !registry.remove(id) {
            drop(registry);
            self.keep(id);
            return Removal::NotSaved;
        }
        let mut holders = lock(&self.shared.holders);
        holders.live.remove(id);
        holders.pending.remove(id);
        holders.beside.remove(id);
        // It may be the one the others were closed for. Each is dialled, and what its engine
        // answers says again whether it stays.
        let freed = holders.take_beside();
        drop(holders);
        drop(registry);
        if let Some(position) = self.machines.iter().position(|machine| &machine.id == id) {
            self.machines.remove(position).engine.stop();
        }
        self.retry_freed(&freed);
        Removal::Removed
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
    /// Returns the engine id it held before, or `Err` when another member holds that engine or the
    /// disk refused the change.
    pub fn confirm(&self, id: &MachineId, answered: &str) -> Result<Option<String>, &'static str> {
        let mut registry = lock(&self.shared.registry);
        match registry.confirm(id, answered) {
            Ok(old) => {
                let mut holders = lock(&self.shared.holders);
                holders.beside.remove(id);
                let freed = holders.take_beside();
                drop(holders);
                drop(registry);
                if let Some(machine) = self.machine(id) {
                    machine.engine.forget_said();
                    machine.engine.try_again();
                }
                self.retry_freed(&freed);
                Ok(old)
            }
            Err(ConfirmError::SameEngine) => {
                lock(&self.shared.holders).hold(id, Held::SameEngine);
                Err(client_policy::MACHINE_SAME_ENGINE)
            }
            Err(ConfirmError::NotSaved) => Err(client_policy::MACHINE_NOT_SAVED),
        }
    }

    fn retry_freed(&self, freed: &HashSet<MachineId>) {
        for machine in freed.iter().filter_map(|other| self.machine(other)) {
            machine.engine.try_again();
        }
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
        // The folder of avatar packages is the local engine's.
        let packages = PackageFolder::Elsewhere;
        let (engine, events) = match &record.route {
            Route::Ssh { target } => {
                Engine::start_ssh(self.ssh.clone(), target.clone(), gate, packages)
            }
            Route::Paired { credential } => {
                Engine::start_device(credential.clone(), CLIENT_NAME, gate, packages)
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
            engine: Arc::new(engine),
            events,
        });
    }

    /// The question an engine of this machine is asked with the id of its greeting.
    fn gate(&self, id: &MachineId) -> Gate {
        let (shared, id) = (Arc::clone(&self.shared), id.clone());
        Arc::new(move |answered: &str| {
            // Kept until the holds say the same as the verdict.
            let mut registry = lock(&shared.registry);
            let verdict = registry.admit(&id, answered);
            let mut holders = lock(&shared.holders);
            for displaced in &verdict.displaced {
                holders.hold(displaced, Held::SameEngine);
            }
            match &verdict.admission {
                Admission::Admit => {
                    holders.beside.remove(&id);
                }
                Admission::Hold(held) => holders.note(&id, held),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_with_no_name_of_its_own_is_another_one_to_the_other_end_of_a_move() {
        let (engine, _unreached) = Engine::start(PathBuf::from("no-engine.sock"));
        let set = Set::replay(engine, async_channel::unbounded().1);
        for (said, told, here) in [
            ("box", "box", "box"),
            ("", MOVE_ANOTHER_COMPUTER, MOVE_THIS_COMPUTER),
        ] {
            set.replay_engine(&MachineId::local(), ("e", said), Vec::new());
            let source = set.computers(&MachineId::local()).source.unwrap();
            assert_eq!((source.peer.name.as_str(), &*source.name), (told, here));
        }
    }

    #[test]
    fn only_the_local_engine_of_a_set_keeps_the_avatar_packages() {
        let directory = crate::testing::scratch("set-packages");
        std::fs::create_dir_all(&directory).unwrap();
        let none = directory.join("no-ssh");
        let mut set = Set::open_with(directory.join("e.sock"), Autostart::Off, None, none);
        let target = super::super::Target::parse("ana@box").unwrap();
        set.add("box", Route::Ssh { target }).unwrap();
        let credential = crate::device::Credential::from_json(
            &serde_json::json!({"engine_id": "e", "device_id": "d", "address": "127.0.0.1:9",
                "token": "t", "key": "k", "engine_key": "k"})
            .to_string(),
        )
        .unwrap();
        set.add("mac", Route::Paired { credential }).unwrap();
        let kept: Vec<&PackageFolder> = set
            .machines()
            .iter()
            .map(|machine| machine.engine.packages())
            .collect();
        assert_eq!(
            kept,
            [
                &PackageFolder::Profile,
                &PackageFolder::Elsewhere,
                &PackageFolder::Elsewhere
            ]
        );
        drop(set);
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
