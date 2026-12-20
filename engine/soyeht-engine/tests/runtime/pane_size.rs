//! The size rule of contract 28, part 6, through the running engine: a paired phone sizes a
//! terminal pane to itself, the pane's process feels it, and the pane goes back when the person
//! returns to the computer, when the phone lets go and when the phone is gone.

use super::{
    attack_pairing::{connected_device, pair_device},
    terminal_hooks_and_phone::{Phone, wait_for_terminal_text},
    *,
};

fn size_of(client: &mut Client, pane: &str) -> (u64, u64) {
    let view = client.pane(pane);
    (
        view["cols"].as_u64().unwrap(),
        view["rows"].as_u64().unwrap(),
    )
}

fn claim(phone: &mut Phone, pane: &str, (cols, rows): (u64, u64), key: &str) -> Value {
    phone.request(
        "pane.size.claim",
        json!({"paneId":pane,"cols":cols,"rows":rows,"idempotencyKey":key}),
    )
}

fn type_on_phone(phone: &mut Phone, pane: &str, text: &str, key: &str) {
    let typed = phone.request(
        "pane.input",
        json!({"paneId":pane,"bytes":STANDARD.encode(text),"idempotencyKey":key}),
    );
    assert!(typed.get("error").is_none(), "{typed}");
}

#[cfg(unix)]
#[test]
fn a_phone_sizes_a_pane_to_itself_and_the_pane_goes_back_when_it_lets_go_or_is_gone() {
    let rig = Rig::new();
    let paired = pair_device(&rig, 17);
    let mut local = rig.client();
    let (_, pane) = local.create(&rig);
    let own = size_of(&mut local, &pane);
    let mut phone = connected_device(&paired);

    let claimed = claim(&mut phone, &pane, (61, 17), "claim-1");
    assert_eq!(claimed["result"]["cols"], 61, "{claimed}");
    assert_eq!(claimed["result"]["sizedBy"]["deviceId"], paired.device);
    assert_eq!(claimed["result"]["sizedBy"]["name"], "Test phone");
    // The computer is told who holds the size and what the pane goes back to.
    let view = local.pane(&pane);
    assert_eq!(
        (view["cols"].as_u64(), view["rows"].as_u64()),
        (Some(61), Some(17))
    );
    assert_eq!(view["sizedBy"]["deviceId"], paired.device);
    assert_eq!(
        (
            view["sizedBy"]["cols"].as_u64(),
            view["sizedBy"]["rows"].as_u64()
        ),
        (Some(own.0), Some(own.1))
    );
    // The process behind the pane draws for the phone's screen.
    type_on_phone(&mut phone, &pane, "stty size\n", "phone-size-1");
    wait_for_terminal_text(&mut local, &pane, "17 61");

    // A resize from the computer while the phone holds the size is the size to go back to.
    let resized = local.call(
        "pane.resize",
        json!({"paneId":pane,"cols":90,"rows":30,"idempotencyKey":"mac-resize"}),
    );
    assert_eq!(resized["cols"], 61, "{resized}");
    let view = local.pane(&pane);
    assert_eq!(view["sizedBy"]["cols"], 90);
    assert_eq!(size_of(&mut local, &pane), (61, 17));

    // The phone is gone: the pane is the computer's again, at the size the computer asked for.
    drop(phone);
    wait_until("the pane went back when the phone disconnected", || {
        local.pane(&pane)["sizedBy"].is_null()
    });
    assert_eq!(size_of(&mut local, &pane), (90, 30));

    // Letting go gives it back at once.
    let mut phone = connected_device(&paired);
    claim(&mut phone, &pane, (48, 20), "claim-2");
    let released = phone.request(
        "pane.size.release",
        json!({"paneId":pane,"idempotencyKey":"release-1"}),
    );
    assert_eq!(released["result"]["cols"], 90, "{released}");
    assert!(local.pane(&pane)["sizedBy"].is_null());

    // The person typing on the computer takes it back too.
    claim(&mut phone, &pane, (48, 20), "claim-3");
    assert_eq!(size_of(&mut local, &pane), (48, 20));
    let typed = local.call(
        "pane.input",
        json!({"paneId":pane,"bytes":STANDARD.encode("stty size\n"),"idempotencyKey":"mac-types"}),
    );
    assert!(typed["acceptedBytes"].as_u64().unwrap() > 0, "{typed}");
    assert!(local.pane(&pane)["sizedBy"].is_null());
    assert_eq!(size_of(&mut local, &pane), (90, 30));
    wait_for_terminal_text(&mut local, &pane, "30 90");
}
