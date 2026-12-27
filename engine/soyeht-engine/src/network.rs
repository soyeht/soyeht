use crate::streak::Streak;
use crate::{
    core_lock::{self, Shared},
    errors::Result,
};
use soyeht_platform::log::{Failure as _, Line};
use soyeht_protocol::{EngineReachability, EngineReachabilityReason};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use tokio::{net::TcpListener, task::JoinHandle};

#[cfg(unix)]
#[path = "network/unix.rs"]
mod system;
#[cfg(windows)]
#[path = "network/windows.rs"]
mod system;

/// Listeners may bind loopback and tailnet ranges only: never LAN, public or wildcard. The rule is
/// the one a pairing link follows (`soyeht_protocol::pairing_link`).
pub use soyeht_protocol::pairing_link::permitted_address;

fn is_windows_tailscale_name(name: &str) -> bool {
    let prefix = "tailscale";
    if name.len() < prefix.len() || !name.is_char_boundary(prefix.len()) {
        return false;
    }
    let (head, tail) = name.split_at(prefix.len());
    if !head.eq_ignore_ascii_case(prefix) {
        return false;
    }
    tail.is_empty()
        || tail
            .strip_prefix(' ')
            .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

fn is_tailscale_ipv6(address: IpAddr) -> bool {
    matches!(address, IpAddr::V6(v6) if v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0])
}

fn is_tailnet_interface(name: &str, address: IpAddr) -> bool {
    // macOS names the tailnet tunnel `utunN`, Linux's tailscaled names it `tailscale0`, and the
    // Windows adapter is called `Tailscale` or `Tailscale N`.
    let tunnel = name == "tailscale0"
        || is_windows_tailscale_name(name)
        || name
            .strip_prefix("utun")
            .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()));
    tunnel && !address.is_loopback() && permitted_address(address)
}

/// Picks tailnet addresses from the machine's interface list. When any tailnet interface holds an
/// address in Tailscale's own IPv6 range (`fd7a:115c:a1e0::/48`), only interfaces that hold one
/// count, excluding other VPN tunnels that also use `100.64.0.0/10`.
fn select_tailnet_addresses(interfaces: &[(String, IpAddr)]) -> Vec<IpAddr> {
    let candidates: Vec<(&str, IpAddr)> = interfaces
        .iter()
        .filter(|(name, address)| is_tailnet_interface(name, *address))
        .map(|(name, address)| (name.as_str(), *address))
        .collect();
    let confirmed: BTreeSet<&str> = candidates
        .iter()
        .filter(|(_, address)| is_tailscale_ipv6(*address))
        .map(|(name, _)| *name)
        .collect();
    candidates
        .into_iter()
        .filter(|(name, _)| confirmed.is_empty() || confirmed.contains(name))
        .map(|(_, address)| address)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Listens on `address`; on Windows no other program can bind the same address and port.
pub(crate) fn listen(address: SocketAddr) -> io::Result<TcpListener> {
    let listener = soyeht_platform::net::listen(address)?;
    listener.set_nonblocking(true)?;
    TcpListener::from_std(listener)
}

/// Binds the fixed TCP listeners. With `optional` (the profile's defaults, not `--listen`), an
/// address already in use is logged once and skipped so a second account's engine still runs.
pub(crate) fn bind_fixed(addrs: &[SocketAddr], optional: bool) -> io::Result<Vec<TcpListener>> {
    let mut log: Log = Box::new(|line| line.emit());
    bind_with(addrs, optional, &mut log)
}

fn bind_with(addrs: &[SocketAddr], optional: bool, log: &mut Log) -> io::Result<Vec<TcpListener>> {
    let mut listeners = Vec::with_capacity(addrs.len());
    for &address in addrs {
        match listen(address) {
            Ok(listener) => listeners.push(listener),
            Err(error) if optional && error.kind() == io::ErrorKind::AddrInUse => {
                log(Line::new("engine.loopback_listen_failed")
                    .field("family", family(address.ip()))
                    .field("error", error.failure_kind()));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(listeners)
}

/// Every address of every interface of this machine, read now (ADR 0164): the addresses a program
/// of this computer can bind as the source of a connection.
pub fn local_addresses() -> io::Result<Vec<IpAddr>> {
    Ok(system::addresses(false)?
        .into_iter()
        .map(|(_, address)| address.to_canonical())
        .collect())
}

pub fn tailnet_addresses() -> io::Result<Vec<IpAddr>> {
    Ok(select_tailnet_addresses(&system::addresses(true)?))
}

/// How often the engine looks for tailnet addresses (ADR 0078).
pub const TAILNET_LOOKUP_PERIOD: Duration = Duration::from_secs(2);

pub fn reachable() -> EngineReachability {
    EngineReachability {
        remote: true,
        reason: None,
    }
}

pub fn unreachable(reason: EngineReachabilityReason) -> EngineReachability {
    EngineReachability {
        remote: false,
        reason: Some(reason),
    }
}

/// Nothing but loopback listens: the state before any listener starts.
pub fn loopback_only() -> EngineReachability {
    unreachable(EngineReachabilityReason::LoopbackOnly)
}

/// Reachability of the fixed listener set given with `--listen`.
pub fn fixed_reachability(listen: &[SocketAddr]) -> EngineReachability {
    if listen.iter().any(|address| !address.ip().is_loopback()) {
        reachable()
    } else {
        loopback_only()
    }
}

/// What clients see after a lookup changed it.
#[derive(Debug, Clone, PartialEq)]
pub struct TailnetUpdate {
    pub reachability: EngineReachability,
    /// The address devices should dial; `None` while only loopback listens.
    pub pair_address: Option<SocketAddr>,
}

pub type Lookup = Box<dyn FnMut() -> io::Result<Vec<IpAddr>> + Send>;
pub type Serve = Box<dyn FnMut(TcpListener) -> JoinHandle<io::Result<()>> + Send>;
pub type Log = Box<dyn FnMut(Line) + Send>;

/// Tailnet listeners that follow the interface addresses without an engine restart:
/// a listener starts when its address appears and stops when the address goes away.
pub struct TailnetListeners {
    port: u16,
    lookup: Lookup,
    serve: Serve,
    log: Log,
    active: BTreeMap<IpAddr, (SocketAddr, JoinHandle<io::Result<()>>)>,
    /// The addresses that could not be bound, and whether another program holds the port.
    refused: BTreeMap<IpAddr, bool>,
    lookup_failure: Streak,
    reported: Option<TailnetUpdate>,
}

impl TailnetListeners {
    pub fn new(port: u16, lookup: Lookup, serve: Serve, log: Log) -> Self {
        Self {
            port,
            lookup,
            serve,
            log,
            active: BTreeMap::new(),
            refused: BTreeMap::new(),
            lookup_failure: Streak::once(),
            reported: None,
        }
    }

    pub fn system(port: u16, serve: Serve) -> Self {
        Self::new(
            port,
            Box::new(tailnet_addresses),
            serve,
            Box::new(|line| line.emit()),
        )
    }

    /// Looks the tailnet up once and starts or stops listeners to match. Returns an
    /// update only when reachability or the pairing address changed.
    pub async fn refresh(&mut self) -> Option<TailnetUpdate> {
        self.reap_stopped().await;
        let lookup_failed = match (self.lookup)() {
            Ok(addresses) => {
                self.lookup_failure.succeed();
                self.follow(addresses.into_iter().collect()).await;
                false
            }
            Err(error) => {
                // A failed enumeration is not evidence that an interface went away,
                // so running listeners stay up; the failure is logged once per streak.
                let kind = error.failure_kind();
                if self.lookup_failure.fail(&kind) {
                    (self.log)(
                        Line::new("engine.tailnet_lookup_failed")
                            .field("error", kind)
                            .field("retrySec", TAILNET_LOOKUP_PERIOD.as_secs()),
                    );
                }
                true
            }
        };
        let reachability = if !self.active.is_empty() {
            reachable()
        } else if lookup_failed {
            unreachable(EngineReachabilityReason::TailnetLookupFailed)
        } else if self.refused.values().any(|in_use| *in_use) {
            // The person can act on this one: another program has the port Soyeht listens on.
            unreachable(EngineReachabilityReason::TailnetPortInUse)
        } else if !self.refused.is_empty() {
            unreachable(EngineReachabilityReason::TailnetListenFailed)
        } else {
            unreachable(EngineReachabilityReason::TailnetAddressNotFound)
        };
        let update = TailnetUpdate {
            pair_address: self
                .active
                .values()
                .next_back()
                .map(|(address, _)| *address),
            reachability,
        };
        if self.reported.as_ref() == Some(&update) {
            return None;
        }
        if self.reported.as_ref().map(|old| &old.reachability) != Some(&update.reachability) {
            (self.log)(reachability_event(&update.reachability, self.active.len()));
        }
        self.reported = Some(update.clone());
        Some(update)
    }

    /// Refreshes forever, handing each change to `apply`.
    pub async fn run(mut self, mut apply: impl FnMut(TailnetUpdate) -> Result<()>) -> Result<()> {
        let mut interval = tokio::time::interval(TAILNET_LOOKUP_PERIOD);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            if let Some(update) = self.refresh().await {
                apply(update)?;
            }
        }
    }

    async fn follow(&mut self, wanted: BTreeSet<IpAddr>) {
        let wanted: BTreeSet<_> = wanted
            .into_iter()
            .filter(|ip| permitted_address(*ip))
            .collect();
        self.active.retain(|ip, (_, task)| {
            let keep = wanted.contains(ip);
            if !keep {
                task.abort();
            }
            keep
        });
        self.refused.retain(|ip, _| wanted.contains(ip));
        for ip in wanted {
            if self.active.contains_key(&ip) {
                continue;
            }
            let bound = match listen(SocketAddr::new(ip, self.port)) {
                Ok(listener) => listener.local_addr().map(|address| (address, listener)),
                Err(error) => Err(error),
            };
            match bound {
                Ok((address, listener)) => {
                    self.refused.remove(&ip);
                    self.active.insert(ip, (address, (self.serve)(listener)));
                }
                // Retried on every lookup; logged once until the address binds or goes.
                Err(error) => {
                    let in_use = error.kind() == io::ErrorKind::AddrInUse;
                    if self.refused.insert(ip, in_use).is_none() {
                        (self.log)(
                            Line::new("engine.tailnet_listen_failed")
                                .field("family", family(ip))
                                .field("error", error.failure_kind()),
                        );
                    }
                }
            }
        }
    }

    async fn reap_stopped(&mut self) {
        let stopped: Vec<IpAddr> = self
            .active
            .iter()
            .filter(|(_, (_, task))| task.is_finished())
            .map(|(ip, _)| *ip)
            .collect();
        for ip in stopped {
            let Some((_, task)) = self.active.remove(&ip) else {
                continue;
            };
            let error = match task.await {
                Ok(Ok(())) => "Stopped".to_string(),
                Ok(Err(error)) => error.failure_kind(),
                Err(join) if join.is_panic() => "Panicked".to_string(),
                // ignored: the log line below names the reason: the task was cancelled.
                Err(_) => "Cancelled".to_string(),
            };
            // The next lookup binds the address again if it is still present.
            (self.log)(
                Line::new("engine.tailnet_listener_stopped")
                    .field("family", family(ip))
                    .field("error", error),
            );
        }
    }
}

/// Shows the address a listener bound as the one a device pairs with, unless a loopback one would
/// replace an address that already faces the network.
pub(crate) async fn update_pair_address(shared: &Shared, address: SocketAddr) -> Result<()> {
    core_lock::with(shared, "pair_address", move |state| {
        if !address.ip().is_loopback() || state.pairing.address.starts_with("127.") {
            state.pairing.address = address.to_string();
        }
        Ok(())
    })
    .await
}

/// Applies the first lookup before any client connects, so the first `engine.status` and
/// pairing link are already right, and returns the task that keeps following the tailnet.
pub(crate) async fn follow_tailnet(
    mut tailnet: TailnetListeners,
    core: Shared,
) -> Result<impl Future<Output = Result<()>> + Send + use<>> {
    // In memory only and held for an instant, so an async task may take it directly.
    let loopback = core_lock::lock(&core, "tailnet")?.pairing.address.clone();
    let apply = move |update| core_lock::lock(&core, "tailnet")?.apply_tailnet(update, &loopback);
    if let Some(update) = tailnet.refresh().await {
        apply(update)?;
    }
    Ok(tailnet.run(apply))
}

impl Drop for TailnetListeners {
    fn drop(&mut self) {
        for (_, task) in self.active.values() {
            task.abort();
        }
    }
}

fn reachability_event(reachability: &EngineReachability, listeners: usize) -> Line {
    match &reachability.reason {
        None => Line::new("engine.tailnet_reachable").field("listeners", listeners),
        Some(reason) => Line::new("engine.tailnet_unreachable")
            .field("reason", crate::errors::wire_name(reason))
            .field(
                "detail",
                "Not reachable from your devices; local clients keep loopback",
            )
            .field("retrySec", TAILNET_LOOKUP_PERIOD.as_secs()),
    }
}

fn family(ip: IpAddr) -> &'static str {
    if ip.is_ipv4() { "ipv4" } else { "ipv6" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    };

    type Script = Arc<Mutex<VecDeque<io::Result<Vec<IpAddr>>>>>;

    fn scripted(script: &Script) -> Lookup {
        let script = Arc::clone(script);
        Box::new(move || {
            script
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Ok(vec![]))
        })
    }

    fn accepting() -> Serve {
        Box::new(|listener: TcpListener| {
            tokio::spawn(async move {
                loop {
                    drop(listener.accept().await?);
                }
            })
        })
    }

    fn recorder() -> (Log, Arc<Mutex<Vec<Value>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        (
            Box::new(move |line| {
                sink.lock()
                    .unwrap()
                    .push(serde_json::from_str(&line.json()).unwrap())
            }),
            events,
        )
    }

    fn names(events: &Arc<Mutex<Vec<Value>>>) -> Vec<String> {
        events
            .lock()
            .unwrap()
            .iter()
            .map(|event| event["event"].as_str().unwrap().to_string())
            .collect()
    }

    #[tokio::test]
    async fn missing_tailnet_is_reported_and_a_late_address_starts_listening_without_restart() {
        let late: IpAddr = "::1".parse().unwrap();
        let script: Script = Arc::new(Mutex::new(VecDeque::from([
            Err(io::Error::from(io::ErrorKind::Interrupted)),
            Err(io::Error::from(io::ErrorKind::Interrupted)),
            Ok(vec![]),
            Ok(vec![]),
            Ok(vec![late]),
            Ok(vec![late]),
            Ok(vec![]),
        ])));
        let (log, events) = recorder();
        let mut tailnet = TailnetListeners::new(0, scripted(&script), accepting(), log);

        let failed = tailnet.refresh().await.unwrap();
        assert_eq!(
            failed.reachability,
            unreachable(EngineReachabilityReason::TailnetLookupFailed)
        );
        assert_eq!(failed.pair_address, None);
        assert_eq!(
            tailnet.refresh().await,
            None,
            "a repeated state is not re-announced"
        );

        let missing = tailnet.refresh().await.unwrap();
        assert_eq!(
            missing.reachability,
            unreachable(EngineReachabilityReason::TailnetAddressNotFound)
        );
        assert_eq!(tailnet.refresh().await, None);

        let found = tailnet.refresh().await.unwrap();
        assert_eq!(found.reachability, reachable());
        let address = found.pair_address.unwrap();
        assert_eq!(address.ip(), late);
        tokio::net::TcpStream::connect(address).await.unwrap();
        assert_eq!(tailnet.refresh().await, None);

        let gone = tailnet.refresh().await.unwrap();
        assert_eq!(
            gone.reachability,
            unreachable(EngineReachabilityReason::TailnetAddressNotFound)
        );
        assert_eq!(
            names(&events),
            [
                "engine.tailnet_lookup_failed",
                "engine.tailnet_unreachable",
                "engine.tailnet_unreachable",
                "engine.tailnet_reachable",
                "engine.tailnet_unreachable",
            ]
        );
        let logged = events.lock().unwrap();
        assert_eq!(logged[1]["reason"], "tailnet_lookup_failed");
        assert_eq!(logged[2]["reason"], "tailnet_address_not_found");
        assert_eq!(logged[3]["listeners"], "1");
        let text = serde_json::to_string(&*logged).unwrap();
        assert!(!text.contains("::1"), "logs never carry addresses: {text}");
    }

    /// An interface that is made again with the same name and address (the daemon restarted or was
    /// upgraded) changes nothing the follower sees, and its listener, bound by address alone,
    /// still takes the connections (ADR 0164).
    #[tokio::test]
    async fn an_interface_made_again_with_the_same_address_keeps_its_listener_taking_connections() {
        let address: IpAddr = "127.0.0.1".parse().unwrap();
        let script: Script = Arc::new(Mutex::new(VecDeque::from([
            Ok(vec![address]),
            // The interface is gone for a moment and back, as a lookup that fails and one that
            // answers again with the same address.
            Err(io::Error::from(io::ErrorKind::Interrupted)),
            Ok(vec![address]),
            Ok(vec![address]),
        ])));
        let (log, _events) = recorder();
        let mut tailnet = TailnetListeners::new(0, scripted(&script), accepting(), log);
        let found = tailnet.refresh().await.unwrap();
        let bound = found.pair_address.unwrap();
        for _ in 0..3 {
            tailnet.refresh().await;
            assert!(
                tokio::net::TcpStream::connect(bound).await.is_ok(),
                "the listener stopped taking connections"
            );
        }
    }

    #[tokio::test]
    async fn lookup_errors_keep_running_listeners_and_bind_failures_are_reported_once() {
        let local: IpAddr = "::1".parse().unwrap();
        let public: IpAddr = "8.8.8.8".parse().unwrap();
        let script: Script = Arc::new(Mutex::new(VecDeque::from([
            Ok(vec![local, public]),
            Err(io::Error::from(io::ErrorKind::Interrupted)),
        ])));
        let (log, events) = recorder();
        let mut tailnet = TailnetListeners::new(0, scripted(&script), accepting(), log);
        let up = tailnet.refresh().await.unwrap();
        assert_eq!(up.reachability, reachable());
        assert_eq!(
            up.pair_address.unwrap().ip(),
            local,
            "public addresses are never bound"
        );
        assert_eq!(
            tailnet.refresh().await,
            None,
            "a lookup error keeps the listener"
        );
        tokio::net::TcpStream::connect(up.pair_address.unwrap())
            .await
            .unwrap();
        assert_eq!(
            names(&events),
            ["engine.tailnet_reachable", "engine.tailnet_lookup_failed"]
        );

        let occupied = std::net::TcpListener::bind("[::1]:0").unwrap();
        let port = occupied.local_addr().unwrap().port();
        let script: Script = Arc::new(Mutex::new(VecDeque::from([
            Ok(vec![local]),
            Ok(vec![local]),
        ])));
        let (log, events) = recorder();
        let mut tailnet = TailnetListeners::new(port, scripted(&script), accepting(), log);
        let refused = tailnet.refresh().await.unwrap();
        // The port is held by another program: the person is told that, not only that it failed.
        assert_eq!(
            refused.reachability,
            unreachable(EngineReachabilityReason::TailnetPortInUse)
        );
        assert_eq!(tailnet.refresh().await, None);
        assert_eq!(
            names(&events),
            ["engine.tailnet_listen_failed", "engine.tailnet_unreachable"]
        );
        assert_eq!(events.lock().unwrap()[0]["error"], "AddrInUse");
    }

    /// A bind that fails for any other reason stays the general failure.
    #[tokio::test]
    async fn a_bind_that_fails_for_another_reason_is_not_reported_as_a_port_in_use() {
        // A tailnet address (so `permitted_address` allows it) that no host is given: Tailscale
        // assigns addresses with a node part, never `::1`, so the bind cannot succeed or find the
        // port in use on any machine.
        let absent: IpAddr = "fd7a:115c:a1e0::1".parse().unwrap();
        let script: Script = Arc::new(Mutex::new(VecDeque::from([Ok(vec![absent])])));
        let (log, _) = recorder();
        let mut tailnet = TailnetListeners::new(0, scripted(&script), accepting(), log);
        let update = tailnet.refresh().await.unwrap();
        assert_eq!(
            update.reachability,
            unreachable(EngineReachabilityReason::TailnetListenFailed)
        );
    }

    #[tokio::test]
    async fn a_listener_that_ended_with_an_error_is_reaped_and_bound_again() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let local: IpAddr = "::1".parse().unwrap();
        let script: Script = Arc::new(Mutex::new((0..3).map(|_| Ok(vec![local])).collect()));
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        // The first listener's task ends with the error an accept loop gives up on (`accept_loop`);
        // the second serves.
        let serve: Serve = Box::new(move |listener: TcpListener| {
            let first = counted.fetch_add(1, Ordering::SeqCst) == 0;
            tokio::spawn(async move {
                if first {
                    drop(listener);
                    return Err(io::Error::from(io::ErrorKind::NotConnected));
                }
                loop {
                    drop(listener.accept().await?);
                }
            })
        });
        let (log, events) = recorder();
        let mut tailnet = TailnetListeners::new(0, scripted(&script), serve, log);
        assert_eq!(tailnet.refresh().await.unwrap().reachability, reachable());
        while !tailnet.active.values().all(|(_, task)| task.is_finished()) {
            tokio::task::yield_now().await;
        }

        // The next lookup reaps it, says why, and binds the address again.
        let again = tailnet.refresh().await;
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(tailnet.active.len(), 1);
        assert!(tailnet.active.values().all(|(_, task)| !task.is_finished()));
        assert!(again.is_none_or(|update| update.reachability == reachable()));
        let logged = events.lock().unwrap();
        let stopped: Vec<_> = logged
            .iter()
            .filter(|event| event["event"] == "engine.tailnet_listener_stopped")
            .collect();
        assert_eq!(stopped.len(), 1, "{logged:?}");
        assert_eq!(stopped[0]["error"], "NotConnected");
    }

    #[test]
    fn fixed_listeners_report_loopback_only() {
        let loopback: SocketAddr = "127.0.0.1:1".parse().unwrap();
        let tailnet: SocketAddr = "100.80.1.2:1".parse().unwrap();
        assert_eq!(
            fixed_reachability(&[loopback]),
            unreachable(EngineReachabilityReason::LoopbackOnly)
        );
        assert_eq!(fixed_reachability(&[loopback, tailnet]), reachable());
    }

    #[test]
    fn listener_refuses_public_lan_and_wildcard_addresses() {
        for ip in ["0.0.0.0", "::", "192.168.1.10", "8.8.8.8", "100.128.0.1"] {
            assert!(!permitted_address(ip.parse().unwrap()));
        }
        for ip in [
            "127.0.0.1",
            "::1",
            "100.64.0.1",
            "100.127.255.254",
            "fd7a:115c:a1e0::1",
        ] {
            assert!(permitted_address(ip.parse().unwrap()));
        }
    }

    #[test]
    fn physical_interfaces_and_unrelated_tunnels_are_excluded() {
        assert!(!is_tailnet_interface("en0", "100.80.1.2".parse().unwrap()));
        assert!(!is_tailnet_interface(
            "utun0",
            "192.168.1.2".parse().unwrap()
        ));
        assert!(!is_tailnet_interface("utun0", "127.0.0.1".parse().unwrap()));
        assert!(!is_tailnet_interface(
            "utun-name",
            "100.80.1.2".parse().unwrap()
        ));
        assert!(is_tailnet_interface("utun7", "100.80.1.2".parse().unwrap()));
        assert!(is_tailnet_interface(
            "tailscale0",
            "100.80.1.2".parse().unwrap()
        ));
        assert!(!is_tailnet_interface(
            "tailscale1",
            "100.80.1.2".parse().unwrap()
        ));
        assert!(is_tailnet_interface(
            "utun7",
            "fd7a:115c:a1e0::2".parse().unwrap()
        ));
    }

    #[test]
    fn windows_tailscale_numbered_adapters_are_accepted_in_any_case() {
        let ip: IpAddr = "100.80.1.2".parse().unwrap();
        for accepted in ["Tailscale", "tailscale", "Tailscale 2", "TAILSCALE 12"] {
            assert!(is_tailnet_interface(accepted, ip), "{accepted}");
        }
        for rejected in [
            "Tailscale ",
            "Tailscale  2",
            "Tailscale 2a",
            "Tailscale2",
            "Tailscale VPN",
        ] {
            assert!(!is_tailnet_interface(rejected, ip), "{rejected}");
        }
    }

    #[test]
    fn tailscale_ipv6_excludes_other_vpn_tunnels_using_cgnat() {
        let other_vpn: IpAddr = "100.64.1.2".parse().unwrap();
        let ts_v4: IpAddr = "100.80.1.2".parse().unwrap();
        let ts_v6: IpAddr = "fd7a:115c:a1e0::2".parse().unwrap();
        let listed = |pairs: &[(&str, IpAddr)]| -> Vec<(String, IpAddr)> {
            pairs.iter().map(|(n, ip)| ((*n).to_owned(), *ip)).collect()
        };

        assert_eq!(
            select_tailnet_addresses(&listed(&[
                ("utun5", other_vpn),
                ("utun7", ts_v4),
                ("utun7", ts_v6),
            ])),
            vec![ts_v4, ts_v6]
        );
        assert_eq!(
            select_tailnet_addresses(&listed(&[("utun5", other_vpn), ("utun7", ts_v4)])),
            vec![other_vpn, ts_v4]
        );
        assert_eq!(
            select_tailnet_addresses(&listed(&[("en0", ts_v6), ("utun7", ts_v4)])),
            vec![ts_v4]
        );
    }

    #[tokio::test]
    async fn profile_fixed_listener_skips_addr_in_use_once_and_explicit_listen_still_fails() {
        let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let taken = occupied.local_addr().unwrap();
        let (mut log, events) = recorder();
        assert!(bind_with(&[taken], true, &mut log).unwrap().is_empty());
        {
            let logged = events.lock().unwrap();
            assert_eq!(logged.len(), 1);
            assert_eq!(logged[0]["event"], "engine.loopback_listen_failed");
            assert_eq!(logged[0]["error"], "AddrInUse");
            assert!(!logged[0].to_string().contains(&taken.port().to_string()));
        }
        // Any other bind error still ends the engine.
        let absent: SocketAddr = "[fd7a:115c:a1e0::1]:0".parse().unwrap();
        assert!(bind_with(&[absent], true, &mut log).is_err());
        // An explicit `--listen` address on a taken port still fails and logs nothing.
        let refused = bind_with(&[taken], false, &mut log).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AddrInUse);
        assert_eq!(events.lock().unwrap().len(), 1);
    }
}
