//! What each scripted engine does with each method: the states of section 8.2.

use super::script::{Engine, State, locked, remote};
use crate::{Error, Result, r#move::End};
use serde_json::{Value, json};
use soyeht_protocol::{ErrorKind, MoveState, Request};
use std::sync::atomic::Ordering;

impl Engine {
    pub(super) fn dispatch(&self, request: &Request) -> Result<Value> {
        match (request, self.end) {
            (Request::MoveCheck(_), End::Source) => Ok(self.check()),
            (Request::MoveTargetCheck(_), End::Target) => Ok(self.check()),
            (Request::MovePrepare(_), End::Source) => Ok(self.prepare()),
            (Request::MoveReceive(params), End::Target) => {
                let mut held = locked(&self.state);
                if held.state.is_none() {
                    held.manifest = Some(params.manifest.clone());
                    self.push(&mut held, MoveState::Receiving, json!({}));
                } else if !matches!(held.state, Some(MoveState::Receiving | MoveState::Received)) {
                    return Err(remote(ErrorKind::InvalidParams, None, self.end));
                }
                let missing = self.lacking(&mut held);
                Ok(json!({"state": held.state, "missing": missing}))
            }
            (Request::MoveMaterialize(_), End::Target) => Ok(self.materialize()),
            (Request::MoveCommit(_), End::Source) => Ok(self.commit()),
            (Request::MovePush(_), End::Source) => match self.config["pushFails"].as_bool() {
                Some(true) => Err(remote(
                    ErrorKind::MoveRefused,
                    Some("push_failed"),
                    self.end,
                )),
                _ => Ok(json!({"branch": "feat/x", "head": "abc"})),
            },
            (Request::MoveStart(params), End::Target) => self.start(&params.commit_seq),
            (Request::MoveCancel(params), _) => self.cancel(
                params.target_cancelled == Some(true),
                params.force == Some(true),
            ),
            (Request::MoveStatus(_), _) => self.status(),
            _ => Err(remote(ErrorKind::InvalidParams, None, self.end)),
        }
    }

    /// What a source that can move answers.
    fn ready_source(&self) -> Value {
        json!({
            "movable": true, "refusals": [], "warnings": [],
            "summary": {
                "branch": "feat/x", "head": "abc", "repoKey": "host/a/b", "origin": "https://host/a/b",
                "changedFiles": 1, "newFiles": 0, "estimatedBytes": "64", "harness": "claude",
                "leftBehind": {"ignored": 0, "large": {"names": [], "count": 0}, "secret": {"names": [], "count": 0}},
                "turnRunning": false, "nativeLikely": true,
            },
        })
    }

    fn check(&self) -> Value {
        match self.config["refuse"].as_str() {
            // A turn that runs is refused with the facts the sheet shows (it offers to stop it).
            Some("turn_running") if self.end == End::Source => {
                let mut answer = self.ready_source();
                answer["movable"] = json!(false);
                answer["refusals"] = json!([{"reason": "turn_running"}]);
                answer["summary"]["turnRunning"] = json!(true);
                answer
            }
            Some(reason) if self.end == End::Source => {
                json!({"movable": false, "refusals": [{"reason": reason}], "warnings": []})
            }
            Some(reason) => {
                let mut answer = json!({"ready": false, "refusals": [{"reason": reason}], "workspaces": [], "otherOrigins": []});
                answer["cloneable"] = self.config["cloneable"].clone();
                answer
            }
            None if self.end == End::Source => self.ready_source(),
            None => json!({"ready": true, "refusals": [], "workspaces": [], "otherOrigins": []}),
        }
    }

    fn prepare(&self) -> Value {
        let mut held = locked(&self.state);
        if held.state.is_none() {
            if let Some(reason) = self.config["releaseAtPrepare"].as_str() {
                held.reason = Some(reason.to_owned());
                self.push(&mut held, MoveState::Released, json!({"reason": reason}));
            } else {
                held.manifest = Some(super::script::manifest(&self.world.scenario));
                self.push(&mut held, MoveState::Preparing, json!({}));
                if self.config["stayPreparing"].as_bool() == Some(true) {
                    return json!({"moveId": self.world.scenario["moveId"], "state": "preparing"});
                }
                let manifest = held.manifest.clone();
                self.push(
                    &mut held,
                    MoveState::Prepared,
                    json!({"manifest": manifest}),
                );
            }
        }
        json!({"moveId": self.world.scenario["moveId"], "state": "preparing"})
    }

    fn materialize(&self) -> Value {
        let mut held = locked(&self.state);
        if held.state == Some(MoveState::Received) {
            self.push(&mut held, MoveState::Materializing, json!({}));
            if self.config["stayMaterializing"].as_bool() == Some(true) {
                return json!({"state": "materializing"});
            }
            if let Some(reason) = self.config["cancelOnMaterialize"].as_str() {
                held.reason = Some(reason.to_owned());
                self.push(&mut held, MoveState::Cancelled, json!({"reason": reason}));
            } else {
                self.arrive(&mut held);
            }
        }
        json!({"state": "materializing"})
    }

    fn arrive(&self, held: &mut State) {
        let arrival = &self.world.scenario["arrival"];
        self.push(
            held,
            MoveState::Arrived,
            json!({"paneId": arrival["paneId"], "workspaceId": "ws-arrival", "branch": arrival["branch"], "warnings": []}),
        );
    }

    /// The session runs here.
    fn run(&self, held: &mut State) {
        let continuation = self.config["continuation"].as_str().unwrap_or("native");
        let reason = self.config["reason"].as_str();
        self.push(
            held,
            MoveState::Started,
            json!({"continuation": continuation, "reason": reason}),
        );
    }

    fn commit(&self) -> Value {
        let mut held = locked(&self.state);
        if held.state == Some(MoveState::Prepared) {
            self.push(&mut held, MoveState::Committing, json!({}));
            if self.config["changedAtCommit"].as_bool() == Some(true) {
                held.reason = Some("changed_since_prepare".to_owned());
                self.push(
                    &mut held,
                    MoveState::Prepared,
                    json!({"reason": "changed_since_prepare"}),
                );
            } else if self.config["commitFails"].as_bool() == Some(true) {
                held.reason = Some("commit_failed".to_owned());
                self.push(
                    &mut held,
                    MoveState::Prepared,
                    json!({"reason": "commit_failed"}),
                );
            } else {
                let seq = self.world.scenario["commitSeq"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                held.commit_seq = Some(seq.clone());
                held.committed_at = self.world.clock.load(Ordering::SeqCst);
                self.push(&mut held, MoveState::Committed, json!({"commitSeq": seq}));
            }
        }
        json!({"state": "committing"})
    }

    fn start(&self, commit_seq: &str) -> Result<Value> {
        if *locked(&self.world.source_state) != Some(MoveState::Committed) {
            *locked(&self.world.started_early) = true;
        }
        let mut held = locked(&self.state);
        if commit_seq != self.world.scenario["commitSeq"].as_str().unwrap() {
            return Err(remote(ErrorKind::InvalidParams, None, self.end));
        }
        if held.state == Some(MoveState::Arrived) {
            self.push(&mut held, MoveState::Starting, json!({}));
            self.run(&mut held);
        }
        Ok(json!({"state": "starting"}))
    }

    fn cancel(&self, target_cancelled: bool, force: bool) -> Result<Value> {
        let mut held = locked(&self.state);
        match (self.end, held.state.clone()) {
            (_, None) => return Err(remote(ErrorKind::NotFound, None, self.end)),
            (End::Target, Some(MoveState::Started)) => {}
            (End::Target, Some(_)) => self.push(&mut held, MoveState::Cancelled, json!({})),
            (End::Source, Some(MoveState::Committed)) => {
                if force {
                    self.force(&mut held)?;
                } else if target_cancelled {
                    self.push(&mut held, MoveState::Released, json!({}));
                } else {
                    return Err(remote(
                        ErrorKind::MoveRefused,
                        Some("already_moved"),
                        self.end,
                    ));
                }
            }
            (End::Source, Some(_)) => self.push(&mut held, MoveState::Released, json!({})),
        }
        Ok(json!({"state": held.state}))
    }

    /// The source's own judgement of a forced release: its lease, on its own clock.
    fn force(&self, held: &mut State) -> Result<()> {
        let lease = self.world.scenario["leaseMs"].as_u64().unwrap();
        let now = self.world.clock.load(Ordering::SeqCst);
        if now.saturating_sub(held.committed_at) < lease {
            return Err(remote(
                ErrorKind::MoveRefused,
                Some("lease_running"),
                self.end,
            ));
        }
        held.reason = Some("forced".to_owned());
        self.push(held, MoveState::Released, json!({"reason": "forced"}));
        Ok(())
    }

    fn status(&self) -> Result<Value> {
        let mut held = locked(&self.state);
        // Another client released the source between the commit and the carrier's look.
        if self.config["releasedBeforeGuard"].as_bool() == Some(true)
            && held.state == Some(MoveState::Committed)
            && !held.flipped
        {
            held.flipped = true;
            self.push(&mut held, MoveState::Released, json!({}));
        }
        // A target that regresses from `starting` back to `arrived` on the second status read.
        if self.config["regressOnStatus"].as_bool() == Some(true)
            && held.state == Some(MoveState::Starting)
        {
            if !held.flipped {
                held.flipped = true;
            } else {
                held.state = Some(MoveState::Arrived);
            }
        }
        // An in-flight step finishes on the second status read, after `open` saw it in flight.
        if self.config["finishOnStatus"].as_bool() == Some(true) {
            if !held.flipped {
                held.flipped = true;
            } else {
                match held.state {
                    Some(MoveState::Preparing) => {
                        let manifest = held.manifest.clone();
                        self.push(
                            &mut held,
                            MoveState::Prepared,
                            json!({"manifest": manifest}),
                        );
                    }
                    Some(MoveState::Materializing) => self.arrive(&mut held),
                    Some(MoveState::Starting) => self.run(&mut held),
                    _ => {}
                }
            }
        }
        if held.state.is_none() {
            return Err(Error::Remote(super::script::not_found(self.end)));
        }
        Ok(json!({"moves": [self.info(&held)]}))
    }
}
