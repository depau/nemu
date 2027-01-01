//! What a web page does not have, and what stands for it there.

#[cfg(not(target_family = "wasm"))]
mod its {
    use std::fs::{File, TryLockError};
    use std::path::{Path, PathBuf};

    /// The system lets go of it when the process ends, however that happens.
    pub(crate) type Lock = File;

    pub(crate) fn try_lock(path: &Path) -> Result<Lock, TryLockError> {
        let lock = File::options().create(true).truncate(false).write(true).open(path).map_err(TryLockError::Error)?;
        lock.try_lock()?;
        Ok(lock)
    }

    pub(crate) fn lock(path: &Path) -> std::io::Result<Lock> {
        let lock = File::options().create(true).truncate(false).write(true).open(path)?;
        lock.lock()?;
        Ok(lock)
    }

    /// Has anybody this lock?
    pub(crate) fn is_locked(path: &Path) -> bool {
        File::open(path).is_ok_and(|f| matches!(f.try_lock_shared(), Err(TryLockError::WouldBlock)))
    }

    /// For the names of files that other processes must not take.
    pub(crate) fn process() -> u32 {
        std::process::id()
    }

    pub(crate) fn temporary() -> PathBuf {
        std::env::temp_dir()
    }

    /// The time here.
    pub(crate) fn now() -> chrono::DateTime<chrono::FixedOffset> {
        chrono::Local::now().fixed_offset()
    }

    /// Make the calling thread as unimportant as the system allows.
    #[cfg(unix)]
    pub(crate) fn low_priority() {
        // SAFETY: it only changes the priority of this thread.
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 19); }
    }

    #[cfg(not(unix))]
    pub(crate) fn low_priority() {}
}

/// There is only one process with these files: the page sees to that.
#[cfg(target_family = "wasm")]
mod its {
    use std::collections::BTreeSet;
    use std::fs::TryLockError;
    use std::path::{Path, PathBuf};
    use std::sync::{Condvar, Mutex};

    static HELD: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    static BELL: Condvar = Condvar::new();

    pub(crate) struct Lock(PathBuf);

    impl Drop for Lock {
        fn drop(&mut self) {
            HELD.lock().unwrap().remove(&self.0);
            BELL.notify_all();
        }
    }

    pub(crate) fn try_lock(path: &Path) -> Result<Lock, TryLockError> {
        if HELD.lock().unwrap().insert(path.into()) { Ok(Lock(path.into())) } else { Err(TryLockError::WouldBlock) }
    }

    pub(crate) fn lock(path: &Path) -> std::io::Result<Lock> {
        let mut held = BELL.wait_while(HELD.lock().unwrap(), |held| held.contains(path)).unwrap();
        held.insert(path.into());
        Ok(Lock(path.into()))
    }

    pub(crate) fn is_locked(path: &Path) -> bool {
        HELD.lock().unwrap().contains(path)
    }

    pub(crate) fn process() -> u32 {
        1
    }

    pub(crate) fn temporary() -> PathBuf {
        "/tmp".into()
    }

    pub(crate) fn now() -> chrono::DateTime<chrono::FixedOffset> {
        #[link(wasm_import_module = "nemu")]
        extern "C" {
            /// Seconds that the time here is ahead of UTC.
            fn time_zone() -> i32;
        }
        // SAFETY: it only asks the browser
        let zone = chrono::FixedOffset::east_opt(unsafe { time_zone() });
        chrono::Utc::now().with_timezone(&zone.unwrap_or(chrono::Utc.fix()))
    }

    pub(crate) fn low_priority() {}

    use chrono::Offset;
}

pub(crate) use its::*;
