//! A scripted [`Host`]: recorded responses in, every call logged out. No test touches the
//! network, the keychain, a browser or a real provider process.
#![allow(dead_code)]

use soyeht_protocol::UsageProvider;
use soyeht_usage::host::{
    CookieJar, CookieRead, FileRead, Host, HttpRequest, HttpResult, LocalUsageRead, Platform,
    RpcCall, RpcRequest, RpcRun, SecretRead, StoredCredential, TerminalDriver, TerminalRequest,
    TerminalRun, TerminalStep,
};
use soyeht_usage::{Planner, ReadHints, RefreshOutcome, Trigger};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
    sync::Mutex,
    time::Duration,
};

pub const HOME: &str = "/home/tester";
pub const TEMP: &str = "/tmp/scratch";

#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    Http {
        url: String,
        headers: Vec<(String, String)>,
        /// Only the names of credential headers are logged.
        secret_names: Vec<String>,
        secret_values: Vec<String>,
    },
    /// A keychain read: the service and the account.
    Keychain(String, Option<String>),
    Cookies(Vec<String>),
    OpencodeCredential {
        database: PathBuf,
        integration: String,
    },
    OpencodeUsage {
        database: PathBuf,
        since_ms: i64,
        provider: Option<String>,
    },
    StateDb(PathBuf),
    Rpc {
        program: String,
        args: Vec<String>,
        methods: Vec<String>,
        calls: Vec<RpcCall>,
    },
    Terminal {
        program: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
        workdir: PathBuf,
        transcript: Option<PathBuf>,
        sent: Vec<Vec<u8>>,
    },
}

pub struct FakeHost {
    pub platform: Platform,
    pub env: Vec<(String, String)>,
    pub files: Vec<(PathBuf, FileRead)>,
    pub late_files: Mutex<Vec<(PathBuf, FileRead)>>,
    pub keychain: SecretRead,
    pub cookies: Vec<(String, CookieJar)>,
    pub cookies_denied: bool,
    pub state_db: SecretRead,
    /// Programs found on the interactive `PATH`.
    pub programs: Vec<String>,
    /// OpenCode's credential table: the answer for an integration, else `NoTable`.
    pub credentials: Vec<(String, StoredCredential)>,
    /// What OpenCode's database records.
    pub local_usage: LocalUsageRead,
    pub http: Mutex<VecDeque<(String, HttpResult)>>,
    pub rpc: Mutex<VecDeque<RpcRun>>,
    /// Screens shown to the terminal driver, one per half second; `None` means no `claude`.
    pub screens: Option<Vec<String>>,
    pub log: Mutex<Vec<Call>>,
}

impl FakeHost {
    pub fn new(platform: Platform) -> Self {
        Self {
            platform,
            env: Vec::new(),
            files: Vec::new(),
            late_files: Mutex::new(Vec::new()),
            keychain: SecretRead::Missing,
            cookies: Vec::new(),
            cookies_denied: false,
            state_db: SecretRead::Missing,
            programs: Vec::new(),
            credentials: Vec::new(),
            local_usage: LocalUsageRead::NoDatabase,
            http: Mutex::new(VecDeque::new()),
            rpc: Mutex::new(VecDeque::new()),
            screens: None,
            log: Mutex::new(Vec::new()),
        }
    }

    pub fn file(mut self, relative: &str, bytes: &[u8]) -> Self {
        self.files.push((
            Path::new(HOME).join(relative),
            FileRead::Bytes(bytes.to_vec()),
        ));
        self
    }

    pub fn add_file(&self, relative: &str, bytes: &[u8]) {
        self.late_files.lock().unwrap().push((
            Path::new(HOME).join(relative),
            FileRead::Bytes(bytes.to_vec()),
        ));
    }

    pub fn remove_file(&self, relative: &str) {
        let path = Path::new(HOME).join(relative);
        self.late_files
            .lock()
            .unwrap()
            .retain(|(candidate, _)| candidate != &path);
    }

    pub fn respond(self, url: &str, status: u16, body: &[u8]) -> Self {
        self.respond_with(
            url,
            HttpResult::Response {
                status,
                retry_after_sec: None,
                body: body.to_vec(),
            },
        )
    }

    pub fn respond_with(self, url: &str, result: HttpResult) -> Self {
        self.http
            .lock()
            .unwrap()
            .push_back((url.to_owned(), result));
        self
    }

    pub fn calls(&self) -> Vec<Call> {
        self.log.lock().unwrap().clone()
    }

    pub fn http_urls(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                Call::Http { url, .. } => Some(url),
                _ => None,
            })
            .collect()
    }

    pub fn terminal_runs(&self) -> usize {
        self.calls()
            .iter()
            .filter(|call| matches!(call, Call::Terminal { .. }))
            .count()
    }

    /// The calls of the first JSON-RPC exchange.
    pub fn rpc_calls(&self) -> Vec<RpcCall> {
        self.calls()
            .into_iter()
            .find_map(|call| match call {
                Call::Rpc { calls, .. } => Some(calls),
                _ => None,
            })
            .unwrap_or_default()
    }

    pub fn rpc_runs(&self) -> usize {
        self.calls()
            .iter()
            .filter(|call| matches!(call, Call::Rpc { .. }))
            .count()
    }

    fn record(&self, call: Call) {
        self.log.lock().unwrap().push(call);
    }
}

impl Host for FakeHost {
    fn platform(&self) -> Platform {
        self.platform
    }

    fn env(&self, name: &str) -> Option<String> {
        self.env
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    }

    fn home(&self) -> Option<PathBuf> {
        Some(PathBuf::from(HOME))
    }

    fn temp_dir(&self) -> PathBuf {
        PathBuf::from(TEMP)
    }

    fn read_file(&self, path: &Path, _max_bytes: u64) -> FileRead {
        if let Some((_, read)) = self.files.iter().find(|(candidate, _)| candidate == path) {
            return read.clone();
        }
        self.late_files
            .lock()
            .unwrap()
            .iter()
            .find(|(candidate, _)| candidate == path)
            .map_or(FileRead::Missing, |(_, read)| read.clone())
    }

    fn keychain_password(&self, service: &str, account: Option<&str>) -> SecretRead {
        self.record(Call::Keychain(
            service.to_owned(),
            account.map(str::to_owned),
        ));
        self.keychain.clone()
    }

    fn http(&self, request: &HttpRequest) -> HttpResult {
        self.record(Call::Http {
            url: request.url.clone(),
            headers: request.headers.clone(),
            secret_names: request
                .secret_headers
                .iter()
                .map(|(name, _)| name.clone())
                .collect(),
            secret_values: request
                .secret_headers
                .iter()
                .map(|(_, value)| value.expose().to_owned())
                .collect(),
        });
        let mut queue = self.http.lock().unwrap();
        let index = queue.iter().position(|(url, _)| *url == request.url);
        index
            .and_then(|index| queue.remove(index))
            .map_or(HttpResult::TransportFailed, |(_, result)| result)
    }

    fn browser_cookies(&self, domains: &[&str]) -> CookieRead {
        self.record(Call::Cookies(
            domains.iter().map(|domain| (*domain).to_owned()).collect(),
        ));
        CookieRead {
            jars: domains
                .iter()
                .flat_map(|domain| {
                    self.cookies
                        .iter()
                        .filter(move |(candidate, _)| candidate == domain)
                        .map(|(_, jar)| jar.clone())
                })
                .collect(),
            denied: self.cookies_denied,
        }
    }

    fn state_db_value(&self, path: &Path, _key: &str) -> SecretRead {
        self.record(Call::StateDb(path.to_owned()));
        self.state_db.clone()
    }

    fn program_found(&self, program: &str) -> bool {
        self.programs.iter().any(|found| found == program)
    }

    fn opencode_credential(&self, database: &Path, integration: &str) -> StoredCredential {
        self.record(Call::OpencodeCredential {
            database: database.to_owned(),
            integration: integration.to_owned(),
        });
        self.credentials
            .iter()
            .find(|(name, _)| name == integration)
            .map_or(StoredCredential::NoTable, |(_, stored)| stored.clone())
    }

    fn opencode_usage(
        &self,
        database: &Path,
        since_ms: i64,
        provider: Option<&str>,
    ) -> LocalUsageRead {
        self.record(Call::OpencodeUsage {
            database: database.to_owned(),
            since_ms,
            provider: provider.map(str::to_owned),
        });
        self.local_usage.clone()
    }

    fn json_rpc(&self, request: &RpcRequest) -> RpcRun {
        self.record(Call::Rpc {
            program: request.program.clone(),
            args: request.args.clone(),
            methods: request
                .calls
                .iter()
                .map(|call| call.method.clone())
                .collect(),
            calls: request.calls.clone(),
        });
        self.rpc
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(RpcRun::ToolNotFound)
    }

    fn run_terminal(
        &self,
        request: &TerminalRequest,
        driver: &mut dyn TerminalDriver,
    ) -> TerminalRun {
        let mut sent = Vec::new();
        let outcome = match &self.screens {
            None => TerminalRun::ToolNotFound,
            Some(screens) => {
                let mut outcome = TerminalRun::Incomplete;
                let mut elapsed = Duration::ZERO;
                let mut index = 0;
                while elapsed <= request.timeout {
                    let screen = &screens[index.min(screens.len() - 1)];
                    match driver.step(screen, elapsed) {
                        TerminalStep::Done => {
                            outcome = TerminalRun::Finished(screen.clone());
                            break;
                        }
                        TerminalStep::Send(bytes) => sent.push(bytes),
                        TerminalStep::Wait => {}
                    }
                    index += 1;
                    elapsed += Duration::from_millis(500);
                }
                outcome
            }
        };
        self.record(Call::Terminal {
            program: request.program.clone(),
            args: request.args.clone(),
            env: request.env.clone(),
            workdir: request.workdir.clone(),
            transcript: request.transcript.clone(),
            sent,
        });
        outcome
    }
}

/// One refresh of `provider` over `host` by a planner of its own, with no hint from the engine.
pub fn read_once(
    host: &Arc<FakeHost>,
    provider: UsageProvider,
    trigger: Trigger,
    now_sec: u64,
    fetched_at: &str,
) -> RefreshOutcome {
    Planner::new(host.clone()).refresh(
        &provider,
        trigger,
        now_sec,
        fetched_at,
        &ReadHints::default(),
    )
}
