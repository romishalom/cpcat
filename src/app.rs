//! Orchestration: config -> resolve inputs -> guardrails -> format ->
//! clipboard/stdout -> terminal summary + toast.

use crate::cli::{Cli, Command};
use crate::config::{Config, NotificationsCfg, ToastAction};
use crate::engine::{self, LoadOptions, Loaded, SkipReason, Skipped, Source, SourceKind};
use crate::format::{self, Format, RenderOptions};
use crate::util::{estimate_tokens, fmt_int, human_limit, human_size, plural, unescape};
use crate::{clipboard, config_cmd, install, notify, walk};
use anyhow::{bail, Result};
use clap::Parser;
use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

/// Entry point for the `cpcat` binary.
pub fn run<I, T>(args: I) -> ExitCode
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = Cli::parse_from(args);
    let gui = cli.gui_handler;
    match execute(cli) {
        Ok(code) => code,
        Err(err) => {
            if gui {
                let _ = notify::show("CopyCat: Error", &format!("{err:#}"), &NotificationsCfg::default(), false);
            } else {
                eprintln!("cpcat: error: {err:#}");
            }
            ExitCode::from(1)
        }
    }
}

/// Entry point for the headless `CopyCat` shim: behaves like
/// `cpcat --gui-handler <args>`.
pub fn run_gui_handler() -> ExitCode {
    let mut args: Vec<OsString> = std::env::args_os().collect();
    let internal = args.iter().any(|a| {
        matches!(
            a.to_str(),
            Some("--gui-handler") | Some("--daemon-hold") | Some("--toast-helper")
        )
    });
    if !internal {
        let at = 1.min(args.len());
        args.insert(at, "--gui-handler".into());
    }
    run(args)
}

fn execute(cli: Cli) -> Result<ExitCode> {
    if cli.daemon_hold {
        return Ok(ExitCode::from(clipboard::run_daemon()));
    }
    if cli.toast_helper {
        notify::run_toast_helper();
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(Command::Config { action }) = &cli.command {
        return config_cmd::run(action);
    }
    if cli.install_context {
        println!("{}", install::install()?);
        return Ok(ExitCode::SUCCESS);
    }
    if cli.uninstall_context {
        println!("{}", install::uninstall()?);
        return Ok(ExitCode::SUCCESS);
    }
    let cfg = Config::load()?;
    run_copy(cli, cfg)
}

// ------------------------------------------------------------------ reports --

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Success,
    Warning,
    Blocked,
    Error,
}

struct Report {
    kind: Kind,
    title: String,
    body: String,
    /// Lines for the terminal (stderr) in CLI mode.
    terminal: Vec<String>,
}

fn list(names: &[String]) -> String {
    if names.len() > 3 {
        format!("{}, …", names[..3].join(", "))
    } else {
        names.join(", ")
    }
}

fn skip_phrases(skipped: &[Skipped]) -> Vec<String> {
    let (mut bin, mut big, mut unread, mut nf, mut nm) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for s in skipped {
        match &s.reason {
            SkipReason::Binary => bin.push(s.name.clone()),
            SkipReason::TooLarge { .. } => big.push(s.name.clone()),
            SkipReason::Unreadable(m) => unread.push(format!("{} ({m})", s.name)),
            SkipReason::NotFound => nf.push(s.name.clone()),
            SkipReason::NoMatch => nm.push(s.name.clone()),
        }
    }
    let mut out = Vec::new();
    if !bin.is_empty() {
        out.push(format!("Skipped {} binary file{} ({})", bin.len(), plural(bin.len()), list(&bin)));
    }
    if !big.is_empty() {
        out.push(format!(
            "Skipped {} file{} over the size limit ({})",
            big.len(),
            plural(big.len()),
            list(&big)
        ));
    }
    if !unread.is_empty() {
        out.push(format!("Could not read {}", list(&unread)));
    }
    if !nf.is_empty() {
        out.push(format!("Not found: {}", list(&nf)));
    }
    if !nm.is_empty() {
        out.push(format!("No files matched {}", list(&nm)));
    }
    out
}

fn describe(s: &Skipped) -> String {
    match &s.reason {
        SkipReason::Binary => format!("\"{}\" appears to be a binary file.", s.name),
        SkipReason::TooLarge { size, limit } => format!(
            "\"{}\" ({}) exceeds the {} per-file safety limit.",
            s.name,
            human_size(*size),
            human_limit(*limit)
        ),
        SkipReason::Unreadable(m) => format!("Failed to read \"{}\": {m}.", s.name),
        SkipReason::NotFound => format!("File not found: \"{}\".", s.name),
        SkipReason::NoMatch => format!("No files matched \"{}\".", s.name),
    }
}

fn failure_report(skipped: &[Skipped], blocked: Option<&str>) -> Report {
    let (kind, body) = if let Some(msg) = blocked {
        (Kind::Blocked, msg.to_string())
    } else if let Some(s) = skipped.iter().find(|s| {
        matches!(
            s.reason,
            SkipReason::Unreadable(_) | SkipReason::NotFound | SkipReason::NoMatch
        )
    }) {
        (Kind::Error, describe(s))
    } else if let Some(s) = skipped.first() {
        (Kind::Blocked, describe(s))
    } else {
        (Kind::Error, "Nothing to copy: no files matched.".to_string())
    };
    let title = if kind == Kind::Blocked { "CopyCat: Copy Blocked" } else { "CopyCat: Error" };
    Report {
        kind,
        title: title.into(),
        terminal: vec![body.clone()],
        body,
    }
}

fn success_report(
    loaded: &[Loaded],
    payload: &str,
    skipped: &[Skipped],
    redactions: usize,
    cfg: &Config,
    verb: &str,
) -> Report {
    let n = loaded.len();
    let size = human_size(payload.len() as u64);
    let tokens = if cfg.notifications.show_token_estimate {
        format!(" • ~{} tokens", fmt_int(estimate_tokens(payload)))
    } else {
        String::new()
    };
    let what = if n == 1 {
        format!("\"{}\"", loaded[0].filename)
    } else {
        format!("{n} files")
    };
    let summary = format!("{verb} {what} ({size}{tokens})");
    let toast_ok = if n == 1 { format!("{verb} {what} ({size})") } else { summary.clone() };

    let mut phrases = skip_phrases(skipped);
    if redactions > 0 {
        phrases.push(format!(
            "Redacted {redactions} potential secret{}",
            plural(redactions)
        ));
    }
    let mut terminal = vec![summary];
    if phrases.is_empty() {
        Report {
            kind: Kind::Success,
            title: if n == 1 { "CopyCat: Copied" } else { "CopyCat: Files Copied" }.into(),
            body: toast_ok,
            terminal,
        }
    } else {
        let body = format!("{verb} {n} file{}. {}.", plural(n), phrases.join(". "));
        terminal.extend(phrases.iter().map(|p| format!("warning: {p}")));
        Report {
            kind: Kind::Warning,
            title: "CopyCat: Copied with Warnings".into(),
            body,
            terminal,
        }
    }
}

fn emit(report: &Report, cli: &Cli, cfg: &Config, copied: bool) -> ExitCode {
    let gui = cli.gui_handler;
    let ok = matches!(report.kind, Kind::Success | Kind::Warning);

    if !gui && !cli.quiet {
        for line in &report.terminal {
            if ok {
                eprintln!("{line}");
            } else {
                eprintln!("cpcat: {line}");
            }
        }
    }

    // GUI runs have no terminal, so problems always toast even when success toasts are off.
    let toast = if cli.quiet {
        false
    } else if gui {
        cfg.handler.show_toast || report.kind != Kind::Success
    } else {
        cli.notify || cfg.cli.show_toast
    };
    if toast {
        let clear = gui && ok && copied && cfg.handler.toast_action == ToastAction::ClearClipboard;
        if let Err(e) = notify::show(&report.title, &report.body, &cfg.notifications, clear) {
            // Only the CLI has somewhere to report this; GUI runs have no terminal.
            if !gui {
                eprintln!("cpcat: warning: could not show notification: {e}");
            }
        }
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

// --------------------------------------------------------------------- core --

fn is_cpcat(src: &Source) -> bool {
    match &src.kind {
        SourceKind::File(p) => p
            .extension()
            .map_or(false, |e| e.eq_ignore_ascii_case("cpcat")),
        SourceKind::Stdin => false,
    }
}

fn run_copy(cli: Cli, cfg: Config) -> Result<ExitCode> {
    let gui = cli.gui_handler;
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    let mut inputs = cli.paths.clone();
    if inputs.is_empty() {
        if gui {
            bail!("No files were provided.");
        }
        if std::io::stdin().is_terminal() {
            eprintln!("cpcat: no input; pass files, directories or globs, or pipe text to stdin.\nTry `cpcat --help`.");
            return Ok(ExitCode::from(2));
        }
        inputs.push("-".into());
    }

    let walk_opts = walk::WalkOptions {
        exclude: cli.exclude.clone(),
        global_exclude: cfg.filters.global_exclude.clone(),
        respect_ignore: cfg.filters.respect_gitignore && !cli.no_ignore,
        hidden: cli.hidden,
        max_depth: cli.max_depth,
    };
    let resolved = walk::resolve(&inputs, &walk_opts, &cwd)?;
    let multi_input = resolved.multi || inputs.len() > 1;

    // A lone `.cpcat` file is copied byte-for-byte unless the user asked for formatting.
    let explicit_format = cli.format.is_some() || cli.raw || cli.header || cli.tree || cli.line_numbers;
    let exact = !resolved.multi
        && resolved.sources.len() == 1
        && is_cpcat(&resolved.sources[0])
        && !explicit_format;

    let redactor = if cfg.guardrails.redact_secrets {
        engine::build_redactor(&cfg.guardrails.secret_patterns)?
    } else {
        None
    };
    let load = engine::load(
        &resolved.sources,
        &LoadOptions {
            guard: &cfg.guardrails,
            formatting: &cfg.formatting,
            force: cli.force,
            exact,
            redactor: redactor.as_ref(),
        },
    );
    let mut skipped = resolved.problems;
    skipped.extend(load.skipped);

    if load.loaded.is_empty() || load.blocked.is_some() {
        let report = failure_report(&skipped, load.blocked.as_deref());
        return Ok(emit(&report, &cli, &cfg, false));
    }
    let loaded = load.loaded;

    // ---- choose format --------------------------------------------------------
    let (single_fmt, multi_fmt, auto_tree) = if gui {
        (
            cfg.handler.single_file_format,
            cfg.handler.multi_file_format,
            cfg.handler.auto_tree_on_multi,
        )
    } else {
        (
            cfg.cli.single_file_format,
            cfg.cli.multi_file_format,
            cfg.cli.auto_tree_on_multi,
        )
    };
    let multi_mode = multi_input || loaded.len() > 1;
    let mut format = if let Some(f) = cli.format {
        f
    } else if cli.raw || exact {
        Format::Raw
    } else if multi_mode {
        multi_fmt
    } else {
        single_fmt
    };
    if cli.header && format == Format::Raw {
        format = if multi_fmt != Format::Raw { multi_fmt } else { Format::Comment };
    }
    let tree = cli.tree || (auto_tree && loaded.len() >= 2 && format != Format::Raw);
    let line_numbers = cli.line_numbers || (cfg.formatting.line_numbers && !exact);
    let separator = cli.separator.as_deref().map(unescape);

    let payload = format::render(
        &loaded,
        &RenderOptions {
            format,
            line_numbers,
            separator: separator.as_deref(),
            custom_header: &cfg.formatting.custom_header,
            custom_footer: &cfg.formatting.custom_footer,
            tree,
        },
    );

    let cap = cfg.guardrails.max_total_size_mb;
    if !cli.force && cap > 0.0 && payload.len() as f64 > cap * 1024.0 * 1024.0 {
        let report = failure_report(
            &skipped,
            Some(&format!(
                "The output ({}) exceeds the {} safety limit.",
                human_size(payload.len() as u64),
                human_limit((cap * 1024.0 * 1024.0) as u64)
            )),
        );
        return Ok(emit(&report, &cli, &cfg, false));
    }

    // ---- dry run ---------------------------------------------------------------
    if cli.dry_run {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "Matched {} file{}:", loaded.len(), plural(loaded.len()));
        for f in &loaded {
            let _ = writeln!(out, "  {:<48} {:>9}", f.display, human_size(f.size));
        }
        for p in skip_phrases(&skipped) {
            let _ = writeln!(out, "  ! {p}");
        }
        let _ = writeln!(
            out,
            "Output: {} • ~{} tokens (nothing was copied)",
            human_size(payload.len() as u64),
            fmt_int(estimate_tokens(&payload))
        );
        return Ok(ExitCode::SUCCESS);
    }

    // ---- deliver ---------------------------------------------------------------
    if cli.stdout {
        let mut out = std::io::stdout().lock();
        if let Err(e) = out.write_all(payload.as_bytes()).and_then(|_| out.flush()) {
            if e.kind() != std::io::ErrorKind::BrokenPipe {
                bail!("failed to write to stdout: {e}");
            }
        }
        let report = success_report(&loaded, &payload, &skipped, load.redactions, &cfg, "Printed");
        return Ok(emit(&report, &cli, &cfg, false));
    }

    if let Err(e) = clipboard::set_text(&payload) {
        let body = format!("{e:#}");
        let report = Report {
            kind: Kind::Error,
            title: "CopyCat: Error".into(),
            terminal: vec![body.clone()],
            body,
        };
        return Ok(emit(&report, &cli, &cfg, false));
    }
    let report = success_report(&loaded, &payload, &skipped, load.redactions, &cfg, "Copied");
    Ok(emit(&report, &cli, &cfg, true))
}
