//! Why the route to a paired machine ended (contract 22, section 5): the table of what the person
//! sees, from how the connection ended. The cases are `contracts/vectors/paired-route.json`.

use super::route_end::Reason;
use crate::{
    Error,
    device::{Credential, PairingFailure},
};
use soyeht_protocol::ErrorKind;
use std::net::{IpAddr, SocketAddr, UdpSocket};

/// The reason a connection that was made, or tried, ended with `error`.
pub(crate) fn reason(error: &Error) -> Reason {
    match error {
        // The engine did not prove it holds the key the pairing named, or sent no proof.
        Error::Pairing(PairingFailure::NotYourMac | PairingFailure::EngineTooOld) => {
            Reason::NotPairedEngine
        }
        // The saved access cannot check the engine: nothing is tried again until the person pairs.
        Error::Pairing(PairingFailure::PairAgain) => Reason::Revoked,
        Error::Remote(refusal) => match refusal.data.kind {
            ErrorKind::Unauthorized => Reason::Revoked,
            // Another engine answered at the address: the paired one may be back, so the timer
            // dials again and only the paired engine's own refusal stops the route.
            ErrorKind::EngineIdentityChanged => Reason::NotPairedEngine,
            ErrorKind::ProtocolVersionUnsupported => Reason::Version,
            _ => Reason::Ended,
        },
        Error::Protocol(soyeht_protocol::Error::UnsupportedProtocolVersion) => Reason::Version,
        _ => Reason::Ended,
    }
}

/// The reason no connection could be made to the engine `credential` names.
pub(crate) fn dial_failed(credential: &Credential) -> Reason {
    // A saved access that names no address cannot be dialled until the person pairs again.
    match credential.socket_address() {
        Ok(peer) => reason_of_dial(peer.ip(), source_of(peer)),
        Err(error) => reason(&error),
    }
}

/// This computer has no tailnet address when the engine is on the tailnet and the way to it does not
/// start from one (`source`, none when the system has no way at all).
fn reason_of_dial(engine: IpAddr, source: Option<IpAddr>) -> Reason {
    if on_tailnet(engine) && !source.is_some_and(on_tailnet) {
        Reason::NoTailnet
    } else {
        Reason::Unreachable
    }
}

/// Whether `address` is one Tailscale hands out: `100.64.0.0/10`, or `fd7a:115c:a1e0::/48`.
fn on_tailnet(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            let [first, second, ..] = address.octets();
            first == 100 && second & 0xC0 == 0x40
        }
        IpAddr::V6(address) => address.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// The address of this computer the way to `peer` starts from, none when the system has no way.
/// A datagram socket that is connected sends nothing; it only asks the system.
fn source_of(peer: SocketAddr) -> Option<IpAddr> {
    let any = if peer.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let Ok(socket) = UdpSocket::bind(any) else {
        return None;
    };
    if socket.connect(peer).is_err() {
        return None;
    }
    let Ok(local) = socket.local_addr() else {
        return None;
    };
    Some(local.ip())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cases, strings, vector};
    use soyeht_protocol::{ErrorData, RpcError, error_code};

    fn refused(kind: ErrorKind) -> Error {
        Error::Remote(RpcError {
            code: error_code(&kind),
            message: "no".into(),
            data: ErrorData {
                kind,
                detail: None,
                retry_after_sec: None,
                move_reason: None,
                side: None,
            },
        })
    }

    /// The error that ends a connection the way `cause` of the vector says.
    fn ending(cause: &str) -> Error {
        match cause {
            "connection_lost" => Error::Disconnected,
            "engine_not_proved" => Error::Pairing(PairingFailure::NotYourMac),
            "engine_sent_no_proof" => Error::Pairing(PairingFailure::EngineTooOld),
            "saved_access_cannot_check" => Error::Pairing(PairingFailure::PairAgain),
            "unauthorized" => refused(ErrorKind::Unauthorized),
            "engine_identity_changed" => refused(ErrorKind::EngineIdentityChanged),
            "protocol_version_unsupported" => refused(ErrorKind::ProtocolVersionUnsupported),
            "protocol_version_greeted" => {
                Error::Protocol(soyeht_protocol::Error::UnsupportedProtocolVersion)
            }
            other => panic!("a cause the vector has and this test does not: {other}"),
        }
    }

    #[test]
    fn every_end_of_a_paired_route_has_the_reason_of_the_vector() {
        for case in cases("paired-route", "ends") {
            let cause = case["cause"].as_str().unwrap();
            assert_eq!(reason(&ending(cause)).name(), case["reason"], "{cause}");
        }
    }

    #[test]
    fn a_dial_that_failed_says_no_tailnet_only_when_this_computer_has_none() {
        for case in cases("paired-route", "dials") {
            let engine: IpAddr = case["engine"].as_str().unwrap().parse().unwrap();
            let source = case["source"].as_str().map(|text| text.parse().unwrap());
            assert_eq!(
                reason_of_dial(engine, source).name(),
                case["reason"],
                "{case}"
            );
        }
        // The loopback of a test engine is no tailnet engine, so there is no tailnet to miss.
        let local: SocketAddr = "127.0.0.1:9".parse().unwrap();
        assert_eq!(
            reason_of_dial(local.ip(), source_of(local)),
            Reason::Unreachable
        );
    }

    #[test]
    fn the_states_of_a_paired_route_and_the_ones_a_timer_dials_again_are_the_vectors() {
        let file = vector("paired-route");
        let all = [Reason::NoTailnet, Reason::NotPairedEngine, Reason::Revoked];
        let names: Vec<String> = all.iter().map(|reason| reason.name()).collect();
        assert_eq!(names, strings(&file["states"]));
        let every: Vec<Reason> = all
            .iter()
            .chain([Reason::Unreachable, Reason::Ended, Reason::Version].iter())
            .copied()
            .collect();
        let retried = super::super::route_end::retried_names(&every);
        let wanted = super::super::route_end::sorted(strings(&file["retried"]));
        assert_eq!(retried, wanted);
    }

    #[test]
    fn a_saved_access_that_names_no_address_is_revoked_not_unreachable() {
        let credential = |address: &str| {
            Credential::from_json(
                &serde_json::json!({"engine_id": "e", "device_id": "d", "address": address,
                    "token": "t", "key": "k", "engine_key": "k"})
                .to_string(),
            )
            .unwrap()
        };
        assert_eq!(dial_failed(&credential("not an address")), Reason::Revoked);
        assert_eq!(dial_failed(&credential("127.0.0.1:9")), Reason::Unreachable);
    }
}
