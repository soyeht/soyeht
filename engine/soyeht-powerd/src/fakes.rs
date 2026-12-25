//! A flag and a marker that live in memory, for the tests of the rules and of the socket.

use crate::controller::{Flag, Marker};
use std::{
    io,
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub struct World {
    pub flag: bool,
    pub marker: bool,
    pub sets: Vec<bool>,
    pub fail_set: bool,
}

pub struct FakeFlag(pub Arc<Mutex<World>>);
pub struct FakeMarker(pub Arc<Mutex<World>>);

impl Flag for FakeFlag {
    fn is_on(&mut self) -> io::Result<bool> {
        Ok(self.0.lock().unwrap().flag)
    }
    fn set(&mut self, on: bool) -> io::Result<()> {
        let mut world = self.0.lock().unwrap();
        if world.fail_set {
            return Err(io::Error::other("no"));
        }
        world.flag = on;
        world.sets.push(on);
        Ok(())
    }
}

impl Marker for FakeMarker {
    fn exists(&self) -> bool {
        self.0.lock().unwrap().marker
    }
    fn write(&mut self) -> io::Result<()> {
        self.0.lock().unwrap().marker = true;
        Ok(())
    }
    fn remove(&mut self) -> io::Result<()> {
        self.0.lock().unwrap().marker = false;
        Ok(())
    }
}
