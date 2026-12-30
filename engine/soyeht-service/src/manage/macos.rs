//! launchd: a user agent, loaded into the user's graphical domain (`gui/<uid>`), or into the
//! background domain (`user/<uid>`) of a session that has no screen, such as one over SSH.

use super::{Install, Manager, path_text, remove_definition, with_definition};
use crate::{
    commands::Commands,
    error::{Error, Result},
    policy,
    render::xml_unescape,
    system::Component,
};

const LAUNCHCTL: &str = "launchctl";
/// What `launchctl print` says of a job that runs.
const RUNNING: &str = "state = running";
/// What `launchctl bootstrap` says while launchd is still removing a job that was booted out:
/// "5: Input/output error" or "37: Operation already in progress". Nothing else is retried.
const TRANSIENT: [&str; 2] = ["5: Input/output error", "37: Operation already in progress"];

impl<C: Commands> Manager<'_, C> {
    /// The job's address, `<domain>/<label>`; the domain is the graphical one when the user has
    /// one.
    fn launchd_target(&self, component: Component) -> Result<String> {
        let graphical = format!("gui/{}", self.layout.user_id);
        let domain = if self.domain_exists(&graphical)? {
            graphical
        } else {
            format!("user/{}", self.layout.user_id)
        };
        Ok(format!("{domain}/{}", self.name(component)))
    }

    /// Whether launchd has the domain. `launchctl print <domain>` lists every job the domain
    /// holds, which on a Mac with many agents is far more than the command's output budget; the
    /// runner then ends it, and a domain that printed that much is a domain that exists.
    fn domain_exists(&self, domain: &str) -> Result<bool> {
        match self.ask(LAUNCHCTL, &["print", domain]) {
            Ok(output) => Ok(output.success),
            Err(Error::Process(soyeht_process::Error::OutputTooLarge { .. })) => Ok(true),
            Err(error) => Err(error),
        }
    }

    /// The loaded job's own text, when the agent is loaded.
    fn launchd_job(&self, target: &str) -> Result<Option<String>> {
        let output = self.ask(LAUNCHCTL, &["print", target])?;
        Ok(output.success.then_some(output.stdout))
    }

    /// Loads the agent into the domain of `target`, which starts it: it runs at load. Right after
    /// a `bootout` launchd can still be tearing the job down and refuses the new one for a
    /// moment, so a refusal of that kind is tried again after a short wait, a bounded number of
    /// times. Any other failure is returned at once.
    fn launchd_load(&self, component: Component, target: &str) -> Result<()> {
        let domain = target.rsplit_once('/').map_or(target, |(domain, _)| domain);
        let file = self.file(component);
        let arguments = ["bootstrap", domain, path_text(&file)?];
        let mut waits = policy::LAUNCHD_RELOAD_BACKOFF.into_iter();
        loop {
            let result = self.require("launchctl bootstrap", LAUNCHCTL, &arguments);
            let transient = matches!(
                &result,
                Err(Error::Failed { detail, .. }) if TRANSIENT.iter().any(|text| detail.contains(text))
            );
            match waits.next() {
                Some(wait) if transient => self.commands.pause(wait),
                _ => return result,
            }
        }
    }

    /// The two domains an agent can be loaded in: the graphical session and the background one.
    fn launchd_targets(&self, component: Component) -> [String; 2] {
        let label = self.name(component);
        let uid = &self.layout.user_id;
        [format!("gui/{uid}/{label}"), format!("user/{uid}/{label}")]
    }

    /// Loads the agent from disk when it is not running: a running job stays as it is (booting
    /// it out would end a supervisor's terminals), while a loaded stopped job is booted out and
    /// loaded again so it picks up the current file on disk (`launchctl print` does not show the
    /// whole definition).
    fn launchd_ensure_loaded(&self, component: Component, target: &str) -> Result<()> {
        match self.launchd_job(target)? {
            Some(job) if job.contains(RUNNING) => Ok(()),
            Some(_) => {
                self.require("launchctl bootout", LAUNCHCTL, &["bootout", target])?;
                self.launchd_load(component, target)
            }
            None => self.launchd_load(component, target),
        }
    }

    pub(super) fn launchd_install(&self, component: Component, install: &Install) -> Result<()> {
        let file = self.file(component);
        with_definition(&file, install.text.as_bytes(), || {
            if !install.start {
                // The agent's file in `LaunchAgents` is the registration: launchd loads it at the
                // next login. Loading it now would start a second copy of a program that runs.
                return Ok(());
            }
            let target = self.launchd_target(component)?;
            self.launchd_ensure_loaded(component, &target)?;
            self.require("launchctl print", LAUNCHCTL, &["print", &target])
        })
    }

    pub(super) fn launchd_start(&self, component: Component) -> Result<()> {
        // An agent whose program is gone (the app was dragged to the Trash) is kept from
        // starting by its `PathState`, so loading it would run nothing.
        self.require_startable(component, |text| agent_program(text).into_iter().collect())?;
        let target = self.launchd_target(component)?;
        self.launchd_ensure_loaded(component, &target)
    }

    pub(super) fn launchd_stop(&self, component: Component) -> Result<()> {
        // An agent installed over SSH runs in `user/<uid>`, while one from a desktop login runs in
        // `gui/<uid>`. Stop and uninstall take it out of both.
        for target in self.launchd_targets(component) {
            if self.launchd_job(&target)?.is_some() {
                self.require("launchctl bootout", LAUNCHCTL, &["bootout", &target])?;
            }
        }
        Ok(())
    }

    pub(super) fn launchd_uninstall(&self, component: Component) -> Result<()> {
        let stopped = self.launchd_stop(component);
        let removed = remove_definition(&self.file(component));
        stopped.and(removed)
    }

    /// `(registered, running)`: registered when the agent's file is in `LaunchAgents`, which
    /// launchd loads at every login; running when the loaded job says so, in either the graphical
    /// or the background domain (as `stop` checks).
    pub(super) fn launchd_status(&self, component: Component) -> Result<(bool, bool)> {
        let mut running = false;
        for target in self.launchd_targets(component) {
            if self
                .launchd_job(&target)?
                .is_some_and(|text| text.contains(RUNNING))
            {
                running = true;
                break;
            }
        }
        Ok((self.file(component).is_file(), running))
    }
}

/// The program a property list starts: the first string of its `ProgramArguments`.
fn agent_program(plist: &str) -> Option<String> {
    let (_, after) = plist.split_once("<key>ProgramArguments</key>")?;
    let (_, after) = after.split_once("<string>")?;
    let (program, _) = after.split_once("</string>")?;
    Some(xml_unescape(program))
}

#[cfg(test)]
mod tests {
    use super::agent_program;
    use crate::{definition::sample, render::render, system::System};

    #[test]
    fn the_program_is_read_back_from_the_property_list_as_it_was_written() {
        let mut definition = sample("com.soyeht.next.test.engine");
        assert_eq!(
            agent_program(&render(System::Macos, &definition).unwrap()).as_deref(),
            Some("/opt/next/soyeht-engine")
        );
        definition.program = "/Apps/A & B <next>/soyeht-engine".into();
        assert_eq!(
            agent_program(&render(System::Macos, &definition).unwrap()).as_deref(),
            Some("/Apps/A & B <next>/soyeht-engine")
        );
        assert_eq!(agent_program("<plist></plist>"), None);
    }
}
