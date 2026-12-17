//! The socket: who is let in, the lines read from them, and the clock that makes a silent
//! engine let go (ADR 0193).
//!
//! Each connection has its own thread, which reads one bounded line at a time with a deadline
//! of [`Config::silence`]: the engine says `hold` every few seconds, so a read that times out
//! means the engine is gone or stuck, and the connection is dropped, which clears the flag.
//! What decides is [`Controller`]; this file only carries lines in and answers out.

use crate::controller::{Controller, Readings};
use soyeht_platform::{
    log,
    power::helper::{MAX_LINE, Reply, Request},
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Whether the peer of a connection may use the helper.
pub trait Admit: Send + Sync {
    fn admit(&self, stream: &UnixStream) -> bool;
}

/// What the machine says: the battery and the heat.
pub trait Sensors: Send + Sync {
    fn read(&self) -> Readings;
}

#[derive(Debug, Clone, Copy)]
pub struct Config {
    /// How long a connection may say nothing before it is dropped.
    pub silence: Duration,
    /// How often the machine is looked at when nobody says anything.
    pub tick: Duration,
}

pub struct Server {
    controller: Mutex<Controller>,
    sensors: Arc<dyn Sensors>,
    admit: Arc<dyn Admit>,
    config: Config,
    next_connection: AtomicU64,
}

fn locked(controller: &Mutex<Controller>) -> MutexGuard<'_, Controller> {
    controller
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One line of at most [`MAX_LINE`] bytes with its newline taken off; `None` at the end of the
/// connection, on a timeout, on a line that is too long and on text that is not UTF-8.
fn read_line(reader: &mut BufReader<&UnixStream>) -> Option<String> {
    let mut line = Vec::with_capacity(MAX_LINE);
    reader
        .by_ref()
        .take(MAX_LINE as u64)
        .read_until(b'\n', &mut line)
        // ignored: a timeout or a broken connection ends it, and the caller lets go
        .ok()?;
    if line.pop() != Some(b'\n') {
        return None;
    }
    String::from_utf8(line).ok()
}

impl Server {
    pub fn new(
        controller: Controller,
        sensors: Arc<dyn Sensors>,
        admit: Arc<dyn Admit>,
        config: Config,
    ) -> Self {
        Self {
            controller: Mutex::new(controller),
            sensors,
            admit,
            config,
            next_connection: AtomicU64::new(1),
        }
    }

    /// Serves `listener` until `stop` is set, then lets go of the flag.
    pub fn serve(self: &Arc<Self>, listener: &UnixListener, stop: &AtomicBool) {
        if listener.set_nonblocking(true).is_err() {
            log::event("powerd.serve_failed", &[("kind", "nonblocking")]);
            return;
        }
        let mut last_tick = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let server = Arc::clone(self);
                    let id = self.next_connection.fetch_add(1, Ordering::Relaxed);
                    let spawned = std::thread::Builder::new()
                        .name("soyeht-powerd-connection".to_owned())
                        .spawn(move || server.connection(&stream, id));
                    if spawned.is_err() {
                        log::event("powerd.serve_failed", &[("kind", "thread")]);
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                // ignored: the kind is logged; an accept error has nothing more to tell
                Err(_) => {
                    log::event("powerd.serve_failed", &[("kind", "accept")]);
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
            if last_tick.elapsed() >= self.config.tick {
                last_tick = Instant::now();
                let readings = self.sensors.read();
                locked(&self.controller).tick(readings);
            }
        }
        locked(&self.controller).shutdown();
    }

    fn connection(&self, stream: &UnixStream, id: u64) {
        // An accepted socket can inherit the listener's non-blocking mode.
        if stream.set_nonblocking(false).is_err()
            || stream.set_read_timeout(Some(self.config.silence)).is_err()
            || stream.set_write_timeout(Some(self.config.silence)).is_err()
        {
            return;
        }
        if !self.admit.admit(stream) {
            // No answer and no name or path in the log: a refused peer learns nothing.
            log::event("powerd.refused", &[]);
            return;
        }
        let mut reader = BufReader::new(stream);
        let mut writer = stream;
        while let Some(line) = read_line(&mut reader) {
            let Some(request) = Request::parse(&line) else {
                break;
            };
            let reply = match request {
                Request::Hold { floor_percent } => {
                    let readings = self.sensors.read();
                    locked(&self.controller).hold(id, floor_percent, readings)
                }
                Request::Release => locked(&self.controller).release(id),
            };
            if writer.write_all(reply.line().as_bytes()).is_err() || reply == Reply::Busy {
                break;
            }
        }
        locked(&self.controller).disconnect(id);
    }
}

#[cfg(test)]
mod tests;
