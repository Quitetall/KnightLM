//! Programs this app starts get no console window on Windows.
//!
//! The desktop app is a windowed program, so Windows opens a new console for every console
//! program it starts (a Python, `py`, an engine, the model server, LAMU) unless asked not to.
//! Those windows flash up and vanish, or stay while the program runs. Every place that starts
//! a program calls [`NoWindow::no_window`] first; `tests/no_console_windows.rs` checks that.

/// `CREATE_NO_WINDOW` from the Windows process creation flags.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub trait NoWindow {
    /// Start the program without a console window on Windows; nothing elsewhere.
    fn no_window(&mut self) -> &mut Self;
}

impl NoWindow for std::process::Command {
    fn no_window(&mut self) -> &mut Self {
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(self, CREATE_NO_WINDOW);
        self
    }
}

impl NoWindow for tokio::process::Command {
    fn no_window(&mut self) -> &mut Self {
        #[cfg(windows)]
        self.creation_flags(CREATE_NO_WINDOW);
        self
    }
}
