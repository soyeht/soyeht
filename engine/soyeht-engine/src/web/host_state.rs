use crate::{
    core::{Core, write_pane},
    errors::{self, Result},
};
use serde_json::Value;
use soyeht_protocol::{
    PaneMode, WebConsoleCountsEvent, WebHostConsoleCountsParams, WebHostConsoleCountsResult,
    WebHostNavigatedParams, WebHostNavigatedResult, event, method,
};
use soyeht_web::NormalizedUrl;

impl Core {
    pub(crate) fn web_host_update(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Value> {
        self.require_web_host(connection)?;
        match method {
            method::WEB_HOST_NAVIGATED => self.web_host_navigated(connection, params),
            method::WEB_HOST_CONSOLE_COUNTS => self.web_host_console_counts(params),
            _ => Err(errors::internal("Unknown web host update")),
        }
    }

    fn web_host_navigated(&mut self, connection: &str, params: &Value) -> Result<Value> {
        let request: WebHostNavigatedParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid web navigation update"))?;
        let url = NormalizedUrl::parse(&request.url)?;
        let generation = request
            .navigation_generation
            .parse::<u32>()
            .ok()
            .filter(|generation| *generation > 0)
            .ok_or_else(|| errors::invalid("Invalid web navigation generation"))?;
        let mut saved = self.live_web_pane(&request.pane_id)?.clone();
        // A pane that holds a project page stays on its page's origin: a host that reports another
        // address (the page navigated away where the host did not stop it) is not believed.
        if saved.pane.project_path.is_some()
            && !saved
                .pane
                .url
                .as_deref()
                .is_some_and(|page| soyeht_protocol::web::same_origin(page, url.as_str()))
        {
            return Err(soyeht_web::Error::ProjectPageOrigin.into());
        }
        if generation < saved.pane.generation {
            return Err(errors::invalid("Web navigation generation moved backwards"));
        }
        let had_url = saved.pane.url.is_some();
        let old_host = saved
            .pane
            .url
            .as_deref()
            .and_then(|value| {
                // ignored: an unparseable stored URL has no host for site matching.
                NormalizedUrl::parse(value).ok()
            })
            .map(|value| value.host().to_owned());
        saved.pane.generation = generation;
        saved.pane.url = Some(url.as_str().into());
        saved.pane.title = Some(request.title.clone());
        if saved.pane.incognito != Some(true)
            && saved.pane.project_path.is_none()
            && saved.pane.web_session != Some(soyeht_protocol::WebSessionState::PermissionRequired)
            && old_host.as_deref() != Some(url.host())
        {
            saved.pane.web_session = Some(self.site_session(&saved.pane.workspace_id, url.host())?);
        }
        let result = serde_json::to_value(WebHostNavigatedResult { accepted: true })
            .map_err(|_| errors::internal("Web navigation update result serialization failed"))?;
        let event = serde_json::json!({
            "paneId": saved.pane.pane_id,
            "navigationGeneration": generation.to_string(),
            "url": url.as_str(),
            "title": request.title,
        });
        let mut events = vec![(event::WEB_NAVIGATED.into(), event)];
        if saved.pane.web_session != self.live_web_pane(&request.pane_id)?.pane.web_session {
            events.push(crate::model::pane_updated(&saved.pane)?);
        }
        let mutation = self.mutate(connection, method::WEB_HOST_NAVIGATED, params, |change| {
            write_pane(change, &saved)?;
            Ok((result, events))
        })?;
        if !mutation.repeated {
            self.live_web_pane_mut(&request.pane_id)?.stored = saved;
            // The page before may still report, a new title for one: its navigation is the old one.
            if self.clients.get(connection).is_some_and(|client| {
                client
                    .web_destinations
                    .get(&request.pane_id)
                    .is_some_and(|going| generation > going.generation || !had_url)
            }) {
                self.forget_web_destination(&request.pane_id);
            }
        }
        Ok(mutation.result)
    }

    fn web_host_console_counts(&mut self, params: &Value) -> Result<Value> {
        let request: WebHostConsoleCountsParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid web console count update"))?;
        self.live_web_pane(&request.pane_id)?;
        let result = serde_json::to_value(WebHostConsoleCountsResult { accepted: true })
            .map_err(|_| errors::internal("Web console count result serialization failed"))?;
        let event = serde_json::to_value(WebConsoleCountsEvent {
            pane_id: request.pane_id,
            warnings: request.warnings,
            errors: request.errors,
        })
        .map_err(|_| errors::internal("Web console count event serialization failed"))?;
        self.transient_event(event::WEB_CONSOLE_COUNTS, event)?;
        Ok(result)
    }

    fn require_web_host(&self, connection: &str) -> Result<()> {
        if self.clients.get(connection).is_some_and(|client| {
            client.web_host && client.actor.is_some() && !client.outbox.is_closed()
        }) {
            Ok(())
        } else {
            Err(errors::unauthorized("Web host capability required"))
        }
    }

    fn live_web_pane(&self, pane_id: &str) -> Result<&crate::model::StoredPane> {
        self.panes
            .get(pane_id)
            .filter(|running| !running.stored.closed && running.stored.pane.mode == PaneMode::Web)
            .map(|running| &running.stored)
            .ok_or_else(|| errors::not_found("Web pane not found"))
    }

    fn live_web_pane_mut(&mut self, pane_id: &str) -> Result<&mut crate::model::RunningPane> {
        self.panes
            .get_mut(pane_id)
            .filter(|running| !running.stored.closed && running.stored.pane.mode == PaneMode::Web)
            .ok_or_else(|| errors::internal("Web pane disappeared after its update committed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outbox;
    use crate::web::test_support::{
        connect_local, create_workspace, next_json, reply, request, temp_root,
    };
    use serde_json::json;
    use soyeht_protocol::ErrorKind;
    use std::path::Path;

    async fn connect(core: &mut Core, name: &str, host: bool) -> (String, outbox::Receiver) {
        let capabilities = if host { json!(["web_host"]) } else { json!([]) };
        connect_local(core, name, capabilities).await
    }

    fn workspace_and_pane(core: &mut Core, connection: &str, root: &Path) -> String {
        let workspace = create_workspace(core, connection, root);
        reply(
            core,
            connection,
            request(
                3,
                "web.open",
                json!({"workspaceId":workspace,"url":"example.invalid",
                    "idempotencyKey":"open"}),
            ),
        )["paneId"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[tokio::test]
    async fn the_web_host_receives_its_welcome_before_any_web_command() {
        let root = temp_root();
        let mut core = Core::open(&root).unwrap();
        let (caller, _) = connect(&mut core, "caller", false).await;
        let pane = workspace_and_pane(&mut core, &caller, &root);
        // The host's `hello`, then a page asked of it the moment it is the host. Nothing waits for the
        // reply to reach the connection: the server sends replies after it has left the Core lock.
        let (sender, mut host) = outbox::channel();
        let connection = core.connect(true, false, sender).unwrap();
        assert_eq!(next_json(&mut host).await["method"], "auth.challenge");
        let hello = request(
            1,
            "hello",
            json!({"client":"host","clientVersion":"1","protocolVersion":1,
                "capabilities":["web_host"]}),
        );
        assert!(matches!(
            core.dispatch(&connection, hello),
            Ok(crate::dispatch::Outcome::Queued)
        ));
        let navigate = json!({"paneId":pane,"url":"localhost:5173","idempotencyKey":"n"});
        assert!(matches!(
            core.dispatch(&caller, request(4, "web.navigate", navigate)),
            Ok(crate::dispatch::Outcome::Queued)
        ));
        let welcome = next_json(&mut host).await;
        assert_eq!(welcome["id"], 1);
        assert_eq!(welcome["result"]["role"], "human_local");
        assert_eq!(next_json(&mut host).await["method"], "web.command");
    }

    #[tokio::test]
    async fn only_the_host_updates_durable_navigation_and_restart_state() {
        let root = temp_root();
        let mut core = Core::open(&root).unwrap();
        let (host, _host_receiver) = connect(&mut core, "host", true).await;
        let (viewer, _viewer_receiver) = connect(&mut core, "viewer", false).await;
        let pane = workspace_and_pane(&mut core, &viewer, &root);
        let params = json!({"paneId":pane,"navigationGeneration":"2",
            "url":"localhost:4173","title":"Local app","idempotencyKey":"navigated"});
        let Err(error) = core.dispatch(&viewer, request(4, "web.host.navigated", params.clone()))
        else {
            panic!("a non-host update should fail")
        };
        assert_eq!(errors::kind(&error), ErrorKind::Unauthorized);
        let result = reply(
            &mut core,
            &host,
            request(5, "web.host.navigated", params.clone()),
        );
        assert_eq!(result, json!({"accepted":true}));
        assert_eq!(
            reply(&mut core, &host, request(6, "web.host.navigated", params)),
            result
        );
        let Err(error) = core.dispatch(
            &host,
            request(
                7,
                "web.host.navigated",
                json!({"paneId":pane,"navigationGeneration":"1",
                    "url":"https://stale.invalid/","title":"Stale",
                    "idempotencyKey":"stale-navigation"}),
            ),
        ) else {
            panic!("an older navigation generation should fail")
        };
        assert_eq!(errors::kind(&error), ErrorKind::InvalidParams);
        assert_eq!(core.panes[&pane].stored.pane.generation, 2);
        assert_eq!(
            core.panes[&pane].stored.pane.url.as_deref(),
            Some("http://localhost:4173/")
        );
        assert_eq!(
            core.store
                .replay(0)
                .unwrap()
                .1
                .iter()
                .filter(|event| event.method == "web.navigated")
                .count(),
            1
        );
        drop(core);
        let restored = Core::open(&root).unwrap();
        assert_eq!(
            restored.panes[&pane].stored.pane.title.as_deref(),
            Some("Local app")
        );
        assert_eq!(restored.panes[&pane].stored.pane.generation, 2);
        crate::test_paths::remove_after(restored, root);
    }

    #[tokio::test]
    async fn console_counts_are_host_only_live_only_and_write_nothing_durable() {
        let root = temp_root();
        let mut core = Core::open(&root).unwrap();
        let (host, _host_receiver) = connect(&mut core, "host", true).await;
        let (viewer, mut viewer_receiver) = connect(&mut core, "viewer", false).await;
        let pane = workspace_and_pane(&mut core, &viewer, &root);
        core.clients.get_mut(&viewer).unwrap().events = true;
        let changes_before = core.store.change_counter();
        let params = json!({"paneId":pane,"warnings":2,"errors":1,
            "idempotencyKey":"console"});
        assert_eq!(
            reply(
                &mut core,
                &host,
                request(4, "web.host.console_counts", params.clone()),
            ),
            json!({"accepted":true})
        );
        let event = next_json(&mut viewer_receiver).await;
        assert_eq!(event["method"], "web.console_counts");
        assert!(event["params"].get("eventId").is_none());
        assert_eq!(event["params"]["warnings"], 2);
        assert_eq!(core.store.change_counter(), changes_before);
        let scope = core.clients[&host].scope.clone();
        assert!(
            core.store
                .idempotency_receipt(&scope, "console")
                .unwrap()
                .is_none()
        );
        assert!(
            core.store
                .replay(0)
                .unwrap()
                .1
                .iter()
                .all(|event| event.method != "web.console_counts")
        );
        crate::test_paths::remove_after(core, root);
    }
}
