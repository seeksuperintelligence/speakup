//! Two copies of the app in one folder would overwrite each other's files.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

/// Held for as long as the app runs. macOS lets go of it by itself, also after a crash.
#[derive(Debug)]
pub struct Lock(#[allow(dead_code, reason = "the open file is the lock")] Option<File>);

/// `None` when another running copy of the app uses this folder.
pub fn lock(dir: &Path) -> Option<Lock> {
    let file = crate::disk::private_dir(dir)
        .and_then(|()| OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("lock")));
    match file.map(|file| (file.try_lock(), file)) {
        Ok((Ok(()), file)) => Some(Lock(Some(file))),
        Ok((Err(TryLockError::WouldBlock), _)) => None,
        // Not knowing is no reason to keep people out of their app.
        Ok((Err(TryLockError::Error(e)), _)) | Err(e) => {
            log::warn!("no lock in {}: {e}", dir.display());
            Some(Lock(None))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_at_a_time() {
        let dir = crate::disk::test_dir("lock");
        let first = lock(&dir);
        assert!(first.is_some());
        assert!(lock(&dir).is_none());
        drop(first);
        assert!(lock(&dir).is_some());
    }
}
