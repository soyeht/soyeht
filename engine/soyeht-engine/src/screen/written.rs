//! Output that is on the disk when the call returns, for the tests that need it there and are not
//! about the writer (`terminal_writes`).

use super::{Record, Screen};
use crate::errors::Result;

impl Screen {
    pub(crate) fn append_flushed(&mut self, record: Record) -> Result<()> {
        self.append_deferred(record.into())?;
        self.write_now()
    }

    pub(crate) fn append_data_flushed(&mut self, offset: u64, bytes: Vec<u8>) -> Result<()> {
        self.append_data_deferred(offset, bytes)?;
        self.write_now()
    }

    fn write_now(&mut self) -> Result<()> {
        if let Some(disk) = self.recorder().filter(|disk| disk.has_waiting()) {
            let append = disk.prepare_write()?;
            append.write()?;
            disk.finish_write(&append)?;
        }
        self.take_durable()
            .map_or(Ok(()), |durable| durable.flush())
    }
}
