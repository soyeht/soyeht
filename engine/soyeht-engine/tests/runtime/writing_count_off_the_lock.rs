//! The count of a document's words is made off the Core lock (ADR 0079).

use super::{
    disk_work_off_the_lock::{Gate, reply_after_the_others},
    writing_documents::screenplay_variant_fixture,
    *,
};

#[test]
fn counting_a_document_holds_back_nobody_else() {
    let rig = Rig::new();
    let (mut client, _, file_id, _) = screenplay_variant_fixture(&rig);

    let reply = reply_after_the_others(
        &rig,
        &mut client,
        "writing.structure",
        json!({"fileId":file_id,"revision":"1"}),
    );

    assert_eq!(reply["result"]["wordCount"], 9, "{reply}");
    assert_eq!(reply["result"]["elements"].as_array().unwrap().len(), 3);
}

/// Holds the count of a document while `change` is made by another client, and returns the answer.
fn structure_while(change: impl FnOnce(&mut Client, &str)) -> Value {
    let rig = Rig::new();
    let (mut client, _, file_id, _) = screenplay_variant_fixture(&rig);
    let mut other = rig.client();

    let gate = Gate::close(&rig, "writing.structure");
    let request = client.send(
        "writing.structure",
        json!({"fileId":file_id,"revision":"1"}),
    );
    gate.wait_for(1);
    change(&mut other, &file_id);
    drop(gate);
    client.wait(request)
}

/// The other clients were told of the letter already: the count of the text before it must not
/// come after that.
#[test]
fn a_document_edited_while_it_is_counted_is_not_answered_with_the_old_count() {
    let reply = structure_while(|other, file_id| {
        let file = json!({"file":{"fileId":file_id,"revision":"1"}});
        assert_eq!(other.type_text(&file, 0, "x")["file"]["revision"], "2");
    });
    assert_eq!(reply["error"]["data"]["kind"], "stale_version", "{reply}");
}

#[test]
fn a_change_that_leaves_the_text_alone_is_in_the_answer_of_a_count_it_met() {
    let reply = structure_while(|other, file_id| {
        other.call(
            "writing.preferences.set",
            json!({"fileId":file_id,"baseRevision":"1","focusMode":true,
                "idempotencyKey":"focus-while-counting"}),
        );
    });
    assert_eq!(reply["result"]["document"]["focusMode"], true, "{reply}");
    assert_eq!(reply["result"]["wordCount"], 9);
}
