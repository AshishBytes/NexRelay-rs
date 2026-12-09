use std::io::{Error, ErrorKind, Result};

pub const LIMIT: u64 = 1024 * 1024 * 1024;

pub fn check_size(size: u64) -> Result<()> {
    if size > LIMIT {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "file exceeds the 1 GiB limit",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_boundaries() {
        assert!(check_size(0).is_ok());
        assert!(check_size(LIMIT).is_ok());
        assert!(check_size(LIMIT + 1).is_err());
        assert!(check_size(u64::MAX).is_err());
    }
}
