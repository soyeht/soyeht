//! `soyeht device revoke`: takes the control of this computer from a paired device, at a computer
//! that may have no window (contract 22, section 3). Who may revoke is the engine's rule: a refusal
//! is printed as the engine gave it. It asks for no confirmation, so it works in a script.

use crate::args::invalid;
use serde_json::{Value, json};
use soyeht_cli::{Client, Error, Result};
use soyeht_protocol::*;
use uuid::Uuid;

/// The field of the report that says what could not be done after the device was revoked. A report
/// that has it ends the command with a failure.
pub const INCOMPLETE: &str = "incomplete";

/// Revokes the device, then lists the open panes it made: they keep running, so they are closed
/// here only with `--close-panes`. The list is read after the revocation, which refuses the
/// device's next requests: only one the engine had already begun may still open a pane after the
/// list, and a second run has it.
pub fn revoke(client: &mut Client, id: &str, rest: &[&str], key: &str) -> Result<Value> {
    if id.starts_with("--") {
        return Err(invalid(
            "device revoke needs the id of the device first: device revoke ID [--close-panes]",
        ));
    }
    let close = match rest {
        [] => false,
        ["--close-panes"] => true,
        _ => return Err(invalid("device revoke takes one option: --close-panes")),
    };
    // Read for the name only, before the device leaves the list. Whether there is such a device is
    // the engine's to say: a retry, or a second run to close the panes, names one that has left it.
    let devices: DeviceListResult = client.request(method::DEVICE_LIST, json!({}))?;
    let device = devices.items.into_iter().find(|item| item.device_id == id);
    let params = json!({"deviceId":id,"idempotencyKey":key});
    client.request::<DeviceRevokeResult>(method::DEVICE_REVOKE, params)?;
    let device = revoked(id, device)?;
    let listed: Result<DevicePanesListResult> =
        client.request(method::DEVICE_PANES_LIST, json!({"deviceId":id}));
    let panes = match listed {
        Ok(listed) => listed.items,
        Err(error) => {
            let reason = format!("its open panes could not be listed: {error}");
            return Ok(json!({"device":device,INCOMPLETE:reason}));
        }
    };
    if !close {
        return Ok(kept(device, &panes));
    }
    let tried = panes.iter().map(|pane| {
        let params = json!({"paneId":pane.pane_id,"idempotencyKey":Uuid::new_v4().to_string()});
        (pane, still_open(client.request(method::PANE_CLOSE, params)))
    });
    Ok(closed(device, tried))
}

/// The device as the answer names it. One that was revoked before is known by its id alone.
fn revoked(id: &str, device: Option<Device>) -> Result<Value> {
    Ok(match device {
        Some(device) => serde_json::to_value(Device {
            revoked: true,
            ..device
        })?,
        None => json!({"deviceId":id,"revoked":true}),
    })
}

/// Why a pane is still open after the answer to its closing. A pane that is gone already is closed.
fn still_open(answer: Result<PaneCloseResult>) -> Option<Error> {
    match answer {
        Ok(_) => None,
        Err(Error::Remote(refused)) if refused.data.kind == ErrorKind::NotFound => None,
        Err(error) => Some(error),
    }
}

/// What a person needs to recognise a pane; `pane list` has the rest.
fn summary(pane: &Pane) -> Value {
    json!({"paneId":pane.pane_id,"name":pane.name,"mode":pane.mode,"state":pane.state,"cwd":pane.cwd})
}

fn kept(device: Value, panes: &[Pane]) -> Value {
    let open: Vec<Value> = panes.iter().map(summary).collect();
    let mut report = json!({"device":device,"openPanes":open});
    if !panes.is_empty() {
        report["note"] = json!(
            "The open panes keep running: revoking a device does not stop what it started. \
Run the command again with --close-panes to close them all, or `soyeht pane close ID` for one."
        );
    }
    report
}

fn closed<'a>(device: Value, tried: impl Iterator<Item = (&'a Pane, Option<Error>)>) -> Value {
    let (mut open, mut closed) = (vec![], vec![]);
    for (pane, error) in tried {
        let mut pane = summary(pane);
        match error {
            Some(error) => {
                pane["error"] = json!(error.to_string());
                open.push(pane);
            }
            None => closed.push(pane),
        }
    }
    let left = open.len();
    let mut report = json!({"device":device,"openPanes":open,"closedPanes":closed});
    if left > 0 {
        report[INCOMPLETE] = json!(format!("{left} of its open panes could not be closed"));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(id: &str) -> Pane {
        let pane = json!({"paneId":id,"workspaceId":"w","name":id,"cwd":"/tmp","mode":"terminal",
            "state":"idle","source":"none","confidence":0.0,"phrase":"","generation":1,
            "cols":80,"rows":24,"record":false});
        serde_json::from_value(pane).unwrap()
    }

    fn refused(kind: ErrorKind, message: &str) -> Error {
        Error::Remote(serde_json::from_value(error_response(kind, message)).unwrap())
    }

    fn error_response(kind: ErrorKind, message: &str) -> Value {
        json!({"code":-32000,"message":message,"data":{"kind":kind}})
    }

    #[test]
    fn a_pane_that_cannot_be_closed_is_named_with_its_reason_and_makes_the_report_incomplete() {
        let (gone, stuck) = (pane("gone"), pane("stuck"));
        let answers = [
            (
                &gone,
                still_open(Err(refused(ErrorKind::NotFound, "Pane not found"))),
            ),
            (
                &stuck,
                still_open(Err(refused(ErrorKind::PtydUnavailable, "No supervisor"))),
            ),
        ];
        let report = closed(json!({"deviceId":"d"}), answers.into_iter());
        // A pane that ended on its own is closed, not a failure.
        assert_eq!(report["closedPanes"][0]["paneId"], "gone", "{report}");
        assert_eq!(report["openPanes"][0]["paneId"], "stuck", "{report}");
        let reason = report["openPanes"][0]["error"].as_str().unwrap();
        assert!(reason.contains("No supervisor"), "{reason}");
        assert_eq!(
            report[INCOMPLETE],
            "1 of its open panes could not be closed"
        );
        let all = closed(json!({}), [(&gone, None)].into_iter());
        assert!(all.get(INCOMPLETE).is_none(), "{all}");
    }

    #[test]
    fn a_refusal_to_revoke_is_printed_with_the_engines_own_words() {
        let words = "Pairing is started and approved, and other devices are revoked, in the app";
        let report = refused(ErrorKind::ForbiddenRole, words).report();
        assert!(
            report["error"].as_str().unwrap().ends_with(words),
            "{report}"
        );
    }
}
