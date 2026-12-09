//! Reading sources, applying guardrails and per-file transforms.

use crate::config::{FormattingCfg, GuardrailsCfg, LineEndings};
use crate::util::{human_limit, io_msg};
use anyhow::{Context, Result};
use regex::{NoExpand, Regex};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const REDACTED: &str = "[REDACTED_BY_COPYCAT]";

#[derive(Debug, Clone)]
pub enum SourceKind {
    File(PathBuf),
    Stdin,
}

#[derive(Debug, Clone)]
pub struct Source {
    pub display: String,
    pub kind: SourceKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    Binary,
    TooLarge { size: u64, limit: u64 },
    Unreadable(String),
    NotFound,
    NoMatch,
}

#[derive(Debug, Clone)]
pub struct Skipped {
    pub name: String,
    pub reason: SkipReason,
}

/// A file that passed the guardrails, already transformed.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub display: String,
    pub filename: String,
    pub ext: String,
    pub size: u64,
    pub text: String,
}

pub struct LoadOptions<'a> {
    pub guard: &'a GuardrailsCfg,
    pub formatting: &'a FormattingCfg,
    pub force: bool,
    /// Copy bytes untouched (no line-ending/whitespace changes).
    pub exact: bool,
    pub redactor: Option<&'a Regex>,
}

#[derive(Default)]
pub struct LoadOutcome {
    pub loaded: Vec<Loaded>,
    pub skipped: Vec<Skipped>,
    /// Set when the whole operation is refused (total size cap).
    pub blocked: Option<String>,
    pub redactions: usize,
}

/// Null bytes, or more than 5% invalid UTF-8 in the first 8 KiB => binary.
pub fn looks_binary(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(8192)];
    if head.is_empty() {
        return false;
    }
    if head.contains(&0) {
        return true;
    }
    let mut invalid = 0usize;
    let mut rest = head;
    while let Err(e) = std::str::from_utf8(rest) {
        let valid = e.valid_up_to();
        match e.error_len() {
            Some(n) => {
                invalid += n;
                rest = &rest[valid + n..];
            }
            // Truncated multi-byte sequence at the 8 KiB boundary: not an error.
            None => break,
        }
    }
    (invalid as f64) / (head.len() as f64) > 0.05
}

pub fn build_redactor(patterns: &[String]) -> Result<Option<Regex>> {
    if patterns.is_empty() {
        return Ok(None);
    }
    for p in patterns {
        Regex::new(p).with_context(|| format!("invalid secret pattern `{p}`"))?;
    }
    let joined = patterns
        .iter()
        .map(|p| format!("(?:{p})"))
        .collect::<Vec<_>>()
        .join("|");
    Ok(Some(Regex::new(&joined)?))
}

pub fn load(sources: &[Source], o: &LoadOptions) -> LoadOutcome {
    let mut out = LoadOutcome::default();
    let g = o.guard;
    let file_limit = (g.max_file_size_kb > 0).then(|| g.max_file_size_kb * 1024);
    let total_limit = (g.max_total_size_mb > 0.0).then(|| (g.max_total_size_mb * 1024.0 * 1024.0) as u64);
    let mut total: u64 = 0;

    for src in sources {
        let skip = |out: &mut LoadOutcome, reason: SkipReason| {
            out.skipped.push(Skipped {
                name: src.display.clone(),
                reason,
            })
        };

        let bytes = match &src.kind {
            SourceKind::File(p) => {
                let meta = match std::fs::metadata(p) {
                    Ok(m) => m,
                    Err(e) => {
                        skip(&mut out, SkipReason::Unreadable(io_msg(&e)));
                        continue;
                    }
                };
                if !o.force {
                    if let Some(limit) = file_limit {
                        if meta.len() > limit {
                            skip(&mut out, SkipReason::TooLarge { size: meta.len(), limit });
                            continue;
                        }
                    }
                    if let Some(cap) = total_limit {
                        if total + meta.len() > cap {
                            out.blocked = Some(format!(
                                "Copying these files would exceed the {} safety limit.",
                                human_limit(cap)
                            ));
                            break;
                        }
                    }
                }
                match std::fs::read(p) {
                    Ok(b) => b,
                    Err(e) => {
                        skip(&mut out, SkipReason::Unreadable(io_msg(&e)));
                        continue;
                    }
                }
            }
            SourceKind::Stdin => {
                let mut buf = Vec::new();
                if let Err(e) = std::io::stdin().lock().read_to_end(&mut buf) {
                    skip(&mut out, SkipReason::Unreadable(io_msg(&e)));
                    continue;
                }
                if !o.force {
                    if let Some(limit) = file_limit {
                        if buf.len() as u64 > limit {
                            skip(&mut out, SkipReason::TooLarge { size: buf.len() as u64, limit });
                            continue;
                        }
                    }
                    if let Some(cap) = total_limit {
                        if total + buf.len() as u64 > cap {
                            out.blocked = Some(format!(
                                "Copying these files would exceed the {} safety limit.",
                                human_limit(cap)
                            ));
                            break;
                        }
                    }
                }
                buf
            }
        };

        if g.skip_binary_files && !o.force && looks_binary(&bytes) {
            skip(&mut out, SkipReason::Binary);
            continue;
        }

        let size = bytes.len() as u64;
        total += size;
        let mut text = match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        };
        if !o.exact {
            text = transform(text, o.formatting);
        }
        if let Some(re) = o.redactor {
            let n = re.find_iter(&text).count();
            if n > 0 {
                text = re.replace_all(&text, NoExpand(REDACTED)).into_owned();
                out.redactions += n;
            }
        }

        let path = Path::new(&src.display);
        let filename = match &src.kind {
            SourceKind::Stdin => "stdin".to_string(),
            SourceKind::File(_) => path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| src.display.clone()),
        };
        let ext = path
            .extension()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        out.loaded.push(Loaded {
            display: src.display.clone(),
            filename,
            ext,
            size,
            text,
        });
    }
    out
}

fn transform(mut text: String, f: &FormattingCfg) -> String {
    if let Some(stripped) = text.strip_prefix('\u{feff}') {
        text = stripped.to_string();
    }
    match f.line_endings {
        LineEndings::Preserve => {}
        LineEndings::Lf => {
            if text.contains('\r') {
                text = text.replace("\r\n", "\n");
            }
        }
        LineEndings::Crlf => {
            text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        }
    }
    if f.trim_trailing_whitespace {
        text = trim_trailing_ws(&text);
    }
    text
}

fn trim_trailing_ws(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let (content, nl) = if let Some(c) = line.strip_suffix("\r\n") {
            (c, "\r\n")
        } else if let Some(c) = line.strip_suffix('\n') {
            (c, "\n")
        } else {
            (line, "")
        };
        out.push_str(content.trim_end_matches([' ', '\t']));
        out.push_str(nl);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_detection() {
        assert!(looks_binary(b"abc\0def"));
        assert!(!looks_binary("héllo wörld ✓".as_bytes()));
        assert!(!looks_binary(b""));
        let junk: Vec<u8> = (0..200).map(|i| 0x80 + (i % 0x40) as u8).collect();
        assert!(looks_binary(&junk));
    }

    #[test]
    fn trims() {
        assert_eq!(trim_trailing_ws("a  \r\nb\t\nc "), "a\r\nb\nc");
    }

    #[test]
    fn redacts() {
        let re = build_redactor(&["AKIA[0-9A-Z]{16}".to_string()]).unwrap().unwrap();
        let t = re.replace_all("key=AKIAABCDEFGHIJKLMNOP;", NoExpand(REDACTED));
        assert_eq!(t, format!("key={REDACTED};"));
    }
}
