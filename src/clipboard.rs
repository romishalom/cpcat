//! Clipboard access. On Linux the clipboard is owned by the process that set
//! it, so we hand the text to a detached `cpcat --daemon-hold` process that
//! keeps serving it until another application takes over the clipboard.

use anyhow::{anyhow, Result};

pub fn set_text(text: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        linux::set_text(text)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let mut cb = arboard::Clipboard::new()
            .map_err(|e| anyhow!("clipboard unavailable: {e}"))?;
        cb.set_text(text.to_owned())
            .map_err(|e| anyhow!("failed to write to the clipboard: {e}"))?;
        Ok(())
    }
}

pub fn clear() -> Result<()> {
    let mut cb = arboard::Clipboard::new().map_err(|e| anyhow!("clipboard unavailable: {e}"))?;
    cb.clear().map_err(|e| anyhow!("failed to clear the clipboard: {e}"))?;
    Ok(())
}

/// Entry point of `cpcat --daemon-hold` (Linux only; a no-op elsewhere).
pub fn run_daemon() -> u8 {
    #[cfg(target_os = "linux")]
    {
        linux::run_daemon()
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use arboard::SetExtLinux;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    pub fn set_text(text: &str) -> Result<()> {
        match spawn_holder(text) {
            Ok(Ok(())) => Ok(()),
            // The daemon started but could not reach X11/Wayland.
            Ok(Err(msg)) => Err(anyhow!("clipboard unavailable: {msg}")),
            // Could not spawn the daemon: fall back to an in-process copy,
            // which survives only if a clipboard manager picks it up.
            Err(_) => {
                let mut cb = arboard::Clipboard::new()
                    .map_err(|e| anyhow!("clipboard unavailable: {e}"))?;
                cb.set_text(text.to_owned())
                    .map_err(|e| anyhow!("failed to write to the clipboard: {e}"))?;
                Ok(())
            }
        }
    }

    fn spawn_holder(text: &str) -> std::io::Result<std::result::Result<(), String>> {
        let exe = std::env::current_exe()?;
        let mut child = Command::new(exe)
            .arg("--daemon-hold")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0) // detach from the terminal's process group
            .spawn()?;
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let mut reader = BufReader::new(child.stdout.take().expect("stdout is piped"));
        stdin.write_all(text.as_bytes())?;
        drop(stdin);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let line = line.trim();
        if line == "ok" {
            Ok(Ok(()))
        } else if let Some(msg) = line.strip_prefix("err: ") {
            Ok(Err(msg.to_string()))
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "clipboard daemon exited unexpectedly",
            ))
        }
    }

    pub fn run_daemon() -> u8 {
        let mut text = String::new();
        let _ = std::io::stdin().read_to_string(&mut text);
        let mut out = std::io::stdout();
        let mut cb = match arboard::Clipboard::new() {
            Ok(c) => c,
            Err(e) => {
                let _ = writeln!(out, "err: {e}");
                return 1;
            }
        };
        let _ = writeln!(out, "ok");
        let _ = out.flush();
        // Blocks until another application claims the clipboard, then exits.
        match cb.set().wait().text(text) {
            Ok(()) => 0,
            Err(_) => 1,
        }
    }
}
