//! The Privacy panel of Preferences: what Soyeht sends, where it keeps what you do, and what uses
//! the network. The sentences are the shared client policy's, checked against the code (contract
//! 25), and the Mac shows the same lines in the same order.

use super::{
    preferences::page,
    ui::{chrome_text, column},
};
use crate::theme::{Palette, space, type_scale};
use gpui::{Div, FontWeight, SharedString, prelude::*, px, rgb};
use soyeht_client::safe_defaults::{PRIVACY, PrivacyLine};
use soyeht_protocol::client_policy::PRIVACY_TITLE;

pub(super) fn privacy_page(palette: &Palette) -> Div {
    page(
        palette,
        PRIVACY_TITLE,
        None,
        None,
        column()
            .gap(px(space::X10))
            .children(PRIVACY.iter().map(|line| privacy_line(line, palette))),
    )
}

fn privacy_line(line: &PrivacyLine, palette: &Palette) -> Div {
    if line.heading {
        chrome_text(FontWeight::BOLD, type_scale::CONTROL)
            .pt(px(space::X8))
            .text_color(rgb(palette.ink))
            .child(SharedString::from(line.text))
    } else {
        chrome_text(FontWeight::NORMAL, type_scale::CONTROL)
            .text_color(rgb(palette.secondary))
            .child(SharedString::from(line.text))
    }
}
