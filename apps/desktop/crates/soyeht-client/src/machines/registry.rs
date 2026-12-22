//! Which engine each machine reaches, and the rules about it (contract 22, section 3). The client
//! records the engine id of a saved machine at its first connection and checks it at every later
//! one; two machines are never one engine. The answer is an [`Admission`] before anything is said
//! to the engine.

use super::{Admission, Held, MachineId, Route, Saved, saved::Loaded};
use std::{cmp::Reverse, path::PathBuf};

/// What a connection stands on, in the order the contract settles a clash: the client's own engine
/// is the local one, a paired engine proved itself, and an `ssh` route only claims its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Standing {
    Ssh,
    Paired,
    Local,
}

/// The engine id a machine holds, and when it came to hold it: of two routes with the same
/// standing, the later is the one closed.
struct Claim {
    engine_id: String,
    order: u64,
}

struct Member {
    id: MachineId,
    standing: Standing,
    /// The record that is kept; none for the local engine.
    saved: Option<Saved>,
    claim: Option<Claim>,
}

impl Member {
    /// Which of two machines that name one engine keeps it: the higher is the one that stays.
    fn rank(&self) -> Option<(Standing, Reverse<u64>)> {
        let claim = self.claim.as_ref()?;
        Some((self.standing, Reverse(claim.order)))
    }

    /// Holds `engine_id` as this machine's engine, and says what it held before.
    fn record(&mut self, engine_id: &str, order: u64) -> Option<Claim> {
        if let Some(saved) = &mut self.saved {
            saved.engine_id = Some(engine_id.to_owned());
        }
        self.claim.replace(Claim {
            engine_id: engine_id.to_owned(),
            order,
        })
    }
}

/// What an admission decided besides its own answer.
pub struct Verdict {
    pub admission: Admission,
    /// The machines that held the same engine with a lower standing, which the caller closes.
    pub displaced: Vec<MachineId>,
}

pub struct Registry {
    members: Vec<Member>,
    next_order: u64,
    directory: PathBuf,
    /// Records of the file this version cannot read, written back with the others.
    foreign: Vec<serde_json::Value>,
    /// Whether the file could be read when it was loaded: one that could not is not written over.
    intact: bool,
}

impl Registry {
    /// The local engine, then the machines `loaded` holds in the order the person added them.
    pub fn new(directory: PathBuf, loaded: Loaded) -> Self {
        let mut registry = Self {
            members: Vec::new(),
            next_order: 0,
            directory,
            foreign: loaded.foreign,
            intact: loaded.intact,
        };
        registry.members.push(Member {
            id: MachineId::local(),
            standing: Standing::Local,
            saved: None,
            claim: None,
        });
        for record in loaded.machines {
            registry.push(record);
        }
        registry
    }

    fn push(&mut self, mut record: Saved) {
        let standing = match &record.route {
            Route::Ssh { .. } => Standing::Ssh,
            // The pairing link named the engine, and it proves itself with the key the link gave:
            // what an engine at the address says it is, before that proof, is compared with this
            // and never recorded.
            Route::Paired { credential } => {
                record.engine_id = Some(credential.engine_id().to_owned());
                Standing::Paired
            }
        };
        let claim = record.engine_id.clone().map(|engine_id| Claim {
            engine_id,
            order: self.take_order(),
        });
        self.members.push(Member {
            id: record.id.clone(),
            standing,
            saved: Some(record),
            claim,
        });
    }

    fn take_order(&mut self) -> u64 {
        self.next_order += 1;
        self.next_order
    }

    /// The machines kept, in order.
    pub fn saved(&self) -> impl Iterator<Item = &Saved> {
        self.members
            .iter()
            .filter_map(|member| member.saved.as_ref())
    }

    /// Whether `engine_id` is the engine of this computer or of a paired machine, which a pairing
    /// would not win over. An `ssh` route only claims its id.
    pub fn holds_as_own_or_paired(&self, engine_id: &str) -> bool {
        self.members.iter().any(|member| {
            member.standing != Standing::Ssh
                && member
                    .claim
                    .as_ref()
                    .is_some_and(|claim| claim.engine_id == engine_id)
        })
    }

    /// Each engine this client knows, once, with the machine that holds it: of two machines that
    /// name one engine, the one whose connection stays.
    pub fn engines(&self) -> Vec<(MachineId, String)> {
        self.members
            .iter()
            .filter_map(|member| {
                let engine_id = &member.claim.as_ref()?.engine_id;
                let outranked = self.members.iter().any(|other| {
                    other.claim.as_ref().map(|claim| &claim.engine_id) == Some(engine_id)
                        && other.rank() > member.rank()
                });
                (!outranked).then(|| (member.id.clone(), engine_id.clone()))
            })
            .collect()
    }

    /// Keeps a machine the person adds.
    /// Whether the machine is kept: written to the file, so that it is there at the next start.
    pub fn add(&mut self, record: Saved) -> bool {
        self.push(record);
        self.persist()
    }

    /// Forgets a machine, and the engine id it held.
    pub fn remove(&mut self, id: &MachineId) {
        self.members
            .retain(|member| member.saved.is_none() || &member.id != id);
        self.persist();
    }

    /// Which engine answered `id`'s connection: the answer to give before the client says anything.
    pub fn admit(&mut self, id: &MachineId, answered: &str) -> Verdict {
        let Some(position) = self.members.iter().position(|member| &member.id == id) else {
            // Removed while it connected: its connection closes with it.
            return Verdict::hold(Held::SameEngine);
        };
        let member = &self.members[position];
        if member.standing == Standing::Paired
            && member
                .claim
                .as_ref()
                .is_none_or(|c| c.engine_id != answered)
        {
            // The engine the link named is the only one a paired machine holds, and it is never
            // changed by what an address says before the proof: another engine at the address
            // (it was handed to one) fails the proof, is told "not the paired engine" and is
            // dialled again by the timer. Nothing is recorded and nothing is displaced.
            return Verdict {
                admission: Admission::Admit,
                displaced: Vec::new(),
            };
        }
        if let Some(claim) = member.saved.as_ref().and(member.claim.as_ref())
            && claim.engine_id != answered
        {
            return Verdict::hold(Held::Changed {
                recorded: claim.engine_id.clone(),
                answered: answered.to_owned(),
            });
        }
        let order = match &member.claim {
            Some(claim) if claim.engine_id == answered => claim.order,
            _ => self.take_order(),
        };
        let mine = (self.members[position].standing, Reverse(order));
        let clashing: Vec<&Member> = self
            .members
            .iter()
            .filter(|other| &other.id != id)
            .filter(|other| {
                other
                    .claim
                    .as_ref()
                    .is_some_and(|c| c.engine_id == answered)
            })
            .collect();
        let outranked = clashing.iter().any(|other| other.rank() > Some(mine));
        if outranked {
            return Verdict::hold(Held::SameEngine);
        }
        let displaced = clashing.iter().map(|other| other.id.clone()).collect();
        let recorded = self.members[position].record(answered, order).is_some();
        if !recorded && self.members[position].saved.is_some() {
            self.persist();
        }
        Verdict {
            admission: Admission::Admit,
            displaced,
        }
    }

    /// The person confirms that `id` is now the machine that answered `answered`: it is recorded
    /// as the engine of this machine, and the one it held is forgotten. Returns that one.
    pub fn confirm(&mut self, id: &MachineId, answered: &str) -> Option<String> {
        let order = self.take_order();
        let member = self.members.iter_mut().find(|member| &member.id == id)?;
        // A paired engine is the one its link named; another that answers fails the proof, and the
        // person pairs again.
        if member.standing == Standing::Paired {
            return None;
        }
        let old = member.record(answered, order);
        self.persist();
        old.map(|claim| claim.engine_id)
    }

    /// Writes the machines, and says whether they are written.
    fn persist(&self) -> bool {
        if !self.intact {
            // The file held something this version could not read at all; the machines of this
            // session are not written over it.
            soyeht_platform::log::event("desktop.machines_not_saved", &[]);
            return false;
        }
        let saved: Vec<Saved> = self.saved().cloned().collect();
        if let Err(error) = Saved::store(&self.directory, &saved, &self.foreign) {
            soyeht_platform::log::failure("desktop.machines_unsaved", &error);
            return false;
        }
        true
    }
}

impl Verdict {
    fn hold(held: Held) -> Self {
        Self {
            admission: Admission::Hold(held),
            displaced: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests;
