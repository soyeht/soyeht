//! A system the engine has no way to keep awake on.

use super::Error;
use std::path::Path;

#[derive(Debug)]
pub(super) struct Hold;

pub(super) fn acquire(_reason: &str, _home: &Path) -> Result<(Hold, bool), Error> {
    Err(Error::Unsupported)
}

pub(super) fn recover(_home: &Path) {}

pub(super) fn source() -> super::Source {
    super::Source::MAINS
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_is_not_supported() {
        assert_eq!(
            super::super::keep_awake("x", Path::new(".")).unwrap_err(),
            super::Error::Unsupported
        );
    }
}
