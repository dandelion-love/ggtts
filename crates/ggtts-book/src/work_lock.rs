//! Process-held lock for a resumable book work directory.
use std::fs::{File, OpenOptions};
use std::path::Path;

pub(crate) const LOCK_NAME: &str = ".ggtts-book.lock";

/// The held lock. Dropping it unlocks, rather than leaving that to the file's close: a child process that another
/// thread is starting holds a copy of every open file until it runs its program, and the lock would last as long as
/// that copy (#956).
pub(crate) struct WorkLock(#[cfg_attr(not(unix), allow(dead_code))] File);

impl Drop for WorkLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            // SAFETY: the descriptor is open until this returns.
            unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
        }
    }
}

/// The lock file is deliberately persistent: deleting it could let another
/// process lock a different inode while the first process is still active.
pub(crate) fn acquire(dir: &Path) -> Result<WorkLock, String> {
    let path = dir.join(LOCK_NAME);
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let file = options.open(&path).map_err(|e| {
        format!(
            "book work directory is unavailable or in use (book.json cannot be accessed): {}: {e}",
            dir.display()
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: the descriptor stays open for the lifetime of the guard.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(format!("book work directory is in use: {}", dir.display()));
        }
    }
    #[cfg(not(any(unix, windows)))]
    return Err("book work directory locking is unsupported on this platform".into());
    #[cfg(any(unix, windows))]
    Ok(WorkLock(file))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lock_excludes_a_second_handle_and_releases_on_drop() {
        let dir = std::env::temp_dir().join(format!("ggtts-book-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = acquire(&dir).unwrap();
        assert!(acquire(&dir).is_err());
        drop(first);
        let again = acquire(&dir).unwrap();
        drop(again);
        std::fs::remove_file(dir.join(LOCK_NAME)).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    /// What a child process holds while another thread starts it: a copy of the open lock file.
    #[test]
    #[cfg(unix)]
    fn a_released_lock_is_free_while_a_copy_of_its_file_is_open() {
        let dir = std::env::temp_dir().join(format!("ggtts-book-lock-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = acquire(&dir).unwrap();
        let copy = first.0.try_clone().unwrap();
        assert!(acquire(&dir).is_err());
        drop(first);
        let again = acquire(&dir).unwrap();
        // The copy closing later takes nothing from the new holder.
        drop(copy);
        assert!(acquire(&dir).is_err());
        drop(again);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "subprocess helper"]
    fn child_process_lock() {
        let dir = std::path::PathBuf::from(std::env::var_os("GGTTS_TEST_LOCK_DIR").unwrap());
        let should_succeed = std::env::var_os("GGTTS_TEST_LOCK_AVAILABLE").unwrap() == "1";
        assert_eq!(acquire(&dir).is_ok(), should_succeed);
    }

    #[test]
    fn lock_excludes_another_process_and_is_released() {
        let dir = std::env::temp_dir().join(format!("ggtts-book-lock-process-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let try_child = |available: &str| {
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "work_lock::tests::child_process_lock", "--ignored"])
                .env("GGTTS_TEST_LOCK_DIR", &dir)
                .env("GGTTS_TEST_LOCK_AVAILABLE", available)
                .status()
                .unwrap()
                .success()
        };
        let first = acquire(&dir).unwrap();
        assert!(try_child("0"));
        drop(first);
        assert!(try_child("1"));
        std::fs::remove_file(dir.join(LOCK_NAME)).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    #[ignore = "subprocess helper"]
    fn child_holds_lock_until_terminated() {
        use std::io::{Read, Write};
        let dir = std::path::PathBuf::from(std::env::var_os("GGTTS_TEST_LOCK_DIR").unwrap());
        let _guard = acquire(&dir).unwrap();
        println!("locked");
        std::io::stdout().flush().unwrap();
        let mut byte = [0u8; 1];
        let _ = std::io::stdin().read(&mut byte);
    }

    #[test]
    fn lock_recovers_after_holder_process_is_killed() {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};
        let dir = std::env::temp_dir().join(format!("ggtts-book-lock-killed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "work_lock::tests::child_holds_lock_until_terminated",
                "--ignored",
                "--nocapture",
            ])
            .env("GGTTS_TEST_LOCK_DIR", &dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        loop {
            let mut line = String::new();
            assert!(
                output.read_line(&mut line).unwrap() > 0,
                "child exited before acquiring lock"
            );
            if line.contains("locked") {
                break;
            }
        }
        assert!(acquire(&dir).is_err());
        child.kill().unwrap();
        child.wait().unwrap();
        let guard = acquire(&dir).unwrap();
        drop(guard);
        std::fs::remove_file(dir.join(LOCK_NAME)).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
