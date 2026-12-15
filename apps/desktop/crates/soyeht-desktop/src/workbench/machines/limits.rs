//! What a window with a remote machine in view does not do on this computer (contract 22,
//! section 7): the machine's own address is not opened here, and a folder or a web page is not
//! chosen on this computer for another machine.

use crate::workbench::Workbench;
use gpui::Context;
use soyeht_client::{machines::is_local_address, state::problem::kind};
use soyeht_protocol::client_policy::MACHINE_LOCAL_ADDRESS;

/// Says that what was asked cannot be done on the machine in view (`text` is one of the contract's
/// words, or the plain statement of a limit), and does nothing.
pub(crate) fn refuse(window: &mut Workbench, text: &str, cx: &mut Context<Workbench>) {
    window.menus.close();
    window.state.report(kind::MACHINE_LIMIT, text);
    cx.notify();
}

/// Whether the machine in view is not this computer; when it is not, `text` is said and the caller
/// does nothing.
pub(crate) fn refused_on_remote(
    window: &mut Workbench,
    text: &str,
    cx: &mut Context<Workbench>,
) -> bool {
    let remote = !window.machines.in_view_is_local();
    if remote {
        refuse(window, text, cx);
    }
    remote
}

/// Opens an address in the system browser, unless it is the remote machine's own (a link to
/// `localhost` in its terminal points at it, not at this computer).
pub(crate) fn open_address(window: &mut Workbench, address: &str, cx: &mut Context<Workbench>) {
    if !window.machines.in_view_is_local() && is_local_address(address) {
        refuse(window, MACHINE_LOCAL_ADDRESS, cx);
    } else {
        cx.open_url(address);
    }
}
