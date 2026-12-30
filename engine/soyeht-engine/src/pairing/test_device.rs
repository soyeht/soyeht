//! The device of the pairing tests: it begins, proves its key and shows its code.

use super::code_tests::{Rig, begin, key};
use super::*;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

/// A device that has begun a pairing with `window` and proved it, as the answer to `pair.prove`.
pub(super) struct Device {
    pub(super) connection: String,
    pub(super) request: String,
    pub(super) proved: Value,
    pub(super) prove_params: Value,
}

/// The parameters of `pair.prove` for the answer `begun` to a `pair.begin` on `window`.
pub(super) fn prove_params(window: &str, seed: u8, name: &str, begun: &Value) -> Value {
    let device_key = key(seed);
    let derived =
        Sha256::digest([window.as_bytes(), device_key.verifying_key().as_bytes()].concat());
    let mut mac = Hmac::<Sha256>::new_from_slice(&derived).unwrap();
    mac.update(
        &STANDARD
            .decode(begun["challenge"].as_str().unwrap())
            .unwrap(),
    );
    mac.update(name.as_bytes());
    json!({"requestId":begun["requestId"],
        "proof":STANDARD.encode(mac.finalize().into_bytes()),
        "idempotencyKey":Uuid::new_v4().to_string()})
}

pub(super) fn pair_with(rig: &mut Rig, window: &str, seed: u8, name: &str) -> Device {
    let phone = rig.connect(false, false);
    let begun = begin(rig, &phone, window, name, seed).unwrap();
    prove(rig, phone, window, name, seed, &begun)
}

/// The device of `phone` once it has proved what `pair.begin` answered.
pub(super) fn prove(
    rig: &mut Rig,
    phone: String,
    window: &str,
    name: &str,
    seed: u8,
    begun: &Value,
) -> Device {
    let prove_params = prove_params(window, seed, name, begun);
    let proved = rig
        .call(&phone, "pair.prove", prove_params.clone())
        .unwrap();
    Device {
        connection: phone,
        request: begun["requestId"].as_str().unwrap().to_owned(),
        proved,
        prove_params,
    }
}

pub(super) fn code_of(device: &Device) -> String {
    device.proved["approvalCode"].as_str().unwrap().to_owned()
}
