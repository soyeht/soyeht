use super::*;

/// What one phone sends to begin: the same on every connection.
fn begin_again(rig: &mut Rig, address: &str, window: &str, seed: u8) -> (String, Answer) {
    let phone = tailnet_peer(rig, address);
    let params = json!({"code": window, "deviceName": "Test phone",
        "devicePublicKey": STANDARD.encode(key(seed).verifying_key().to_bytes()),
        "idempotencyKey": format!("replay-{seed}")});
    let answer = rig.call(&phone, "pair.begin", params);
    (phone, answer)
}

/// A phone that was approved and lost its connection before it read `pair.result`: the app's
/// connection, the window, and the token and id the phone never received.
async fn approved_and_gone(seed: u8) -> (Rig, String, String, (String, String)) {
    let (mut rig, app, window) = rig_with_window();
    let (phone, begun) = begin_again(&mut rig, &phone_address().to_string(), &window, seed);
    let device = prove(
        &mut rig,
        phone,
        &window,
        "Test phone",
        seed,
        &begun.unwrap(),
    );
    let given = approved(&mut rig, &app, &device).await;
    rig.core.disconnect(&device.connection).unwrap();
    (rig, app, window, given)
}

#[tokio::test]
async fn an_approved_phone_that_lost_its_connection_comes_back_for_its_token() {
    let (mut rig, _app, window, (token, id)) = approved_and_gone(51).await;
    let (phone, begun) = begin_again(&mut rig, &phone_address().to_string(), &window, 51);
    let back = prove(&mut rig, phone, &window, "Test phone", 51, &begun.unwrap());
    assert!(back.proved.get("approvalCode").is_none());
    let result = pair_result(&mut rig, &back.connection).await;
    assert_eq!(result["deviceId"], id);
    assert_eq!(result["deviceToken"], token);
}

#[tokio::test]
async fn an_approved_phone_that_was_revoked_does_not_come_back() {
    let (mut rig, app, window, (_, id)) = approved_and_gone(52).await;
    rig.call(&app, "device.revoke", json!({"deviceId": id}))
        .unwrap();
    let (_, answer) = begin_again(&mut rig, &phone_address().to_string(), &window, 52);
    refused_with(&answer, Refusal::RevokedNode);
}

#[tokio::test]
async fn nobody_else_comes_back_for_the_token_of_an_approved_phone() {
    let (mut rig, app, window, _) = approved_and_gone(53).await;
    rig.peers.set_node(ip(OTHER_ADDRESS), Some(OTHER_NODE));
    let (_, answer) = begin_again(&mut rig, OTHER_ADDRESS, &window, 53);
    refused_with(&answer, Refusal::NodeChanged);

    // A second device, paired elsewhere, is seen on the phone's node: any doubt refuses.
    let second = rig.open_window(&app);
    let (other, begun) = begin_again(&mut rig, OTHER_ADDRESS, &second, 54);
    let device = prove(&mut rig, other, &second, "Test phone", 54, &begun.unwrap());
    let (token, _) = approved(&mut rig, &app, &device).await;
    let moved = tailnet_peer(&mut rig, &phone_address().to_string());
    device_hello(&mut rig, &moved, 54, &token).unwrap();
    let (_, answer) = begin_again(&mut rig, &phone_address().to_string(), &window, 53);
    refused_with(&answer, Refusal::DeviceNode);
}
