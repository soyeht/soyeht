//! The notice "Soyeht closed unexpectedly" (ADR 0127, contract 16): looked for once when the
//! window opens, gone when the person dismisses it or copies the report.

use super::Workbench;
use gpui::{AppContext as _, Context};
use soyeht_client::{crash_notice, diagnostics::Failure, state::problem::kind};
use soyeht_platform::log::{self, Failure as _};

impl Workbench {
    /// Asks the `soyeht` program whether a crash report waits for the person, and shows the
    /// notice if one does. A failure only means no notice; it is logged by its kind.
    pub(crate) fn check_crash_reports(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async { crash_notice::pending() }).await;
            // Once the window is gone nobody waits for the answer.
            this.update(cx, |this, cx| {
                match result {
                    Ok(shown) => this.crash_notice = shown,
                    Err(failure) => log::failure("desktop.crash_notice_failed", &failure),
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Hides the notice, and tells the program the reports it showed were seen so it does not
    /// come back for them. Does nothing while the notice is not on screen.
    pub(crate) fn acknowledge_crash_notice(&mut self, cx: &mut Context<Self>) {
        let shown = std::mem::take(&mut self.crash_notice);
        if shown.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let told = cx.background_spawn(async move {
                crash_notice::acknowledge(&shown).map_err(|failure| (shown, failure))
            });
            if let Err((shown, failure)) = told.await {
                log::failure("desktop.crash_notice_failed", &failure);
                // ignored: the window closed meanwhile, and the notice comes at the next start
                let _ = this.update(cx, |this, cx| this.crash_notice_kept(shown, &failure, cx));
            }
        })
        .detach();
        cx.notify();
    }

    /// The reports `shown` could not be marked as seen, so the notice would come back at the next
    /// start: it comes back now, with the reason.
    fn crash_notice_kept(&mut self, shown: Vec<String>, failure: &Failure, cx: &mut Context<Self>) {
        self.state.report_failure(
            kind::REQUEST_FAILED,
            &failure.failure_kind(),
            "Could not dismiss the crash notice.",
        );
        if self.crash_notice.is_empty() {
            self.crash_notice = shown;
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::super::machines::testing;
    use gpui::TestAppContext;
    use soyeht_client::diagnostics::Failure;

    #[gpui::test]
    fn a_crash_notice_that_could_not_be_dismissed_comes_back_with_the_reason(
        cx: &mut TestAppContext,
    ) {
        testing::window(cx, false).update(cx, |this, cx| {
            this.crash_notice_kept(vec!["c1.txt".into()], &Failure::NotText, cx);
            assert!(this.state.problem().is_some());
            assert_eq!(this.crash_notice, ["c1.txt"]);
        });
    }
}
