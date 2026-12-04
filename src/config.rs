//! Hybrid configuration: defaults -> global config.toml -> project
//! `.cpcat.toml` -> `CPCAT_*` environment variables. (CLI flags are applied
//! last, in `app.rs`.)

use crate::format::Format;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use toml::{Table, Value};

pub const DEFAULT_CONFIG_TOML: &str = include_str!("default_config.toml");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineEndings {
    Lf,
    Crlf,
    Preserve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToastAction {
    None,
    ClearClipboard,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CliCfg {
    pub single_file_format: Format,
    pub multi_file_format: Format,
    pub auto_tree_on_multi: bool,
    pub show_toast: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HandlerCfg {
    pub single_file_format: Format,
    pub multi_file_format: Format,
    pub auto_tree_on_multi: bool,
    pub show_toast: bool,
    pub toast_action: ToastAction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FormattingCfg {
    pub trim_trailing_whitespace: bool,
    pub line_endings: LineEndings,
    pub line_numbers: bool,
    pub custom_header: String,
    pub custom_footer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationsCfg {
    pub duration_ms: u32,
    pub sound: bool,
    pub show_token_estimate: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GuardrailsCfg {
    pub max_total_size_mb: f64,
    pub max_file_size_kb: u64,
    pub skip_binary_files: bool,
    pub redact_secrets: bool,
    pub secret_patterns: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FiltersCfg {
    pub respect_gitignore: bool,
    pub global_exclude: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub cli: CliCfg,
    pub handler: HandlerCfg,
    pub formatting: FormattingCfg,
    pub notifications: NotificationsCfg,
    pub guardrails: GuardrailsCfg,
    pub filters: FiltersCfg,
}

impl Default for CliCfg {
    fn default() -> Self {
        Self {
            single_file_format: Format::Raw,
            multi_file_format: Format::Comment,
            auto_tree_on_multi: true,
            show_toast: false,
        }
    }
}

impl Default for HandlerCfg {
    fn default() -> Self {
        Self {
            single_file_format: Format::Raw,
            multi_file_format: Format::Comment,
            auto_tree_on_multi: false,
            show_toast: true,
            toast_action: ToastAction::ClearClipboard,
        }
    }
}

impl Default for FormattingCfg {
    fn default() -> Self {
        Self {
            trim_trailing_whitespace: false,
            line_endings: LineEndings::Lf,
            line_numbers: false,
            custom_header: "--- BEGIN FILE: {{path}} ({{lines}} lines) ---\n".into(),
            custom_footer: "\n--- END FILE: {{path}} ---\n\n".into(),
        }
    }
}

impl Default for NotificationsCfg {
    fn default() -> Self {
        Self {
            duration_ms: 3000,
            sound: false,
            show_token_estimate: true,
        }
    }
}

impl Default for GuardrailsCfg {
    fn default() -> Self {
        Self {
            max_total_size_mb: 5.0,
            max_file_size_kb: 1024,
            skip_binary_files: true,
            redact_secrets: false,
            secret_patterns: vec![
                "AKIA[0-9A-Z]{16}".into(),
                "-----BEGIN (RSA|EC|OPENSSH) PRIVATE KEY-----".into(),
            ],
        }
    }
}

impl Default for FiltersCfg {
    fn default() -> Self {
        Self {
            respect_gitignore: true,
            global_exclude: [
                ".git/**",
                "node_modules/**",
                "target/**",
                "dist/**",
                "*.lock",
                "package-lock.json",
                ".env*",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
        }
    }
}

impl Config {
    /// Resolve every layer except CLI flags.
    pub fn load() -> Result<Config> {
        let table = load_table()?;
        Value::Table(table)
            .try_into::<Config>()
            .context("invalid configuration")
    }
}

/// The built-in defaults as a TOML table.
pub fn default_table() -> Table {
    match Value::try_from(Config::default()) {
        Ok(Value::Table(t)) => t,
        _ => Table::new(),
    }
}

/// Platform config path. `CPCAT_CONFIG` overrides it (handy for tests).
pub fn config_path() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("CPCAT_CONFIG") {
        return Ok(PathBuf::from(p));
    }
    let base = directories::BaseDirs::new().context("cannot determine the config directory")?;
    // Windows: %APPDATA%\CopyCat, macOS: ~/Library/Application Support/CopyCat,
    // Linux: ~/.config/copycat
    let app = if cfg!(any(windows, target_os = "macos")) {
        "CopyCat"
    } else {
        "copycat"
    };
    Ok(base.config_dir().join(app).join("config.toml"))
}

/// Merged table of all layers (defaults, global, project, env).
pub fn load_table() -> Result<Table> {
    let defaults = default_table();
    let mut merged = defaults.clone();

    let global = config_path()?;
    if let Some(t) = read_table(&global)? {
        merge(&mut merged, t);
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    for p in project_files(&cwd) {
        if let Some(t) = read_table(&p)? {
            merge(&mut merged, t);
        }
    }
    merge(&mut merged, env_overrides(&defaults)?);
    Ok(merged)
}

fn read_table(path: &Path) -> Result<Option<Table>> {
    match std::fs::read_to_string(path) {
        Ok(s) => {
            let t = s
                .parse::<Table>()
                .with_context(|| format!("failed to parse {}", path.display()))?;
            Ok(Some(t))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(anyhow!("failed to read {}: {e}", path.display())),
    }
}

/// `.cpcat.toml` in the Git root (applied first) and in the cwd (applied last).
fn project_files(cwd: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let git_root = cwd.ancestors().find(|a| a.join(".git").exists());
    if let Some(root) = git_root {
        if root != cwd {
            out.push(root.join(".cpcat.toml"));
        }
    }
    out.push(cwd.join(".cpcat.toml"));
    out
}

fn merge(base: &mut Table, over: Table) {
    for (k, v) in over {
        match v {
            Value::Table(o) => match base.get_mut(&k) {
                Some(Value::Table(b)) => merge(b, o),
                _ => {
                    base.insert(k, Value::Table(o));
                }
            },
            other => {
                base.insert(k, other);
            }
        }
    }
}

/// `CPCAT_<SECTION>_<KEY>=value`, e.g. `CPCAT_CLI_SINGLE_FILE_FORMAT=comment`.
fn env_overrides(defaults: &Table) -> Result<Table> {
    let mut out = Table::new();
    for (name, raw) in std::env::vars() {
        let Some(rest) = name.strip_prefix("CPCAT_") else {
            continue;
        };
        let rest = rest.to_ascii_lowercase();
        let Some((section, key)) = rest.split_once('_') else {
            continue;
        };
        let Some(Value::Table(sec)) = defaults.get(section) else {
            continue;
        };
        let Some(def) = sec.get(key) else {
            continue;
        };
        let parsed = parse_like(def, &raw).with_context(|| format!("bad value in ${name}"))?;
        let entry = out
            .entry(section.to_string())
            .or_insert_with(|| Value::Table(Table::new()));
        if let Value::Table(t) = entry {
            t.insert(key.to_string(), parsed);
        }
    }
    Ok(out)
}

/// Parse `raw` into the same TOML type as `like`. Arrays are comma separated.
pub fn parse_like(like: &Value, raw: &str) -> Result<Value> {
    Ok(match like {
        Value::Boolean(_) => match raw.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Value::Boolean(true),
            "false" | "0" | "no" | "off" => Value::Boolean(false),
            _ => bail!("expected true or false, got `{raw}`"),
        },
        Value::Integer(_) => Value::Integer(
            raw.trim()
                .parse()
                .map_err(|_| anyhow!("expected an integer, got `{raw}`"))?,
        ),
        Value::Float(_) => Value::Float(
            raw.trim()
                .parse()
                .map_err(|_| anyhow!("expected a number, got `{raw}`"))?,
        ),
        Value::Array(_) => Value::Array(
            raw.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| Value::String(s.to_string()))
                .collect(),
        ),
        _ => Value::String(raw.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_matches_builtin_defaults() {
        let from_file: Config = toml::from_str(DEFAULT_CONFIG_TOML).expect("template parses");
        let a = toml::to_string(&from_file).unwrap();
        let b = toml::to_string(&Config::default()).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn merge_is_deep() {
        let mut base = default_table();
        let over: Table = "[cli]\nshow_toast = true\n".parse().unwrap();
        merge(&mut base, over);
        let cfg: Config = Value::Table(base).try_into().unwrap();
        assert!(cfg.cli.show_toast);
        assert_eq!(cfg.cli.multi_file_format, Format::Comment);
    }

    #[test]
    fn parse_like_types() {
        assert_eq!(
            parse_like(&Value::Boolean(false), "yes").unwrap(),
            Value::Boolean(true)
        );
        assert!(parse_like(&Value::Integer(1), "x").is_err());
        assert_eq!(
            parse_like(&Value::Array(vec![]), "a, b").unwrap(),
            Value::Array(vec![Value::String("a".into()), Value::String("b".into())])
        );
    }
}
