//! The system's reduced motion setting, as the window keeps it: read when the window opens and each
//! time it becomes the active one (the person changes it in the system's settings and comes back).
//! Linux asks the desktop portal, Windows reads its "Animation effects" setting
//! (`soyeht_platform::motion`); where neither answers, motion is not reduced.

use gpui::{App, Context, Global, Task, Window};

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(not(target_os = "linux"), path = "other.rs")]
mod system;

/// The setting as last read. A window that never read it has none, which is no reduced motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReducedMotion(pub bool);

impl Global for ReducedMotion {}

/// The read in progress. A newer one drops it, so a portal that does not answer piles nothing up
/// and an older answer cannot land after a newer one.
struct Reading {
    _task: Task<()>,
}

impl Global for Reading {}

/// Reads the setting now and each time `window` becomes the active one.
pub(crate) fn follow<T: 'static>(window: &mut Window, cx: &mut Context<T>) {
    cx.observe_window_activation(window, |_, window, cx| {
        if window.is_window_active() {
            read(cx);
        }
    })
    .detach();
    read(cx);
}

fn read(cx: &mut App) {
    let asked = cx.background_executor().spawn(system::reduced());
    let task = cx.spawn(async move |cx| {
        let Some(reduced) = asked.await else {
            return;
        };
        cx.update(|cx| {
            if cx.try_global::<ReducedMotion>() != Some(&ReducedMotion(reduced)) {
                cx.set_global(ReducedMotion(reduced));
                cx.refresh_windows();
            }
        });
    });
    cx.set_global(Reading { _task: task });
}
