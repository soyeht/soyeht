//! The systems on which `pane.view.say` types nothing (contract 28, section 5).

use super::super::say::types_messages;
use super::prompt::kind_of;
use super::*;
use soyeht_protocol::ErrorKind;

#[test]
fn no_message_is_typed_into_a_screen_the_engine_cannot_check_on_windows() {
    assert!(!types_messages(true));
    assert!(types_messages(false));

    // A harness at work: where the engine types it is busy, on Windows the terminal is the place.
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    let harness = "registry.claude-acp";
    let start = json!({"harness": harness, "sessionId": SESSION, "source": "startup"});
    rig.call_as(&hook, "pane.view.bind", start).unwrap();
    let at_work = json!({"harness": harness, "event": "settled"});
    rig.call_as(&hook, "pane.view.ask", at_work).unwrap();
    let page = rig.read(None).unwrap();
    assert_eq!(page["reportsQuestions"], !cfg!(windows));
    let message = json!({"paneId": rig.pane, "epoch": page["epoch"], "afterSeq": page["lastSeq"],
        "text": "hi", "idempotencyKey": "m-1"});
    let refused = if cfg!(windows) {
        ErrorKind::TerminalOnly
    } else {
        ErrorKind::HarnessBusy
    };
    assert_eq!(kind_of(rig.call("pane.view.say", message)), refused);
}
