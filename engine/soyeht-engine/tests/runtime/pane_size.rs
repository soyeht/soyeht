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

/// The size the program in `pane` says its terminal has, once it shows as `expected`.
fn ask_the_program(client: &mut Client, pane: &str, expected: &str) {
    client.call(
        "pane.input",
        json!({"paneId":pane,"bytes":STANDARD.encode("stty size\n"),
            "idempotencyKey":Uuid::new_v4().to_string()}),
    );
    wait_for_terminal_text(client, pane, expected);
}

#[test]
fn a_pane_starts_at_the_size_asked_for_and_never_at_one_no_pane_has() {
    let rig = Rig::new();
    let mut client = rig.client();
    let (workspace, _) = client.create(&rig);
    let mut create = |cols: u64, rows: u64| {
        client.request(
            "pane.create",
            json!({"workspaceId":workspace,"mode":"terminal","cols":cols,"rows":rows,
                "idempotencyKey":Uuid::new_v4().to_string()}),
        )
    };
    let most = soyeht_protocol::limits::PANE_MAX_CELLS as u64;
    for (cols, rows) in [(0, 24), (80, 0), (most + 1, 24), (80, u64::from(u32::MAX))] {
        let refused = create(cols, rows);
        assert_eq!(
            refused["error"]["data"]["kind"], "invalid_params",
            "{cols} by {rows}: {refused}"
        );
    }
    let created = create(57, 19);
    let pane = created["result"]["paneId"].as_str().unwrap().to_owned();
    assert_eq!(size_of(&mut client, &pane), (57, 19));
    ask_the_program(&mut client, &pane, "19 57");
}

/// The history of a pane keeps its sizes when the engine starts again (ADR 0224).
#[test]
fn a_replay_after_the_engine_starts_again_says_the_sizes_of_the_history() {
    let mut rig = Rig::new();
    let mut client = rig.client();
    let (_, pane) = client.create(&rig);
    let (cols, rows) = size_of(&mut client, &pane);
    ask_the_program(&mut client, &pane, &format!("{rows} {cols}"));
    client.call(
        "pane.resize",
        json!({"paneId":pane,"cols":56,"rows":20,"idempotencyKey":"narrower"}),
    );
    ask_the_program(&mut client, &pane, "20 56");
    let sizes = |client: &mut Client| {
        let (_, frames) = client.tail(&pane);
        let start = frames.iter().find_map(|frame| match frame {
            Frame::Json(bytes) => serde_json::from_slice::<Value>(bytes)
                .ok()
                .filter(|value| value["method"] == "stream.replay_start"),
            _ => None,
        });
        start.unwrap()["params"]["sizes"].clone()
    };
    // The program answers when its terminal has the size, which is before the engine has noted it.
    wait_until("the engine noted the second size", || {
        sizes(&mut client)
            .as_array()
            .is_some_and(|sizes| sizes.len() == 2)
    });
    let before = sizes(&mut client);
    assert_eq!(before[0], json!({"fromOffset":"0","cols":cols,"rows":rows}));
    assert_eq!(
        (&before[1]["cols"], &before[1]["rows"]),
        (&json!(56), &json!(20))
    );
    drop(client);
    rig.kill_engine();
    rig.start();
    assert_eq!(sizes(&mut rig.client()), before);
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
