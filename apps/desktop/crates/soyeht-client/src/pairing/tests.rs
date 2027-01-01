use super::*;
use crate::testing::{cases, text};
use serde_json::json;
use soyeht_protocol::{ErrorData, EventName, RpcError};

const FINGERPRINT: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
const COMPARISON: &str = "E3B0 C442 98FC 1C14";

fn offer(expires_at: f64) -> Offer {
    Offer {
        matrix: Matrix::encode("SOYEHT-PAIR 1 engineId=x"),
        link: "soyeht-next://pair?engineId=x".to_owned(),
        expires_at,
        problem: None,
        tailnet: None,
    }
}

fn refusal(kind: ErrorKind, message: &str) -> Refusal {
    Refusal::of(&Error::Remote(RpcError {
        code: -32000,
        message: message.to_owned(),
        data: ErrorData {
            kind,
            detail: None,
            retry_after_sec: None,
            move_reason: None,
            side: None,
        },
    }))
}

/// An engine that asks for the person's code, or one that does not.
fn adopted(code: bool) -> Pairing {
    let mut pairing = Pairing::default();
    let capabilities = if code {
        vec![json!("terminal"), json!("pairing-code")]
    } else {
        vec![json!("terminal")]
    };
    assert_eq!(pairing.adopt(&capabilities, Vec::new(), &[], true), None);
    pairing
}

/// A sheet that shows a window, with `ticket` as the attempt that opened it.
fn showing(pairing: &mut Pairing, expires_at: f64) {
    let Some(Command::Start { ticket }) = pairing.open(true) else {
        panic!("a connected sheet asks for a window");
    };
    pairing.apply(Event::Started {
        ticket,
        offer: offer(expires_at),
    });
}

fn requested(pairing: &mut Pairing, id: &str, fingerprint: &str) {
    let handled = pairing
        .notified(
            &EventName::DevicePairRequested,
            json!({"eventId": "9", "at": "now", "requestId": id,
                "deviceName": "Caio's phone", "fingerprint": fingerprint}),
        )
        .unwrap();
    assert!(handled);
}

fn device(id: &str) -> Device {
    Device {
        device_id: id.to_owned(),
        name: "Phone".to_owned(),
        fingerprint: FINGERPRINT.to_owned(),
        revoked: false,
        kind: None,
        added_at: None,
        node: None,
    }
}

/// A device the engine dated and named a node for.
fn added(id: &str, at: &str) -> Device {
    Device {
        added_at: Some(at.to_owned()),
        node: Some("phone-node".to_owned()),
        ..device(id)
    }
}

fn pane(id: &str) -> Pane {
    serde_json::from_value(
        json!({"paneId": id, "workspaceId": "w", "name": id, "cwd": "/",
        "mode": "terminal", "state": "idle", "source": "none", "confidence": 0.0, "phrase": "",
        "generation": 1, "cols": 80, "rows": 24, "record": false}),
    )
    .unwrap()
}

fn typed(command: Command) -> Option<String> {
    match command {
        Command::Decide { code, .. } => code.map(|code| code.0),
        other => panic!("not a decision: {other:?}"),
    }
}

#[test]
fn the_sheet_asks_for_a_window_and_shows_the_answer_of_its_own_attempt() {
    let mut pairing = adopted(true);
    assert!(!pairing.shown());
    let Some(Command::Start { ticket }) = pairing.open(true) else {
        panic!("a window is asked for");
    };
    assert_eq!(pairing.phase(), &Phase::Starting { ticket });
    // The answer of an attempt that is not this one changes nothing.
    pairing.apply(Event::Started {
        ticket: ticket + 7,
        offer: offer(100.0),
    });
    assert_eq!(pairing.phase(), &Phase::Starting { ticket });
    pairing.apply(Event::Started {
        ticket,
        offer: offer(100.0),
    });
    assert!(matches!(pairing.phase(), Phase::Showing(_)));
    // A sheet that was closed in the meantime stays closed when the answer comes.
    pairing.close();
    pairing.apply(Event::Started {
        ticket,
        offer: offer(100.0),
    });
    assert!(!pairing.shown());
}

#[test]
fn a_wrong_code_says_how_many_tries_are_left_and_the_right_one_is_sent_and_allows() {
    let mut pairing = adopted(true);
    showing(&mut pairing, 1000.0);
    requested(&mut pairing, "r1", FINGERPRINT);
    assert_eq!(
        pairing.requests()[0].comparison.as_deref(),
        Some(COMPARISON)
    );

    // Digits the phone shows, typed with the blank it groups them with.
    let command = pairing.decide("r1", true, "123 456").unwrap();
    assert_eq!(typed(command), Some("123456".to_owned()));
    assert!(pairing.requests()[0].deciding);
    // The answer is awaited: a second click sends nothing.
    assert_eq!(
        pairing.decide("r1", true, "123456"),
        Err(Rejected::Unavailable)
    );

    pairing.apply(Event::DecideFailed {
        request_id: "r1".to_owned(),
        refusal: refusal(
            ErrorKind::PairingCodeInvalid,
            "That code is not right. 2 tries left",
        ),
    });
    let request = &pairing.requests()[0];
    assert!(!request.deciding && !request.closed);
    assert_eq!(
        request.note.as_deref(),
        Some("That code is not right. 2 tries left")
    );

    let command = pairing.decide("r1", true, "654321").unwrap();
    assert_eq!(typed(command), Some("654321".to_owned()));
    assert_eq!(pairing.requests()[0].note, None);
    pairing.apply(Event::Decided {
        request_id: "r1".to_owned(),
        approved: true,
    });
    assert!(pairing.requests().is_empty());
    assert!(!pairing.shown(), "the sheet has done its work");
}

/// What the engine sends the window when it denies a request itself, at the third wrong code.
fn denied_by_the_engine(pairing: &mut Pairing, id: &str) {
    let handled = pairing
        .notified(
            &EventName::PairResult,
            json!({"requestId": id, "approved": false, "reason": "Denied on the computer"}),
        )
        .unwrap();
    assert!(handled);
}

fn refused_code(pairing: &mut Pairing, id: &str, message: &str) {
    pairing.apply(Event::DecideFailed {
        request_id: id.to_owned(),
        refusal: refusal(ErrorKind::PairingCodeInvalid, message),
    });
}

/// The app does not count the refusals: the engine's count spans reconnects and windows, and the
/// refusals of a missing code or of no code at all share the error kind. The request is closed by
/// the engine's own denial, whichever of that and the refused call's answer arrives first.
#[test]
fn the_request_closes_on_the_engines_denial_and_on_no_refusal_of_a_code() {
    for denial_first in [true, false] {
        let mut pairing = adopted(true);
        showing(&mut pairing, 1000.0);
        requested(&mut pairing, "r1", FINGERPRINT);
        // However many refusals come, none of them closes the request.
        for (code, message) in [
            ("111111", "That code is not right. 2 tries left"),
            (
                "222222",
                "No code is waiting for this request; pair again on the phone",
            ),
            ("333333", "Type the code your phone shows"),
            ("444444", "That code is not right. 1 tries left"),
            ("555555", "That code is not right. 1 tries left"),
        ] {
            pairing.decide("r1", true, code).unwrap();
            refused_code(&mut pairing, "r1", message);
            let request = &pairing.requests()[0];
            assert!(!request.closed && !request.deciding, "{message}");
            assert_eq!(request.note.as_deref(), Some(message));
        }
        pairing.decide("r1", true, "666666").unwrap();
        let last = "Too many wrong codes. The request was denied";
        if denial_first {
            denied_by_the_engine(&mut pairing, "r1");
            refused_code(&mut pairing, "r1", last);
        } else {
            refused_code(&mut pairing, "r1", last);
            denied_by_the_engine(&mut pairing, "r1");
        }
        let request = &pairing.requests()[0];
        assert!(request.closed && !request.deciding);
        // The engine's refusal text is what the card shows.
        assert_eq!(request.note.as_deref(), Some(last));
        assert_eq!(
            pairing.decide("r1", true, "777777"),
            Err(Rejected::Unavailable)
        );
        pairing.dismiss("r1");
        assert!(pairing.requests().is_empty());
    }
}

/// A window with two devices that ask to pair.
fn two_requests() -> Pairing {
    let mut pairing = adopted(true);
    showing(&mut pairing, 1000.0);
    requested(&mut pairing, "r1", FINGERPRINT);
    requested(&mut pairing, "r2", "other");
    pairing
}

/// A denial with no refusal of a code to go with it (a window of another request, or one this
/// sheet never saw) closes only the request it names, and shows the engine's reason.
#[test]
fn a_denial_closes_the_request_it_names_and_an_unknown_or_allowed_result_changes_nothing() {
    let mut pairing = two_requests();
    denied_by_the_engine(&mut pairing, "unknown");
    let allowed = json!({"requestId": "r1", "approved": true, "deviceId": "d1"});
    assert!(pairing.notified(&EventName::PairResult, allowed).unwrap());
    assert!(pairing.requests().iter().all(|request| !request.closed));
    denied_by_the_engine(&mut pairing, "r1");
    let [first, second] = pairing.requests() else {
        panic!("both requests are still listed");
    };
    assert!(first.closed && !second.closed);
    assert_eq!(first.note.as_deref(), Some("Denied on the computer"));
}

#[test]
fn a_text_that_is_not_six_digits_is_refused_here_without_a_call() {
    let mut pairing = adopted(true);
    showing(&mut pairing, 1000.0);
    requested(&mut pairing, "r1", FINGERPRINT);
    for input in ["", "12345", "1234567", "12345a", "123-456", "123\t456"] {
        assert_eq!(
            pairing.decide("r1", true, input),
            Err(Rejected::MalformedCode),
            "{input:?}"
        );
        let request = &pairing.requests()[0];
        assert!(!request.deciding, "nothing is awaited for {input:?}");
        assert_eq!(request.note.as_deref(), Some(copy::MALFORMED_CODE));
    }
}

#[test]
fn the_shared_vector_decides_what_is_a_code() {
    let cases = cases("pairing-approval", "cases");
    assert!(cases.len() >= 10);
    for case in cases {
        let mut pairing = adopted(true);
        requested(&mut pairing, "r1", FINGERPRINT);
        let decision = pairing.decide("r1", true, text(&case["input"]));
        match case["digits"].as_str() {
            Some(digits) => assert_eq!(
                typed(decision.unwrap()),
                Some(digits.to_owned()),
                "{}",
                case["name"]
            ),
            None => assert_eq!(decision, Err(Rejected::MalformedCode), "{}", case["name"]),
        }
    }
}

#[test]
fn the_comparison_code_is_the_shared_vectors() {
    for case in cases("pairing-comparison", "cases") {
        let mut pairing = Pairing::default();
        requested(&mut pairing, "r1", text(&case["fingerprint"]));
        assert_eq!(
            pairing.requests()[0].comparison.as_deref(),
            case["code"].as_str(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn no_code_is_sent_to_an_engine_that_does_not_ask_for_one_nor_with_a_denial() {
    let mut mac = adopted(false);
    requested(&mut mac, "r1", FINGERPRINT);
    // Whatever is in the field, an engine with no `pairing-code` is sent none, and a text that is
    // not a code does not stop the person from allowing.
    assert_eq!(typed(mac.decide("r1", true, "123456").unwrap()), None);

    let mut linux = adopted(true);
    requested(&mut linux, "r1", FINGERPRINT);
    assert_eq!(typed(linux.decide("r1", false, "123456").unwrap()), None);
    // A denial needs no code at all.
    let mut other = adopted(true);
    requested(&mut other, "r1", FINGERPRINT);
    assert!(other.decide("r1", false, "").is_ok());
}

#[test]
fn a_request_with_no_comparison_code_can_only_be_denied() {
    let mut pairing = adopted(true);
    requested(&mut pairing, "r1", "e3b0");
    assert_eq!(pairing.requests()[0].comparison, None);
    assert_eq!(
        pairing.decide("r1", true, "123456"),
        Err(Rejected::NoComparison)
    );
    assert!(pairing.decide("r1", false, "").is_ok());
}

#[test]
fn a_request_the_engine_no_longer_holds_is_over() {
    for (kind, expected_note) in [
        (ErrorKind::TransitionRefused, copy::REQUEST_GONE),
        (ErrorKind::NotFound, copy::REQUEST_GONE),
        (ErrorKind::Unauthorized, copy::REQUEST_GONE),
        (ErrorKind::ForbiddenRole, "gone"),
    ] {
        let mut pairing = adopted(true);
        requested(&mut pairing, "r1", FINGERPRINT);
        pairing.decide("r1", true, "123456").unwrap();
        pairing.apply(Event::DecideFailed {
            request_id: "r1".to_owned(),
            refusal: refusal(kind, "gone"),
        });
        let request = &pairing.requests()[0];
        assert!(request.closed && !request.deciding);
        assert_eq!(request.note.as_deref(), Some(expected_note));
        assert_eq!(pairing.decide("r1", false, ""), Err(Rejected::Unavailable));
        pairing.dismiss("r1");
        assert!(pairing.requests().is_empty());
    }
    // A request still waiting is not dismissed by accident.
    let mut pairing = adopted(true);
    requested(&mut pairing, "r1", FINGERPRINT);
    pairing.dismiss("r1");
    assert_eq!(pairing.requests().len(), 1);
}

#[test]
fn the_window_runs_out_and_the_time_left_counts_down() {
    let mut pairing = adopted(true);
    showing(&mut pairing, 100.0);
    assert_eq!(pairing.remaining(40.0), Some(60));
    assert_eq!(pairing.remaining(99.2), Some(1));
    assert!(!pairing.tick(99.9));
    assert!(pairing.tick(100.0));
    assert_eq!(pairing.phase(), &Phase::Expired);
    assert_eq!(pairing.remaining(100.0), None);
    assert!(!pairing.tick(101.0), "it does not change twice");
    // Asking again opens a new window.
    assert!(matches!(pairing.open(true), Some(Command::Start { .. })));
}

#[test]
fn losing_the_connection_loses_the_window_and_the_next_connection_starts_again() {
    let mut pairing = adopted(true);
    showing(&mut pairing, 1000.0);
    requested(&mut pairing, "r1", FINGERPRINT);
    let Phase::Showing(_) = pairing.phase() else {
        panic!("shown")
    };
    pairing.connection_lost();
    assert_eq!(pairing.phase(), &Phase::Interrupted);
    assert!(
        pairing.requests().is_empty(),
        "the window took them with it"
    );
    assert_eq!(pairing.decide("r1", false, ""), Err(Rejected::Unavailable));

    // The snapshot of the new connection: the sheet asks for a window again, with a new ticket.
    let restart = pairing.adopt(&[json!("pairing-code")], Vec::new(), &[], true);
    let Some(Command::Start { ticket }) = restart else {
        panic!("the pairing restarts");
    };
    assert_eq!(pairing.phase(), &Phase::Starting { ticket });
    assert!(ticket > 1);
}

#[test]
fn a_closed_sheet_does_not_start_a_pairing_when_the_connection_returns() {
    let mut pairing = adopted(true);
    pairing.connection_lost();
    assert_eq!(pairing.phase(), &Phase::Closed);
    assert_eq!(pairing.adopt(&[], Vec::new(), &[], true), None);
    assert!(!pairing.offers_code(), "the new engine does not offer it");
}

#[test]
fn a_sheet_opened_with_no_connection_waits_for_one() {
    let mut pairing = adopted(true);
    assert_eq!(pairing.open(false), None);
    assert_eq!(pairing.phase(), &Phase::Interrupted);
    assert!(matches!(
        pairing.adopt(&[], Vec::new(), &[], true),
        Some(Command::Start { .. })
    ));
}

#[test]
fn an_engine_that_refuses_is_shown_with_its_words_instead_of_a_code() {
    let mut pairing = adopted(false);
    let Some(Command::Start { ticket }) = pairing.open(true) else {
        panic!("asks")
    };
    let words = "Pairing is started and approved only in the signed Soyeht app";
    pairing.apply(Event::StartFailed {
        ticket,
        refusal: refusal(ErrorKind::ForbiddenRole, words),
    });
    let Phase::Refused(refused) = pairing.phase() else {
        panic!("refused");
    };
    assert_eq!(refused.message, words);
    assert_eq!(refused.kind, Some(ErrorKind::ForbiddenRole));
    // The person can ask again once the engine can.
    assert!(matches!(pairing.open(true), Some(Command::Start { .. })));
}

#[test]
fn a_request_that_comes_in_with_the_sheet_closed_waits_and_can_be_denied() {
    let mut pairing = adopted(true);
    showing(&mut pairing, 1000.0);
    pairing.close();
    requested(&mut pairing, "r1", FINGERPRINT);
    assert!(!pairing.shown());
    assert_eq!(pairing.requests().len(), 1);
    assert!(pairing.decide("r1", false, "").is_ok());
}

#[test]
fn a_request_is_taken_for_the_device_when_it_is_paired_and_a_revoked_one_is_marked() {
    let mut pairing = adopted(true);
    requested(&mut pairing, "r1", FINGERPRINT);
    let paired = json!({"eventId": "10", "at": "now", "device": {
        "deviceId": "d1", "name": "Phone", "fingerprint": FINGERPRINT, "revoked": false}});
    assert!(pairing.notified(&EventName::DevicePaired, paired).unwrap());
    assert!(pairing.requests().is_empty());
    assert_eq!(pairing.devices(), &[device("d1")]);

    pairing.ask_to_revoke("d1");
    assert_eq!(pairing.revoking().map(|d| d.device_id.as_str()), Some("d1"));
    pairing.cancel_revoke();
    assert!(pairing.revoking().is_none());
    assert_eq!(pairing.confirm_revoke(false), None, "nothing was asked");

    pairing.ask_to_revoke("d1");
    assert_eq!(
        pairing.confirm_revoke(false),
        Some(Command::Revoke {
            device_id: "d1".to_owned(),
            close_panes: false
        })
    );
    pairing.apply(Event::Revoked {
        device_id: "d1".to_owned(),
        left_open: Some(0),
    });
    assert!(pairing.devices()[0].revoked);
    pairing.ask_to_revoke("d1");
    assert!(
        pairing.revoking().is_none(),
        "a revoked device is not asked about again"
    );
}

#[test]
fn a_revocation_that_failed_says_so_with_the_engines_words() {
    let mut pairing = adopted(true);
    pairing.apply(Event::RevokeFailed {
        device_id: "d1".to_owned(),
        refusal: refusal(ErrorKind::ForbiddenRole, "Only the app revokes."),
    });
    assert!(
        pairing
            .revoke_failure()
            .unwrap()
            .ends_with("Only the app revokes.")
    );
    pairing.ask_to_revoke("d1");
    assert_eq!(pairing.revoke_failure(), None, "asking again clears it");
}

#[test]
fn the_snapshot_lists_the_devices_and_the_requests_that_wait() {
    let mut pairing = Pairing::default();
    let requests = [
        json!({"kind": "device_pair", "requestId": "r1", "deviceName": "Phone",
            "fingerprint": FINGERPRINT, "expiresAt": "2030-01-01T00:00:00Z"}),
        json!({"kind": "permission", "requestId": "p1"}),
    ];
    pairing.adopt(
        &[json!("pairing-code")],
        vec![device("d1")],
        &requests,
        true,
    );
    assert!(pairing.offers_code());
    assert_eq!(pairing.devices().len(), 1);
    assert_eq!(pairing.requests().len(), 1);
    assert_eq!(pairing.requests()[0].request_id, "r1");
}

#[test]
fn nothing_prints_a_typed_code_or_the_link_of_a_window() {
    let mut pairing = adopted(true);
    requested(&mut pairing, "r1", FINGERPRINT);
    let command = pairing.decide("r1", true, "482913").unwrap();
    assert!(!format!("{command:?}").contains("482913"));
    let shown = format!("{:?}", offer(5.0));
    assert!(!shown.contains("soyeht-next") && !shown.contains("engineId"));
}

#[test]
fn an_offer_reads_the_engines_answer_and_names_why_a_phone_cannot_reach_the_computer() {
    let started: DevicePairStartResult = serde_json::from_value(json!({
        "code": "c", "expiresAt": "2030-01-01T00:10:00Z",
        "uri": "soyeht-next://pair?x=1", "qr": "SOYEHT-PAIR 1 x=1",
        "reachability": {"remote": false, "reason": "loopback_only"}
    }))
    .unwrap();
    let offer = Offer::of(started, 0.0);
    assert!(offer.matrix.is_some());
    assert_eq!(offer.link, "soyeht-next://pair?x=1");
    assert_eq!(offer.expires_at, 1_893_456_600.0);
    assert_eq!(
        offer.problem.as_deref(),
        Some("Not reachable from your devices: this computer listens on loopback only")
    );
    // An end the engine wrote unreadably is the contract's length from now.
    let started: DevicePairStartResult = serde_json::from_value(
        json!({"code": "c", "expiresAt": "soon", "uri": "soyeht-next://pair?x=1"}),
    )
    .unwrap();
    let offer = Offer::of(started, 50.0);
    assert_eq!(
        offer.expires_at,
        50.0 + limits::PAIRING_WINDOW_SECONDS as f64
    );
    assert_eq!(offer.problem, None);
}

mod notice;

#[test]
fn a_request_and_a_device_say_what_they_are_and_one_that_says_nothing_reads_as_before() {
    let mut pairing = adopted(true);
    let notified = pairing
        .notified(
            &EventName::DevicePairRequested,
            json!({"eventId": "9", "at": "now", "requestId": "r1", "deviceKind": "computer",
                "deviceName": "Laptop", "fingerprint": FINGERPRINT}),
        )
        .unwrap();
    assert!(notified);
    requested(&mut pairing, "r2", "other-print");
    let [computer, unnamed] = pairing.requests() else {
        panic!("two requests");
    };
    assert_eq!(computer.kind, Some(DeviceKind::Computer));
    assert_eq!(unnamed.kind, None);
    assert_eq!(
        copy::allow_question(&computer.device_name, computer.kind.as_ref()),
        "Allow access for the computer \u{201C}Laptop\u{201D}?"
    );
    assert_eq!(
        copy::allow_question("Caio's phone", unnamed.kind.as_ref()),
        "Allow \u{201C}Caio's phone\u{201D}?"
    );
    // A kind this build does not know is no kind: the question reads as before.
    let unknown: DeviceKind = serde_json::from_value(json!("watch")).unwrap();
    assert_eq!(copy::kind_word(Some(&unknown)), None);
    assert_eq!(
        copy::with_kind(Some(&DeviceKind::Tablet), "Added".to_owned()),
        "tablet \u{b7} Added"
    );
    assert_eq!(copy::with_kind(None, "Added".to_owned()), "Added");
    // A request with a kind and no comparison code shows the kind alone, with no separator after it.
    assert_eq!(
        copy::with_kind(Some(&DeviceKind::Computer), String::new()),
        "computer"
    );
    assert_eq!(copy::with_kind(None, String::new()), "");
}

#[test]
fn reachability_changes_warn_or_refresh_only_while_a_code_is_shown() {
    let unreachable = json!({"remote": false, "reason": "loopback_only"});
    let reachable = json!({"remote": true});
    let expected =
        copy::reachability_problem(&serde_json::from_value(unreachable.clone()).unwrap());

    // While showing: remote false sets the problem text, remote true asks for a new window.
    let mut pairing = adopted(true);
    showing(&mut pairing, 1000.0);
    assert!(
        pairing
            .notified(&EventName::EngineReachabilityChanged, unreachable.clone())
            .unwrap()
    );
    assert_eq!(pairing.take_command(), None);
    let Phase::Showing(shown) = pairing.phase() else {
        panic!("still showing");
    };
    assert_eq!(shown.problem, expected);

    // As the connection brings it: the window asks at once.
    let mut state = crate::testing::connected(&[]);
    state.pairing = pairing;
    let effects = state.apply(crate::Event::Notification {
        name: EventName::EngineReachabilityChanged,
        params: reachable.clone(),
    });
    let [crate::state::Effect::Send(crate::commands::Command::Pairing(Command::Start { ticket }))] =
        effects.as_slice()
    else {
        panic!("asks for a new window: {effects:?}");
    };
    let (ticket, mut pairing) = (*ticket, state.pairing);
    assert_eq!(pairing.phase(), &Phase::Starting { ticket });
    assert_eq!(pairing.take_command(), None);
    assert!(ticket > 1);
    // An answer for the previous attempt cannot replace the newer one.
    pairing.apply(Event::Started {
        ticket: ticket - 1,
        offer: offer(500.0),
    });
    assert_eq!(pairing.phase(), &Phase::Starting { ticket });

    // In every other phase nothing changes and no command is queued.
    let closed = adopted(true);
    let mut starting = adopted(true);
    starting.open(true);
    let mut expired = adopted(true);
    showing(&mut expired, 10.0);
    expired.tick(10.0);
    let mut interrupted = adopted(true);
    interrupted.open(false);
    let mut refused = adopted(true);
    let Some(Command::Start { ticket }) = refused.open(true) else {
        panic!("asks");
    };
    refused.apply(Event::StartFailed {
        ticket,
        refusal: refusal(ErrorKind::ForbiddenRole, "no"),
    });
    for mut other in [closed, starting, expired, interrupted, refused] {
        let before = other.phase().clone();
        assert!(
            other
                .notified(&EventName::EngineReachabilityChanged, unreachable.clone())
                .unwrap()
        );
        assert!(
            other
                .notified(&EventName::EngineReachabilityChanged, reachable.clone())
                .unwrap()
        );
        assert_eq!(other.phase(), &before);
        assert_eq!(other.take_command(), None);
    }
}

#[test]
fn approving_one_of_two_requests_expires_the_shown_code_until_the_last_is_decided() {
    let mut pairing = two_requests();
    pairing.apply(Event::Decided {
        request_id: "r1".to_owned(),
        approved: true,
    });
    assert_eq!(pairing.requests().len(), 1);
    assert_eq!(pairing.requests()[0].request_id, "r2");
    assert!(pairing.shown());
    assert_eq!(pairing.phase(), &Phase::Expired);
    assert!(!pairing.counting());
    assert_eq!(pairing.remaining(500.0), None);

    pairing.apply(Event::Decided {
        request_id: "r2".to_owned(),
        approved: true,
    });
    assert!(pairing.requests().is_empty());
    assert_eq!(pairing.phase(), &Phase::Closed);
}

#[test]
fn pairing_approved_in_another_window_closes_or_expires_the_shown_code() {
    let paired = |id: &str, fp: &str| {
        json!({"eventId": "10", "at": "now", "device": {
            "deviceId": id, "name": "Phone", "fingerprint": fp, "revoked": false}})
    };
    let mut single = adopted(false);
    showing(&mut single, 1000.0);
    requested(&mut single, "r1", FINGERPRINT);
    assert!(
        single
            .notified(&EventName::DevicePaired, paired("d1", FINGERPRINT))
            .unwrap()
    );
    assert!(single.requests().is_empty());
    assert_eq!(single.phase(), &Phase::Closed);

    let mut both = two_requests();
    assert!(
        both.notified(&EventName::DevicePaired, paired("d1", FINGERPRINT))
            .unwrap()
    );
    assert_eq!(both.requests().len(), 1);
    assert_eq!(both.phase(), &Phase::Expired);
    assert!(!both.counting());

    let mut unrelated = adopted(false);
    showing(&mut unrelated, 1000.0);
    assert!(
        unrelated
            .notified(&EventName::DevicePaired, paired("d2", FINGERPRINT))
            .unwrap()
    );
    assert!(matches!(unrelated.phase(), Phase::Showing(_)));
}

#[test]
fn a_device_paired_while_the_notice_loads_is_not_wiped_by_the_reply() {
    let mut pairing = adopted(true);
    assert_eq!(pairing.load_notice(), Some(Command::LoadNotice));
    let devices = ["d1", "d2", "d3", "d4"].map(|id| added(id, "2030-01-01T00:00:00Z"));
    for device in &devices[1..] {
        let told = json!({"eventId": "11", "at": "now", "device": device});
        assert!(pairing.notified(&EventName::DevicePaired, told).unwrap());
    }
    // One revoked meanwhile does not come back.
    let gone = json!({"eventId": "12", "at": "now", "deviceId": "d4"});
    assert!(pairing.notified(&EventName::DeviceRevoked, gone).unwrap());
    // The list was made when only the first two were there; each is shown once.
    pairing.apply(Event::Noticed {
        devices: devices[..2].to_vec(),
    });
    assert_eq!(pairing.notice(), &devices[..3]);
}
