//! A short question to a program on this computer: a Python's version, a
//! keyring entry. The answer is waited for only so long.

use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// Run a short command with stdin closed and stderr discarded, and return what it printed. It
/// is killed, and the error is `TimedOut`, when it has not exited within `limit`.
pub(crate) fn output_within(command: &mut Command, limit: Duration) -> std::io::Result<Output> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let deadline = Instant::now() + limit;
    // A program written a moment ago can still be open for writing in a process this app
    // started meanwhile (an engine, say), until that one has loaded. Linux refuses to run it
    // for that long.
    let mut child = loop {
        match command.spawn() {
            Err(error)
                if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            started => break started?,
        }
    };
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output()
}
