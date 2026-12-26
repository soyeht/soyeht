//! The `ssh` route's side of the client's tests: a shell script that stands for the system's `ssh`,
//! and the pipes through which an engine of a test speaks through it.
#![allow(dead_code)]

use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
    time::Duration,
};

/// A directory of the test, with the program that is its `ssh`.
pub struct Fake {
    pub directory: PathBuf,
    pub program: PathBuf,
}

fn directory_of(name: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("soyeht-ssh-route-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

/// An `ssh` that runs `body`, started as `ssh` is, with the arguments of a target.
pub fn fake(name: &str, body: &str) -> Fake {
    let directory = directory_of(name);
    let program = directory.join("ssh");
    // Written while no other program starts, so that none of them holds the file open.
    soyeht_process::starting("fixture", || {
        std::fs::write(&program, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    })
    .unwrap();
    Fake { directory, program }
}

impl Fake {
    /// The lines a start of this `ssh` wrote to `starts` (see [`counting`]).
    pub fn starts(&self) -> usize {
        std::fs::read_to_string(self.directory.join("starts"))
            .map_or(0, |text| text.lines().count())
    }
}

/// An `ssh` that counts its starts (see [`Fake::starts`]), then runs `rest`.
pub fn counting(name: &str, rest: &str) -> Fake {
    let starts = directory_of(name).join("starts");
    fake(
        name,
        &format!("echo start >> '{}'; {rest}", starts.display()),
    )
}

/// An `ssh` that greets and then carries bytes between its standard streams and two pipes: what
/// the engine of the test writes reaches the client, and what the client writes reaches it.
pub fn bridge(name: &str) -> (Fake, Pipes) {
    let (fake, mut pipes) = bridges(name, &[""]);
    (fake, pipes.remove(0))
}

/// [`bridge`] for several machines: a start whose arguments name `hosts[n]` reaches the pipes `n`.
pub fn bridges(name: &str, hosts: &[&str]) -> (Fake, Vec<Pipes>) {
    let directory = directory_of(name);
    let mut cases = String::new();
    let mut all = Vec::new();
    for (index, host) in hosts.iter().enumerate() {
        let (to_client, from_client) = (
            directory.join(format!("to-client-{index}")),
            directory.join(format!("from-client-{index}")),
        );
        for pipe in [&to_client, &from_client] {
            // Started like every other program: one started beside the lock could hold a script
            // of another test open, and the system refuses to run a file that is being written.
            let made =
                soyeht_process::starting("mkfifo", || Command::new("mkfifo").arg(pipe).status());
            assert!(made.unwrap().unwrap().success());
        }
        cases.push_str(&format!(
            "*{host}*) printf 'motd\\n\\nsoyeht-connect 1\\n'; cat '{}' & exec cat > '{}';; ",
            to_client.display(),
            from_client.display()
        ));
        all.push(Pipes {
            to_client,
            from_client,
        });
    }
    (fake(name, &format!("case \"$*\" in {cases}esac")), all)
}

pub struct Pipes {
    to_client: PathBuf,
    from_client: PathBuf,
}

/// The engine's end of the pipes, once the client has started the program.
pub struct Duplex {
    write: File,
    read: File,
}

impl Pipes {
    pub fn open(&self) -> Duplex {
        Duplex {
            write: open(&self.to_client, true),
            read: open(&self.from_client, false),
        }
    }
}

/// Opens an end of a pipe, which waits for the program at the other one: a program that never
/// started fails the test instead of holding it for ever.
fn open(path: &Path, write: bool) -> File {
    let (opened, end) = mpsc::channel();
    let path = path.to_owned();
    std::thread::spawn(move || {
        let _ = opened.send(OpenOptions::new().write(write).read(!write).open(path));
    });
    end.recv_timeout(Duration::from_secs(60))
        .expect("the client did not start its ssh")
        .unwrap()
}

impl Read for Duplex {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.read.read(buffer)
    }
}

impl Write for Duplex {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.write.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.write.flush()
    }
}
