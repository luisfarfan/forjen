//! What the desktop asks of the operating system, apart from FORJEN: opening a terminal where a person
//! does what only a person may do (review a proposal, approve commands), and the clipboard.

use std::path::Path;

/// Opens the platform's terminal in `dir`. The person types the command there: the desktop never types
/// it for them, so the decision stays theirs and FORJEN sees a person at a terminal.
pub fn open_terminal(dir: &Path) -> Result<(), String> {
    let status = if cfg!(target_os = "macos") {
        std::process::Command::new("open").args(["-a", "Terminal"]).arg(dir).status()
    } else {
        std::process::Command::new("x-terminal-emulator").current_dir(dir).spawn().map(|_| std::process::ExitStatus::default())
    };
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("the terminal did not open ({s})")),
        Err(e) => Err(format!("the terminal did not open: {e}")),
    }
}
