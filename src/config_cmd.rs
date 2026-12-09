//! `cpcat config <init|edit|set|get|path|reset>`

use crate::cli::ConfigAction;
use crate::config::{self, config_path, default_table, parse_like, Config, DEFAULT_CONFIG_TOML};
use anyhow::{anyhow, bail, Context, Result};
use std::path::Path;
use std::process::{Command, ExitCode};
use toml::Value;

pub fn run(action: &ConfigAction) -> Result<ExitCode> {
    match action {
        ConfigAction::Init => init()?,
        ConfigAction::Edit => edit()?,
        ConfigAction::Set { key, value } => set(key, value)?,
        ConfigAction::Get { key } => get(key)?,
        ConfigAction::Path => println!("{}", config_path()?.display()),
        ConfigAction::Reset => reset()?,
    }
    Ok(ExitCode::SUCCESS)
}

fn write_default(path: &Path) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    std::fs::write(path, DEFAULT_CONFIG_TOML)
        .with_context(|| format!("cannot write {}", path.display()))
}

fn init() -> Result<()> {
    let path = config_path()?;
    if path.exists() {
        println!("Config already exists: {}", path.display());
    } else {
        write_default(&path)?;
        println!("Created {}", path.display());
    }
    Ok(())
}

fn reset() -> Result<()> {
    let path = config_path()?;
    write_default(&path)?;
    println!("Reset {} to factory defaults", path.display());
    Ok(())
}

fn edit() -> Result<()> {
    let path = config_path()?;
    if !path.exists() {
        write_default(&path)?;
    }
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .ok()
        .filter(|s| !s.trim().is_empty());
    let status = match editor {
        Some(ed) => {
            let mut parts = ed.split_whitespace();
            let prog = parts.next().unwrap_or("vi");
            Command::new(prog).args(parts).arg(&path).status()
        }
        None => {
            if cfg!(windows) {
                Command::new("notepad").arg(&path).status()
            } else if cfg!(target_os = "macos") {
                Command::new("open").arg("-t").arg(&path).status()
            } else {
                Command::new("xdg-open").arg(&path).status()
            }
        }
    }
    .context("could not launch an editor (set $EDITOR)")?;
    if !status.success() {
        bail!("editor exited with {status}");
    }
    Ok(())
}

fn split_key(key: &str) -> Result<(&str, &str)> {
    key.split_once('.')
        .ok_or_else(|| anyhow!("key must look like <section>.<key>, e.g. cli.show_toast"))
}

fn set(key: &str, value: &str) -> Result<()> {
    let (section, name) = split_key(key)?;
    let defaults = default_table();
    let like = defaults
        .get(section)
        .and_then(Value::as_table)
        .and_then(|t| t.get(name))
        .ok_or_else(|| anyhow!("unknown setting `{key}`"))?;
    let parsed = parse_like(like, value)?;

    let path = config_path()?;
    if !path.exists() {
        write_default(&path)?;
    }
    let text = std::fs::read_to_string(&path)?;
    let mut doc = text
        .parse::<toml_edit::DocumentMut>()
        .with_context(|| format!("failed to parse {}", path.display()))?;
    if !doc.contains_key(section) {
        doc[section] = toml_edit::table();
    }
    doc[section][name] = to_edit_item(&parsed);
    let new_text = doc.to_string();

    // Validate before writing so a typo like `format = "yaml"` can't brick the config.
    let check = new_text
        .parse::<toml::Table>()
        .map_err(|e| anyhow!("{e}"))?;
    Value::Table(check)
        .try_into::<Config>()
        .map_err(|e| anyhow!("invalid value for `{key}`: {e}"))?;

    std::fs::write(&path, new_text)?;
    println!("{key} = {}", display_value(&parsed));
    Ok(())
}

fn to_edit_item(v: &Value) -> toml_edit::Item {
    match v {
        Value::Boolean(b) => toml_edit::value(*b),
        Value::Integer(i) => toml_edit::value(*i),
        Value::Float(f) => toml_edit::value(*f),
        Value::String(s) => toml_edit::value(s.as_str()),
        Value::Array(a) => {
            let mut arr = toml_edit::Array::new();
            for item in a {
                if let Value::String(s) = item {
                    arr.push(s.as_str());
                }
            }
            toml_edit::value(arr)
        }
        other => toml_edit::value(other.to_string()),
    }
}

fn display_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn get(key: &str) -> Result<()> {
    let (section, name) = split_key(key)?;
    let table = config::load_table()?;
    let v = table
        .get(section)
        .and_then(Value::as_table)
        .and_then(|t| t.get(name))
        .ok_or_else(|| anyhow!("unknown setting `{key}`"))?;
    println!("{}", display_value(v));
    Ok(())
}
