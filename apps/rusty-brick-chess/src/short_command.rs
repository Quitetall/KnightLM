//! A short question to a program on this computer: a Python's version, a
//! keyring entry. The answer is waited for only so long.

use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// Run a short command with stdin closed and stderr discarded, and return what it printed. It
/// is killed, and the error is `TimedOut`, when it has not exited within `limit`.
pub(crate) fn output_within(command: &mut Command, limit: Duration) -> std::io::Result<Output> {
    run(command, None, limit)
}

/// [`output_within`], with `input` written to the command's stdin, which is then closed.
pub(crate) fn output_with_input(
    command: &mut Command,
    input: &[u8],
    limit: Duration,
) -> std::io::Result<Output> {
    run(command, Some(input), limit)
}

fn run(command: &mut Command, input: Option<&[u8]>, limit: Duration) -> std::io::Result<Output> {
    crate::no_window::NoWindow::no_window(command)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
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
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // A program that exits without reading closes the pipe; its status says what happened.
        let _ = stdin.write_all(input);
    }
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn input_reaches_the_command() {
        let output = output_with_input(
            Command::new("sh").args(["-c", "cat"]),
            b"hello",
            Duration::from_secs(10),
        )
        .expect("cat");
        assert_eq!(output.stdout, b"hello");
    }

    #[test]
    fn a_command_that_hangs_after_its_input_is_stopped_at_the_limit() {
        let started = Instant::now();
        let error = output_with_input(
            Command::new("sh").args(["-c", "cat >/dev/null; exec sleep 30"]),
            b"secret",
            Duration::from_millis(300),
        )
        .expect_err("hung");
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
