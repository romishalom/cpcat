use std::path::Path;

/// Human readable size, e.g. `4.2 KB`.
pub fn human_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < KB * KB {
        format!("{:.1} KB", b / KB)
    } else if b < KB * KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else {
        format!("{:.1} GB", b / (KB * KB * KB))
    }
}

/// Like [`human_size`] but drops a useless `.0` (`1 MB`, not `1.0 MB`).
pub fn human_limit(bytes: u64) -> String {
    human_size(bytes).replace(".0 ", " ")
}

/// `4600` -> `4,600`.
pub fn fmt_int(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Fast LLM token heuristic: roughly four characters per token.
pub fn estimate_tokens(text: &str) -> u64 {
    (text.chars().count() as u64 + 3) / 4
}

/// Path as a `/`-separated string (Windows separators are normalised).
pub fn path_str(p: &Path) -> String {
    let s = p.to_string_lossy();
    if cfg!(windows) {
        s.replace('\\', "/")
    } else {
        s.into_owned()
    }
}

/// Path shown to the user: relative to `cwd` when possible, no leading `./`.
pub fn display_path(p: &Path, cwd: &Path) -> String {
    let rel = if p.is_absolute() {
        p.strip_prefix(cwd).unwrap_or(p)
    } else {
        p
    };
    let s = path_str(rel);
    match s.strip_prefix("./") {
        Some(rest) => rest.to_string(),
        None => s,
    }
}

/// `Permission denied (os error 13)` -> `Permission denied`.
pub fn io_msg(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.find(" (os error") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

/// Interpret `\n`, `\t`, `\r` and `\\` in a user supplied separator.
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Windows `canonicalize()` returns `\\?\C:\...` (verbatim) paths, which the shell
/// cannot launch from a registry command. Turn them back into normal paths.
pub fn strip_verbatim(p: std::path::PathBuf) -> std::path::PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return std::path::PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return std::path::PathBuf::from(rest);
    }
    p
}

pub fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(human_size(10), "10 B");
        assert_eq!(human_size(4300), "4.2 KB");
        assert_eq!(human_limit(1024 * 1024), "1 MB");
        assert_eq!(fmt_int(4600), "4,600");
        assert_eq!(fmt_int(12), "12");
        assert_eq!(fmt_int(1234567), "1,234,567");
    }

    #[test]
    fn verbatim() {
        use std::path::PathBuf;
        assert_eq!(strip_verbatim(PathBuf::from(r"\\?\C:\a\CopyCat.exe")), PathBuf::from(r"C:\a\CopyCat.exe"));
        assert_eq!(strip_verbatim(PathBuf::from(r"\\?\UNC\srv\share\x.exe")), PathBuf::from(r"\\srv\share\x.exe"));
        assert_eq!(strip_verbatim(PathBuf::from("/usr/bin/cpcat")), PathBuf::from("/usr/bin/cpcat"));
    }

    #[test]
    fn escapes() {
        assert_eq!(unescape(r"a\nb\\c\x"), "a\nb\\c\\x");
    }
}
