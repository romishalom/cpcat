//! `--install-context` / `--uninstall-context`: register the `.cpcat`
//! association and an "Open With"/context-menu entry for the current user.
//! No administrator rights are needed on any platform.

#[allow(unused_imports)]
use anyhow::{anyhow, bail, Context, Result};
use std::path::PathBuf;
use std::process::Command;

/// The binary the OS should launch: the headless `CopyCat` shim when it sits
/// next to `cpcat` (needed on Windows to avoid a console flash), else `cpcat`.
fn handler_exe() -> Result<PathBuf> {
    let me = std::env::current_exe()?.canonicalize()?;
    if let Some(dir) = me.parent() {
        let shim = dir.join(if cfg!(windows) { "CopyCat.exe" } else { "CopyCat" });
        if cfg!(windows) && shim.exists() {
            return Ok(shim);
        }
    }
    Ok(me)
}

pub fn install() -> Result<String> {
    let exe = handler_exe()?;
    #[cfg(target_os = "windows")]
    return windows::install(&exe);
    #[cfg(target_os = "macos")]
    return macos::install(&exe);
    #[cfg(all(unix, not(target_os = "macos")))]
    return linux::install(&exe);
    #[allow(unreachable_code)]
    {
        let _ = exe;
        bail!("unsupported platform")
    }
}

pub fn uninstall() -> Result<String> {
    #[cfg(target_os = "windows")]
    return windows::uninstall();
    #[cfg(target_os = "macos")]
    return macos::uninstall();
    #[cfg(all(unix, not(target_os = "macos")))]
    return linux::uninstall();
    #[allow(unreachable_code)]
    {
        bail!("unsupported platform")
    }
}

#[allow(dead_code)]
fn run_quiet(prog: &str, args: &[&str]) -> bool {
    Command::new(prog)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_or(false, |s| s.success())
}

// ------------------------------------------------------------------ Linux ---
#[cfg(all(unix, not(target_os = "macos")))]
mod linux {
    use super::*;

    fn dirs() -> Result<(PathBuf, PathBuf)> {
        let base = directories::BaseDirs::new().context("cannot determine home directory")?;
        let data = base.data_dir().to_path_buf(); // ~/.local/share
        Ok((data.join("applications"), data.join("mime")))
    }

    /// Quote a path for the `Exec=` key of a .desktop file.
    fn exec_quote(p: &str) -> String {
        let mut s = String::from("\"");
        for c in p.chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                s.push('\\');
            }
            s.push(c);
        }
        s.push('"');
        s
    }

    pub fn install(exe: &std::path::Path) -> Result<String> {
        let (apps, mime) = dirs()?;
        std::fs::create_dir_all(&apps)?;
        std::fs::create_dir_all(mime.join("packages"))?;

        let desktop = format!(
            "[Desktop Entry]\nType=Application\nName=CopyCat\nGenericName=Copy file contents\n\
Comment=Copy file contents to the clipboard\nExec={} --gui-handler %F\nIcon=edit-copy\n\
Terminal=false\nNoDisplay=false\nCategories=Utility;\nMimeType=application/x-cpcat;text/plain;\n",
            exec_quote(&exe.to_string_lossy())
        );
        let desktop_path = apps.join("copycat.desktop");
        std::fs::write(&desktop_path, desktop)?;

        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-cpcat">
    <comment>CopyCat snippet</comment>
    <sub-class-of type="text/plain"/>
    <glob pattern="*.cpcat"/>
  </mime-type>
</mime-info>
"#;
        std::fs::write(mime.join("packages").join("cpcat.xml"), xml)?;

        let mut notes = Vec::new();
        if !run_quiet("update-mime-database", &[&mime.to_string_lossy()]) {
            notes.push("update-mime-database not available; log out and in to refresh MIME types");
        }
        run_quiet("update-desktop-database", &[&apps.to_string_lossy()]);
        if !run_quiet("xdg-mime", &["default", "copycat.desktop", "application/x-cpcat"]) {
            notes.push("could not set CopyCat as the default for .cpcat (xdg-mime missing)");
        }
        let mut msg = format!(
            "Installed {}\nDouble-click a .cpcat file, or use Open With > CopyCat on any file.",
            desktop_path.display()
        );
        for n in notes {
            msg.push_str(&format!("\nnote: {n}"));
        }
        Ok(msg)
    }

    pub fn uninstall() -> Result<String> {
        let (apps, mime) = dirs()?;
        let _ = std::fs::remove_file(apps.join("copycat.desktop"));
        let _ = std::fs::remove_file(mime.join("packages").join("cpcat.xml"));
        run_quiet("update-mime-database", &[&mime.to_string_lossy()]);
        run_quiet("update-desktop-database", &[&apps.to_string_lossy()]);
        Ok("Removed the CopyCat desktop entry and .cpcat MIME type".into())
    }
}

// ------------------------------------------------------------------ macOS ---
#[cfg(target_os = "macos")]
mod macos {
    use super::*;

    fn app_path() -> Result<PathBuf> {
        let home = directories::BaseDirs::new().context("cannot determine home directory")?;
        Ok(home.home_dir().join("Applications").join("CopyCat.app"))
    }

    fn applescript_escape(s: &str) -> String {
        s.replace('\\', "\\\\").replace('"', "\\\"")
    }

    /// Finder delivers files to apps as Apple Events, not argv, so the bundle
    /// is a small AppleScript droplet that forwards them to `cpcat --gui-handler`.
    pub fn install(exe: &std::path::Path) -> Result<String> {
        let app = app_path()?;
        if let Some(parent) = app.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let script = format!(
            "on open theFiles\n\
             \tset argList to \"\"\n\
             \trepeat with f in theFiles\n\
             \t\tset argList to argList & \" \" & quoted form of POSIX path of f\n\
             \tend repeat\n\
             \tdo shell script (quoted form of \"{}\") & \" --gui-handler\" & argList & \" >/dev/null 2>&1\"\n\
             end open\n\n\
             on run\n\
             end run\n",
            applescript_escape(&exe.to_string_lossy())
        );
        let tmp = std::env::temp_dir().join("copycat-handler.applescript");
        std::fs::write(&tmp, script)?;
        let _ = std::fs::remove_dir_all(&app);
        let status = Command::new("osacompile")
            .arg("-o")
            .arg(&app)
            .arg(&tmp)
            .status()
            .context("osacompile not found")?;
        let _ = std::fs::remove_file(&tmp);
        if !status.success() {
            bail!("osacompile failed to build {}", app.display());
        }
        let plist = app.join("Contents").join("Info.plist");
        let plist_s = plist.to_string_lossy().into_owned();
        // Run headless (no Dock icon) and name the bundle.
        run_quiet("/usr/libexec/PlistBuddy", &["-c", "Add :LSUIElement bool true", &plist_s]);
        run_quiet("/usr/libexec/PlistBuddy", &["-c", "Set :CFBundleName CopyCat", &plist_s]);
        run_quiet("codesign", &["--force", "--deep", "--sign", "-", &app.to_string_lossy()]);
        run_quiet(
            "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister",
            &["-f", &app.to_string_lossy()],
        );
        Ok(format!(
            "Installed {}\nTo make .cpcat files open with CopyCat on double-click: Finder > Get Info > Open with > CopyCat > Change All.",
            app.display()
        ))
    }

    pub fn uninstall() -> Result<String> {
        let app = app_path()?;
        std::fs::remove_dir_all(&app).map_err(|e| anyhow!("could not remove {}: {e}", app.display()))?;
        Ok(format!("Removed {}", app.display()))
    }
}

// ---------------------------------------------------------------- Windows ---
#[cfg(target_os = "windows")]
mod windows {
    use super::*;

    const CLASSES: &str = r"HKCU\Software\Classes";

    fn reg_add(key: &str, name: Option<&str>, value: &str) -> Result<()> {
        let mut c = Command::new("reg");
        c.args(["add", key]);
        match name {
            Some(n) => {
                c.args(["/v", n]);
            }
            None => {
                c.arg("/ve");
            }
        }
        c.args(["/t", "REG_SZ", "/d", value, "/f"]);
        let ok = c
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?
            .success();
        if !ok {
            bail!("failed to write registry key {key}");
        }
        Ok(())
    }

    pub fn install(exe: &std::path::Path) -> Result<String> {
        let exe_s = exe.to_string_lossy().into_owned();
        let exe_name = exe.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let cmd = format!("\"{exe_s}\" --gui-handler \"%1\"");

        // .cpcat file association (per-user, no admin rights).
        reg_add(&format!(r"{CLASSES}\.cpcat"), None, "CopyCat.File")?;
        reg_add(&format!(r"{CLASSES}\.cpcat"), Some("Content Type"), "text/plain")?;
        reg_add(&format!(r"{CLASSES}\.cpcat"), Some("PerceivedType"), "text")?;
        reg_add(&format!(r"{CLASSES}\CopyCat.File"), None, "CopyCat Snippet")?;
        reg_add(&format!(r"{CLASSES}\CopyCat.File\DefaultIcon"), None, &format!("{exe_s},0"))?;
        reg_add(&format!(r"{CLASSES}\CopyCat.File\shell\open\command"), None, &cmd)?;

        // "Open with" list entry for every file type.
        reg_add(&format!(r"{CLASSES}\Applications\{exe_name}\shell\open\command"), None, &cmd)?;
        reg_add(&format!(r"{CLASSES}\Applications\{exe_name}"), Some("FriendlyAppName"), "CopyCat")?;

        // Right-click context menu on all files; one invocation for a multi-selection.
        let verb = format!(r"{CLASSES}\*\shell\CopyCat");
        reg_add(&verb, None, "Copy contents with CopyCat")?;
        reg_add(&verb, Some("Icon"), &exe_s)?;
        reg_add(&verb, Some("MultiSelectModel"), "Player")?;
        reg_add(&format!(r"{verb}\command"), None, &cmd)?;

        // AppUserModelID so toasts show the CopyCat name/icon.
        let aumid = format!(r"{CLASSES}\AppUserModelId\CopyCat.Utility");
        reg_add(&aumid, Some("DisplayName"), "CopyCat")?;
        reg_add(&aumid, Some("IconUri"), &exe_s)?;

        Ok(format!(
            "Registered {exe_s}\nDouble-click a .cpcat file, or right-click any file > Copy contents with CopyCat.\n\
             If the menu entry does not show up immediately, restart Explorer."
        ))
    }

    pub fn uninstall() -> Result<String> {
        for key in [
            format!(r"{CLASSES}\.cpcat"),
            format!(r"{CLASSES}\CopyCat.File"),
            format!(r"{CLASSES}\Applications\CopyCat.exe"),
            format!(r"{CLASSES}\Applications\cpcat.exe"),
            format!(r"{CLASSES}\*\shell\CopyCat"),
            format!(r"{CLASSES}\AppUserModelId\CopyCat.Utility"),
        ] {
            run_quiet("reg", &["delete", &key, "/f"]);
        }
        Ok("Removed CopyCat registry entries".into())
    }
}
