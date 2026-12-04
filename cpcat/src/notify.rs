//! Native toast notifications. Every failure is swallowed: a missing
//! notification daemon must never turn a successful copy into an error.

use crate::config::NotificationsCfg;
use notify_rust::{Notification, Timeout};

fn build(title: &str, body: &str, cfg: &NotificationsCfg) -> Notification {
    let mut n = Notification::new();
    n.summary(title)
        .body(body)
        .timeout(Timeout::Milliseconds(cfg.duration_ms));
    #[cfg(target_os = "windows")]
    {
        n.app_id("CopyCat.Utility");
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

/// Show a toast. With `clear_action`, Linux toasts get a "Clear clipboard"
/// button (handled by a short-lived helper process).
pub fn show(title: &str, body: &str, cfg: &NotificationsCfg, clear_action: bool) {
    #[cfg(target_os = "linux")]
    if clear_action && spawn_helper(title, body, cfg).is_ok() {
        return;
    }
    let _ = clear_action;
    let _ = build(title, body, cfg).show();
}

#[cfg(target_os = "linux")]
fn spawn_helper(title: &str, body: &str, cfg: &NotificationsCfg) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    Command::new(std::env::current_exe()?)
        .arg("--toast-helper")
        .env("CPCAT_TOAST_TITLE", title)
        .env("CPCAT_TOAST_BODY", body)
        .env("CPCAT_TOAST_MS", cfg.duration_ms.to_string())
        .env("CPCAT_TOAST_SOUND", if cfg.sound { "1" } else { "0" })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|_| ())
}

/// Entry point of `cpcat --toast-helper`.
pub fn run_toast_helper() {
    #[cfg(target_os = "linux")]
    {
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
