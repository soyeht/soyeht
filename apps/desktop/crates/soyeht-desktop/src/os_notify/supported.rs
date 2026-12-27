//! Linux (the freedesktop notification service) and Windows (a toast), through `notify-rust`.

use super::{APP_NAME, Error, Outcome, Stop, Toast};
use notify_rust::{Notification, NotificationHandle, NotificationResponse, Timeout};

pub(super) struct Shown(NotificationHandle);

pub(super) fn show(toast: &Toast) -> Result<Shown, Error> {
    let mut notification = Notification::new();
    notification
        .appname(APP_NAME)
        .summary(toast.title)
        .body(toast.body)
        .timeout(Timeout::Default);
    // The desktop entry ties the banner to the application's window, so that a shell can group it
    // with the window and show its icon. The `default` action is what a click on the banner's
    // body invokes; without it a server delivers no click at all.
    #[cfg(target_os = "linux")]
    notification
        .hint(notify_rust::Hint::DesktopEntry(APP_NAME.to_lowercase()))
        .action("default", "Open");
    // Only the production profile has an installer that registers its AppUserModelId key.
    #[cfg(windows)]
    if let Ok(profile) = soyeht_client::profile::selected()
        && profile.name == "prod"
    {
        notification.app_id(profile.windows_app_id);
    }
    notification
        .show()
        .map(Shown)
        .map_err(|_| Error::Unavailable)
}

fn outcome_of(response: &NotificationResponse) -> Outcome {
    match response {
        NotificationResponse::Default | NotificationResponse::Action(_) => Outcome::Activated,
        _ => Outcome::Closed,
    }
}

#[cfg(target_os = "linux")]
impl Shown {
    pub(super) fn wait(self, stop: async_channel::Receiver<Stop>) -> Outcome {
        use futures_lite::future::{block_on, or};
        block_on(async {
            let mut outcome = Outcome::Closed;
            let answered = async {
                self.0
                    .wait_for_action_async(|response: &NotificationResponse| {
                        outcome = outcome_of(response);
                    })
                    .await;
                None
            };
            // A window that is gone stops the wait and leaves the banner.
            let stopped = async { Some(stop.recv().await.unwrap_or(Stop::Detach)) };
            if or(answered, stopped).await == Some(Stop::Withdraw) {
                self.0.close_async().await;
            }
            outcome
        })
    }
}

#[cfg(windows)]
impl Shown {
    pub(super) fn wait(self, _stop: async_channel::Receiver<Stop>) -> Outcome {
        // notify-rust cannot withdraw a Windows toast or wake `wait_for_response`: it blocks on a
        // private receiver that resolves only when Windows sends an activation, dismissal,
        // expiration or failure event for the toast.
        let mut outcome = Outcome::Closed;
        let answered = self.0.wait_for_response(|response: &NotificationResponse| {
            outcome = outcome_of(response);
        });
        // A wait that failed is a notification that is over.
        answered.map_or(Outcome::Closed, |()| outcome)
    }
}
