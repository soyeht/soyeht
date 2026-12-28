//! Asking the engine for something that answers later: a script's value, a picture of the page,
//! the cookies of an address. The answer arrives on the GTK thread and is sent to whoever waits.

use super::ffi::{Api, Ptr};
use crate::{Error, Navigation, Result};
use std::{
    ffi::{CStr, CString, c_char},
    ptr,
    sync::mpsc::Sender,
};

/// What the caller waits for, and how to reach the library from the callback.
pub(super) struct Pending<T> {
    pub api: &'static Api,
    pub reply: Sender<Result<T>>,
}

impl<T> Pending<T> {
    /// Hands the pending call to a C callback as its user data.
    pub fn raw(api: &'static Api, reply: Sender<Result<T>>) -> Ptr {
        Box::into_raw(Box::new(Self { api, reply })).cast()
    }

    /// Takes the pending call back in the callback, which runs once.
    ///
    /// # Safety
    /// `raw` is a value made by [`Pending::raw`] that has not been taken yet.
    pub unsafe fn from_raw(raw: Ptr) -> Box<Self> {
        // SAFETY: the caller upholds the contract above.
        unsafe { Box::from_raw(raw.cast()) }
    }

    pub fn finish(self, value: Result<T>) {
        if self.reply.send(value).is_err() {
            // The caller timed out and left; there is nobody to tell.
        }
    }
}

/// What a navigation loads, with the address made into the form the library takes.
pub(super) type Target = crate::shared::Target<CString>;

/// The target of `navigation`, an address as the library takes it.
pub(super) fn target(navigation: Navigation<'_>) -> Result<Target> {
    Target::new(navigation, c_string)
}

/// Text for the library, which ends a string at a zero byte: text that holds one is refused.
pub(super) fn c_string(text: &str) -> Option<CString> {
    let Ok(text) = CString::new(text) else {
        return None;
    };
    Some(text)
}

/// A string the library owns, copied.
///
/// # Safety
/// `text` is null or points to a zero-terminated string that stays valid for the call.
pub(super) unsafe fn copy_string(text: *const c_char) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: not null, and zero-terminated by the caller's contract.
    unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned()
}

/// Turns the cookie lookup's presence flag and error state into a result.
pub(super) fn cookies_result(present: bool, failed: bool) -> Result<bool> {
    if failed {
        Err(Error::Page("the cookies could not be read"))
    } else {
        Ok(present)
    }
}

/// Cancels every download started on `context` so no file reaches the disk (contract 11).
pub(super) fn refuse_downloads(api: &'static Api, context: Ptr) {
    if context.is_null() || api.webkit_download_cancel.is_none() {
        return;
    }
    // SAFETY: `context` is a live `WebKitWebContext` and `api` is `'static`, so the handler data
    // stays valid for as long as the context lives.
    unsafe {
        (api.g_signal_connect_data)(
            context,
            c"download-started".as_ptr(),
            (on_download_started as *const ()).cast_mut().cast(),
            std::ptr::from_ref(api).cast_mut().cast(),
            None,
            0,
        );
    }
}

unsafe extern "C" fn on_download_started(_context: Ptr, download: Ptr, data: Ptr) {
    // SAFETY: `data` is the `'static` `Api` passed by `refuse_downloads`.
    let api = unsafe { &*data.cast::<Api>() };
    if !download.is_null()
        && let Some(cancel) = api.webkit_download_cancel
    {
        // SAFETY: `download` is alive for the call of the signal handler.
        unsafe { cancel(download) };
    }
}

/// Finishes a `webkit_web_view_evaluate_javascript` call and returns its string value, if any.
///
/// # Safety
/// `page` and `result` are the live pointers WebKit passed to the async ready callback.
pub(super) unsafe fn finish_script(api: &Api, page: Ptr, result: Ptr) -> Option<String> {
    let mut error: Ptr = ptr::null_mut();
    // SAFETY: the engine's own call, with the page and result it gave this callback.
    unsafe {
        let value = (api.webkit_web_view_evaluate_javascript_finish)(page, result, &raw mut error);
        let text = if value.is_null() {
            None
        } else {
            let raw = (api.jsc_value_to_string)(value);
            let text = copy_string(raw);
            (api.g_free)(raw.cast());
            (api.g_object_unref)(value);
            Some(text)
        };
        if !error.is_null() {
            (api.g_error_free)(error);
        }
        text
    }
}

/// Read-only isolated-world check: returns `"1"` when `(x, y)` hits an editable field (descending
/// into same-origin frames and shadow roots) and not a link.
pub(super) fn editable_at_script(x: f64, y: f64) -> Option<String> {
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    Some(format!(
        "((x,y)=>{{\
let d=document,el=d.elementFromPoint(x,y);\
while(el){{\
if(el.tagName==='IFRAME'||el.tagName==='FRAME'){{try{{const c=el.contentDocument;if(!c)return '';const r=el.getBoundingClientRect();x-=r.left+el.clientLeft;y-=r.top+el.clientTop;d=c;el=d.elementFromPoint(x,y);continue;}}catch{{return '';}}}}\
if(el.shadowRoot){{const i=el.shadowRoot.elementFromPoint(x,y);if(i&&i!==el){{el=i;continue;}}}}\
break;}}\
if(!el||(el.closest&&el.closest('a[href]')))return '';\
if(el.tagName==='TEXTAREA')return el.disabled||el.readOnly?'':'1';\
if(el.tagName==='INPUT')return el.disabled||el.readOnly||/^(button|checkbox|color|file|hidden|image|radio|range|reset|submit)$/i.test(el.type)?'':'1';\
return el.isContentEditable?'1':'';\
}})({x},{y})"
    ))
}

struct PendingPaste {
    api: &'static Api,
    text: CString,
}

/// Checks in the isolated world whether `(x, y)` is editable, then inserts `text` after the click.
pub(super) fn paste_primary(api: &'static Api, webview: Ptr, x: f64, y: f64, text: CString) {
    let Some(script) = editable_at_script(x, y).and_then(|source| c_string(&source)) else {
        return;
    };
    let raw = Box::into_raw(Box::new(PendingPaste { api, text })).cast();
    // SAFETY: `webview` is alive and `script` is copied by the call; `paste_primary_ready` takes
    // back `raw` once when WebKit finishes.
    unsafe {
        (api.webkit_web_view_evaluate_javascript)(
            webview,
            script.as_ptr(),
            -1,
            super::view::WORLD.as_ptr(),
            ptr::null(),
            ptr::null_mut(),
            paste_primary_ready,
            raw,
        );
    }
}

unsafe extern "C" fn paste_primary_ready(page: Ptr, result: Ptr, data: Ptr) {
    // SAFETY: `data` is the box `paste_primary` made for this callback, which runs once.
    let pending = unsafe { Box::from_raw(data.cast::<PendingPaste>()) };
    // SAFETY: `page` and `result` are alive for this callback.
    let editable = unsafe { finish_script(pending.api, page, result) }.as_deref() == Some("1");
    if editable && !page.is_null() {
        // SAFETY: `page` is alive and `pending.text` outlives the call, which copies it.
        unsafe {
            (pending
                .api
                .webkit_web_view_execute_editing_command_with_argument)(
                page,
                c"InsertText".as_ptr(),
                pending.text.as_ptr(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_with_a_zero_byte_is_refused_and_other_text_is_kept() {
        assert!(c_string("a\0b").is_none());
        assert_eq!(
            c_string("https://example.com/").unwrap().to_bytes(),
            b"https://example.com/"
        );
    }

    #[test]
    fn web_cookie_lookup_error_returns_err_instead_of_no_cookies() {
        assert_eq!(cookies_result(true, false), Ok(true));
        assert_eq!(cookies_result(false, false), Ok(false));
        assert!(matches!(cookies_result(false, true), Err(Error::Page(_))));
        assert!(matches!(cookies_result(true, true), Err(Error::Page(_))));
    }

    #[test]
    fn editable_at_script_rejects_non_finite_points_and_guards_links_and_non_text_inputs() {
        assert!(editable_at_script(f64::NAN, 10.0).is_none());
        assert!(editable_at_script(10.0, f64::INFINITY).is_none());
        assert!(editable_at_script(f64::NEG_INFINITY, 0.0).is_none());
        let js = editable_at_script(12.5, 34.0).unwrap();
        assert!(js.ends_with("(12.5,34)"));
        assert!(js.contains("closest('a[href]')"));
        assert!(js.contains("el.tagName==='TEXTAREA'"));
        assert!(js.contains("el.disabled||el.readOnly"));
        assert!(js.contains("el.isContentEditable"));
        assert!(js.contains("el.shadowRoot"));
        assert!(js.contains("catch{return '';}"));
    }
}
