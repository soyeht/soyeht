use super::*;
use crate::fakes::{FakeFlag, FakeFolders, FakeMarker, World};
use soyeht_platform::power::{
    Source,
    helper::{Lifted, Reply},
};
use std::{io::BufRead, path::PathBuf};

struct Fixed(Mutex<Readings>);

impl Sensors for Fixed {
    fn read(&self) -> Readings {
        *self.0.lock().unwrap()
    }
}

/// Admits by the answers it was given: the user check and the code check.
struct Allow {
    user: bool,
    code: bool,
}

impl Admit for Allow {
    fn admit_user(&self, _stream: &UnixStream) -> bool {
        self.user
    }
    fn admit_code(&self, _stream: &UnixStream) -> bool {
        self.code
    }
}

struct Running {
    path: PathBuf,
    world: Arc<Mutex<World>>,
    sensors: Arc<Fixed>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Running {
    fn start(name: &str, admit: bool, silence: Duration) -> Self {
        Self::admitting(
            name,
            Allow {
                user: admit,
                code: admit,
            },
            silence,
            8,
        )
    }

    fn admitting(name: &str, admit: Allow, silence: Duration, max_connections: usize) -> Self {
        let directory =
            std::env::temp_dir().join(format!("soyeht-powerd-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("power.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let world = Arc::<Mutex<World>>::default();
        let sensors = Arc::new(Fixed(Mutex::new(Readings {
            source: Source::MAINS,
            thermal_serious: false,
        })));
        let server = Arc::new(Server::new(
            Controller::new(
                Box::new(FakeFlag(Arc::clone(&world))),
                Box::new(FakeMarker(Arc::clone(&world))),
                Box::new(FakeFolders(Arc::clone(&world))),
            ),
            sensors.clone(),
            Arc::new(admit),
            Config {
                silence,
                tick: Duration::from_millis(50),
                max_connections,
                log_window: Duration::from_secs(60),
            },
        ));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || server.serve(&listener, &stop))
        };
        Self {
            path,
            world,
            sensors,
            stop,
            thread: Some(thread),
        }
    }

    fn flag(&self) -> bool {
        self.world.lock().unwrap().flag
    }

    /// Waits for the flag to become `wanted`; the server runs on its own threads.
    fn flag_becomes(&self, wanted: bool) -> bool {
        for _ in 0..100 {
            if self.flag() == wanted {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    fn connect(&self) -> UnixStream {
        let stream = UnixStream::connect(&self.path).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
        std::fs::remove_dir_all(self.path.parent().unwrap()).unwrap();
    }
}

/// Says `line` and reads the answer; `None` when the helper closed the connection.
fn say(stream: &UnixStream, line: &str) -> Option<String> {
    let mut writer = stream;
    if writer.write_all(line.as_bytes()).is_err() {
        return None;
    }
    let mut answer = String::new();
    let read = BufReader::new(stream).read_line(&mut answer).unwrap_or(0);
    (read > 0).then(|| answer.trim_end().to_owned())
}

#[test]
fn a_holding_connection_turns_the_flag_on_and_closing_it_turns_it_off() {
    let running = Running::start("hold", true, Duration::from_secs(30));
    let stream = running.connect();
    assert_eq!(say(&stream, "hold 20\n").as_deref(), Some("held"));
    assert!(running.flag());
    drop(stream);
    assert!(
        running.flag_becomes(false),
        "a closed connection clears the flag"
    );
}

#[test]
fn a_release_answers_and_clears_the_flag() {
    let running = Running::start("release", true, Duration::from_secs(30));
    let stream = running.connect();
    say(&stream, "hold 20\n");
    assert_eq!(say(&stream, "release\n").as_deref(), Some("released"));
    assert!(!running.flag());
}

#[test]
fn a_connection_that_falls_silent_loses_the_hold() {
    let running = Running::start("silence", true, Duration::from_millis(300));
    let stream = running.connect();
    assert_eq!(say(&stream, "hold 20\n").as_deref(), Some("held"));
    assert!(
        running.flag_becomes(false),
        "a missed heartbeat clears the flag"
    );
    assert_eq!(say(&stream, "hold 20\n"), None, "the connection was closed");
}

#[test]
fn saying_hold_again_is_the_heartbeat_and_keeps_the_flag() {
    let running = Running::start("beat", true, Duration::from_millis(600));
    let stream = running.connect();
    for _ in 0..4 {
        assert_eq!(say(&stream, "hold 20\n").as_deref(), Some("held"));
        std::thread::sleep(Duration::from_millis(300));
    }
    assert!(running.flag());
}

#[test]
fn a_peer_that_is_not_admitted_gets_no_answer_and_no_flag() {
    let running = Running::start("refused", false, Duration::from_secs(30));
    let stream = running.connect();
    assert_eq!(say(&stream, "hold 20\n"), None);
    assert!(!running.flag());
}

#[test]
fn a_second_connection_is_busy_and_the_first_keeps_its_hold() {
    let running = Running::start("busy", true, Duration::from_secs(30));
    let first = running.connect();
    say(&first, "hold 20\n");
    let second = running.connect();
    assert_eq!(say(&second, "hold 20\n").as_deref(), Some("busy"));
    assert!(running.flag());
}

#[test]
fn a_malformed_line_closes_the_connection_and_lets_go() {
    for line in ["hold\n", "hold 200\n", "dance\n", "hold 20 now\n"] {
        let running = Running::start("malformed", true, Duration::from_secs(30));
        let stream = running.connect();
        assert_eq!(say(&stream, "hold 20\n").as_deref(), Some("held"));
        assert_eq!(say(&stream, line), None, "{line:?}");
        assert!(running.flag_becomes(false), "{line:?}");
    }
}

#[test]
fn a_line_that_is_too_long_closes_the_connection() {
    let running = Running::start("long", true, Duration::from_secs(30));
    let stream = running.connect();
    assert_eq!(
        say(&stream, &format!("hold {}\n", "1".repeat(MAX_LINE))),
        None
    );
}

#[test]
fn the_tick_lets_go_when_the_battery_runs_down_and_the_next_hold_says_so() {
    let running = Running::start("tick", true, Duration::from_secs(30));
    let stream = running.connect();
    assert_eq!(say(&stream, "hold 20\n").as_deref(), Some("held"));
    *running.sensors.0.lock().unwrap() = Readings {
        source: Source {
            on_battery: true,
            percent: Some(19),
        },
        thermal_serious: false,
    };
    assert!(running.flag_becomes(false), "the tick lifts it on its own");
    assert_eq!(
        say(&stream, "hold 20\n").as_deref(),
        Some(Reply::Lifted(Lifted::Battery).line().trim_end())
    );
}

#[test]
fn stopping_the_server_clears_the_flag() {
    let running = Running::start("stop", true, Duration::from_secs(30));
    let stream = running.connect();
    say(&stream, "hold 20\n");
    running.stop.store(true, Ordering::Relaxed);
    assert!(running.flag_becomes(false));
}

#[test]
fn a_peer_whose_code_is_not_the_engines_gets_no_answer_and_no_flag() {
    let running = Running::admitting(
        "code",
        Allow {
            user: true,
            code: false,
        },
        Duration::from_secs(30),
        8,
    );
    let stream = running.connect();
    assert_eq!(say(&stream, "hold 20\n"), None);
    assert!(!running.flag());
    assert_eq!(say(&running.connect(), "remove\n"), None);
    assert!(running.world.lock().unwrap().folders.is_empty());
}

#[test]
fn a_remove_on_a_second_connection_is_answered_and_ends_the_hold_of_the_first() {
    let running = Running::start("remove", true, Duration::from_secs(30));
    let holding = running.connect();
    assert_eq!(say(&holding, "hold 20\n").as_deref(), Some("held"));
    assert_eq!(
        say(&running.connect(), "remove\n").as_deref(),
        Some("removed")
    );
    assert!(!running.flag());
    assert_eq!(running.world.lock().unwrap().folders, ["removed"]);
}

#[test]
fn connections_over_the_cap_are_closed_unanswered_and_a_place_is_given_back() {
    let running = Running::admitting(
        "cap",
        Allow {
            user: true,
            code: true,
        },
        Duration::from_secs(30),
        2,
    );
    // Two idle connections take the two places; the flood after them is closed at once.
    let idle: Vec<UnixStream> = (0..2).map(|_| running.connect()).collect();
    std::thread::sleep(Duration::from_millis(300));
    for _ in 0..20 {
        let stream = running.connect();
        assert_eq!(say(&stream, "hold 20\n"), None);
    }
    assert!(!running.flag());
    drop(idle);
    for _ in 0..100 {
        let stream = running.connect();
        if say(&stream, "hold 20\n").as_deref() == Some("held") {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the places were not given back");
}
