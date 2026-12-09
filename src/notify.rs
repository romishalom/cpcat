//! Native toast notifications. A missing notification service must never turn
//! a successful copy into an error, so callers get a `Result` they may ignore.

use crate::config::NotificationsCfg;
use notify_rust::{Notification, Timeout};

#[cfg(windows)]
const AUMID: &str = "CopyCat.Utility";
#[cfg(windows)]
const POWERSHELL_AUMID: &str = "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe";

/// Windows only shows toasts for apps that have an AppUserModelID registered
/// (an unregistered id makes `show()` "succeed" while nothing appears). This
/// is a cheap, idempotent per-user registry write, so it runs before every toast
/// and works no matter how CopyCat was installed.
#[cfg(windows)]
pub fn register_aumid() -> std::io::Result<()> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(format!(r"Software\Classes\AppUserModelId\{AUMID}"))?;
    if key.get_value::<String, _>("DisplayName").ok().as_deref() != Some("CopyCat") {
        key.set_value("DisplayName", &"CopyCat")?;
    }
    Ok(())
}

fn build(title: &str, body: &str, cfg: &NotificationsCfg) -> Notification {
    let mut n = Notification::new();
    n.summary(title)
        .body(body)
        .timeout(Timeout::Milliseconds(cfg.duration_ms));
    #[cfg(windows)]
    {
        // Fall back to PowerShell's id (always registered) if ours can't be written.
        let id = if register_aumid().is_ok() { AUMID } else { POWERSHELL_AUMID };
        n.app_id(id);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        n.appname("CopyCat").icon("edit-copy");
    }
    if cfg.sound {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            n.sound_name("Default");
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            n.sound_name("message-new-instant");
        }
    }
    n
}

/// Show a toast. With `clear_action` (Linux/Windows) the toast gets a
/// "Clear clipboard" button, served by a short-lived helper process that
/// outlives this one.
pub fn show(title: &str, body: &str, cfg: &NotificationsCfg, clear_action: bool) -> Result<(), String> {
    #[cfg(any(target_os = "linux", windows))]
    if clear_action && spawn_helper(title, body, cfg).is_ok() {
        return Ok(());
    }
    let _ = clear_action;
    let result = build(title, body, cfg)
        .show()
        .map(|_| ())
        .map_err(|e| e.to_string());
    // Give the shell a moment to take the toast before this process exits.
    #[cfg(windows)]
    std::thread::sleep(std::time::Duration::from_millis(250));
    result
}

#[cfg(any(target_os = "linux", windows))]
fn spawn_helper(title: &str, body: &str, cfg: &NotificationsCfg) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("--toast-helper")
        .env("CPCAT_TOAST_TITLE", title)
        .env("CPCAT_TOAST_BODY", body)
        .env("CPCAT_TOAST_MS", cfg.duration_ms.to_string())
        .env("CPCAT_TOAST_SOUND", if cfg.sound { "1" } else { "0" })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
        cmd.creation_flags(0x0800_0000 | 0x0000_0200);
    }
    cmd.spawn().map(|_| ())
}

/// Entry point of `cpcat --toast-helper`.
pub fn run_toast_helper() {
    #[cfg(any(target_os = "linux", windows))]
    {
        // Never linger: a toast that is never dismissed must not leak a process.
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(60));
            std::process::exit(0);
        });
        let title = std::env::var("CPCAT_TOAST_TITLE").unwrap_or_default();
        let body = std::env::var("CPCAT_TOAST_BODY").unwrap_or_default();
        let cfg = NotificationsCfg {
            duration_ms: std::env::var("CPCAT_TOAST_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(3000),
            sound: std::env::var("CPCAT_TOAST_SOUND").map_or(false, |v| v == "1"),
            ..NotificationsCfg::default()
        };
        let mut n = build(&title, &body, &cfg);
        n.action("clear", "Clear clipboard");
        if let Ok(handle) = n.show() {
            handle.wait_for_action(|action| {
                if action == "clear" {
                    let _ = crate::clipboard::clear();
                }
            });
        }
    }
}
