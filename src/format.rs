//! Header/wrapper formats: raw, comment, markdown, xml, custom.

use crate::engine::Loaded;
use crate::tree;
use crate::util::human_size;
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Raw,
    Comment,
    Markdown,
    Xml,
    Custom,
}

pub struct RenderOptions<'a> {
    pub format: Format,
    pub line_numbers: bool,
    pub separator: Option<&'a str>,
    pub custom_header: &'a str,
    pub custom_footer: &'a str,
    pub tree: bool,
}

pub fn render(files: &[Loaded], o: &RenderOptions) -> String {
    let mut out = String::new();
    if o.tree && !files.is_empty() {
        push_tree(&mut out, files, o.format);
    }
    for (i, f) in files.iter().enumerate() {
        if i > 0 {
            push_separator(&mut out, o);
        }
        render_one(&mut out, f, o);
    }
    out
}

fn ensure_nl(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn push_separator(out: &mut String, o: &RenderOptions) {
    ensure_nl(out);
    match o.separator {
        Some(s) => {
            out.push_str(s);
            if !s.ends_with('\n') {
                out.push('\n');
            }
        }
        None => {
            if matches!(o.format, Format::Comment | Format::Markdown) {
                out.push('\n');
            }
        }
    }
}

fn push_tree(out: &mut String, files: &[Loaded], format: Format) {
    let t = tree::render(files.iter().map(|f| f.display.as_str()));
    match format {
        Format::Markdown => {
            out.push_str("```text\n");
            out.push_str(&t);
            out.push_str("```\n\n");
        }
        Format::Xml => {
            out.push_str("<tree>\n");
            out.push_str(&t);
            out.push_str("</tree>\n\n");
        }
        _ => {
            out.push_str(&t);
            out.push('\n');
        }
    }
}

fn render_one(out: &mut String, f: &Loaded, o: &RenderOptions) {
    let body: Cow<str> = if o.line_numbers {
        Cow::Owned(number_lines(&f.text))
    } else {
        Cow::Borrowed(&f.text)
    };
    let body_nl = |b: &str| -> String {
        if b.is_empty() || b.ends_with('\n') {
            b.to_string()
        } else {
            format!("{b}\n")
        }
    };
    match o.format {
        Format::Raw => out.push_str(&body),
        Format::Comment => {
            let (open, close) = comment_style(&f.ext);
            out.push_str(&format!("{open} === {} ==={close}\n", f.display));
            out.push_str(&body_nl(&body));
        }
        Format::Markdown => {
            let longest = longest_backtick_run(&body);
            let fence = "`".repeat(longest.max(2) + 1);
            out.push_str(&format!(
                "### `{}`\n\n{fence}{}\n{}{fence}\n",
                f.display,
                md_lang(&f.ext),
                body_nl(&body)
            ));
        }
        Format::Xml => {
            out.push_str(&format!(
                "<file path=\"{}\" lines=\"{}\">\n{}</file>\n",
                xml_escape(&f.display),
                f.text.lines().count(),
                body_nl(&body)
            ));
        }
        Format::Custom => {
            out.push_str(&template(o.custom_header, f));
            out.push_str(&body);
            out.push_str(&template(o.custom_footer, f));
        }
    }
}

fn template(t: &str, f: &Loaded) -> String {
    t.replace("{{path}}", &f.display)
        .replace("{{filename}}", &f.filename)
        .replace("{{ext}}", &f.ext)
        .replace("{{size}}", &human_size(f.size))
        .replace("{{lines}}", &f.text.lines().count().to_string())
}

pub fn number_lines(text: &str) -> String {
    let n = text.lines().count();
    let width = n.max(1).to_string().len();
    let mut out = String::with_capacity(text.len() + n * (width + 3));
    for (i, line) in text.lines().enumerate() {
        out.push_str(&format!("{:>width$} | {}\n", i + 1, line));
    }
    out
}

fn longest_backtick_run(s: &str) -> usize {
    let (mut best, mut cur) = (0, 0);
    for c in s.chars() {
        if c == '`' {
            cur += 1;
            best = best.max(cur);
        } else {
            cur = 0;
        }
    }
    best
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn md_lang(ext: &str) -> &str {
    match ext {
        "rs" => "rust",
        "py" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" => "typescript",
        "sh" | "bash" | "zsh" => "bash",
        "yml" => "yaml",
        "md" => "markdown",
        "rb" => "ruby",
        "kt" => "kotlin",
        "cs" => "csharp",
        "cpp" | "cc" | "hpp" => "cpp",
        "h" => "c",
        "ps1" => "powershell",
        other => other,
    }
}

/// (open, close) comment delimiters for a file extension.
fn comment_style(ext: &str) -> (&'static str, &'static str) {
    match ext {
        "py" | "sh" | "bash" | "zsh" | "rb" | "pl" | "toml" | "yaml" | "yml" | "conf" | "mk"
        | "r" | "ps1" | "nix" | "cmake" | "dockerfile" | "env" | "gitignore" => ("#", ""),
        "sql" | "lua" | "hs" | "elm" => ("--", ""),
        "html" | "htm" | "xml" | "md" | "svg" | "xhtml" | "vue" => ("<!--", " -->"),
        "css" | "scss" | "less" => ("/*", " */"),
        "lisp" | "clj" | "scm" | "el" | "ini" => (";", ""),
        "tex" => ("%", ""),
        _ => ("//", ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, text: &str) -> Loaded {
        Loaded {
            display: path.into(),
            filename: path.rsplit('/').next().unwrap().into(),
            ext: path.rsplit('.').next().unwrap_or("").into(),
            size: text.len() as u64,
            text: text.into(),
        }
    }

    fn opts(format: Format) -> RenderOptions<'static> {
        RenderOptions {
            format,
            line_numbers: false,
            separator: None,
            custom_header: "--- {{path}} ({{lines}}) ---\n",
            custom_footer: "\n--- end ---\n",
            tree: false,
        }
    }

    #[test]
    fn raw_single_is_exact() {
        let f = [file("a.txt", "hello")];
        assert_eq!(render(&f, &opts(Format::Raw)), "hello");
    }

    #[test]
    fn comment_multi() {
        let f = [file("a.rs", "fn a() {}\n"), file("b.py", "x = 1")];
        assert_eq!(
            render(&f, &opts(Format::Comment)),
            "// === a.rs ===\nfn a() {}\n\n# === b.py ===\nx = 1\n"
        );
    }

    #[test]
    fn markdown_fence_grows() {
        let f = [file("a.md", "```\ncode\n```\n")];
        let out = render(&f, &opts(Format::Markdown));
        assert!(out.contains("````markdown\n"));
    }

    #[test]
    fn xml_and_numbers() {
        let mut o = opts(Format::Xml);
        o.line_numbers = true;
        let f = [file("a&b.txt", "x\ny\n")];
        assert_eq!(
            render(&f, &o),
            "<file path=\"a&amp;b.txt\" lines=\"2\">\n1 | x\n2 | y\n</file>\n"
        );
    }

    #[test]
    fn custom_and_separator() {
        let mut o = opts(Format::Custom);
        o.separator = Some("====");
        let f = [file("a.txt", "A\n"), file("b.txt", "B\n")];
        let out = render(&f, &o);
        assert!(out.starts_with("--- a.txt (1) ---\nA\n\n--- end ---\n====\n--- b.txt"));
    }
}
