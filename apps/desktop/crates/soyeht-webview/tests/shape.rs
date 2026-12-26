//! Every system has the same `WebView` and `Backend` (ADR 0110): a call the Linux or Windows
//! shape has is one the shape of a system with no web view has too, so the window compiles
//! everywhere. This file names each call with its types; it builds on the shape of the host it
//! runs on, and the merge gate builds it on every one.

use soyeht_webview::{
    Backend, Error, Frame, KeyInput, Modifiers, Navigation, OptionMenu, PageLimit, PageState,
    Placement, Pointer, Result, ScrollInput, ViewOptions, ViewSink, WebView,
};

/// The values the calls take, handed in so that no shape has to make them.
#[allow(dead_code)]
struct Inputs<'a> {
    options: &'a ViewOptions,
    sink: ViewSink,
    navigation: Navigation<'a>,
    placement: Placement,
    pointer: Pointer,
    modifiers: Modifiers,
    scroll: ScrollInput,
    key: KeyInput,
    limit: Option<PageLimit>,
}

/// Never called: it fails to compile when a shape lacks a call or has it with other types.
#[allow(dead_code)]
fn every_call(view: &WebView, backend: &'static Backend, inputs: Inputs<'_>) {
    let _: Result<&'static Backend> = Backend::get();
    let _: Result<WebView> = backend.open(inputs.options, inputs.sink);
    let _: Result<()> = view.navigate(inputs.navigation);
    let _: Result<Navigation<'_>> = view.checked(inputs.navigation);
    view.resize(1, 1);
    view.place(inputs.placement);
    view.pointer(inputs.pointer, inputs.modifiers);
    view.scroll(inputs.scroll, inputs.modifiers);
    view.key(inputs.key);
    view.focus(true);
    view.insert_text("");
    view.select_all();
    view.delete_selection();
    let _: Option<Frame> = view.take_frame();
    let _: PageState = view.state();
    let _: u64 = view.navigations();
    let _: bool = view.crashed();
    let _: Option<OptionMenu> = view.option_menu();
    view.choose_option(1, None);
    view.limit_to_page(inputs.limit);
    let _: Result<Frame> = view.capture();
    let _: Result<String> = view.run_script("");
    let _: Result<bool> = view.cookies_present("");
}

#[test]
fn a_system_with_no_web_view_says_so() {
    if soyeht_webview::supported() {
        return;
    }
    assert!(matches!(Backend::get(), Err(Error::Unsupported)));
}
