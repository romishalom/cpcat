use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

fn cpcat(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_cpcat"));
    c.current_dir(dir)
        .env("CPCAT_CONFIG", dir.join("test-config.toml"))
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir.join(".xdg"));
    for (k, _) in std::env::vars() {
        if k.starts_with("CPCAT_") && k != "CPCAT_CONFIG" {
            c.env_remove(k);
        }
    }
    c
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn write(dir: &Path, rel: &str, body: impl AsRef<[u8]>) {
    let p = dir.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, body).unwrap();
}

#[test]
fn single_file_is_raw_and_exact() {
    let d = TempDir::new().unwrap();
    write(d.path(), "a.txt", "hello\nworld");
    let o = cpcat(d.path()).args(["-o", "a.txt"]).output().unwrap();
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(out(&o), "hello\nworld");
    assert!(err(&o).contains("Printed \"a.txt\""));
}

#[test]
fn multi_file_comment_format_with_tree() {
    let d = TempDir::new().unwrap();
    write(d.path(), "src/a.rs", "fn a() {}\n");
    write(d.path(), "b.py", "x = 1\n");
    let o = cpcat(d.path()).args(["-o", "-q", "src/a.rs", "b.py"]).output().unwrap();
    let s = out(&o);
    assert!(s.starts_with(".\n├── b.py\n└── src\n    └── a.rs\n\n"), "{s}");
    assert!(s.contains("// === src/a.rs ===\nfn a() {}\n\n# === b.py ===\nx = 1\n"), "{s}");
    assert!(err(&o).is_empty());
}

#[test]
fn directory_walk_respects_ignores_hidden_env_and_binary() {
    let d = TempDir::new().unwrap();
    write(d.path(), "proj/keep.rs", "keep\n");
    write(d.path(), "proj/sub/deep.rs", "deep\n");
    write(d.path(), "proj/.gitignore", "ignored.txt\n");
    write(d.path(), "proj/ignored.txt", "nope\n");
    write(d.path(), "proj/.env", "SECRET=1\n");
    write(d.path(), "proj/.hidden", "h\n");
    write(d.path(), "proj/node_modules/x.js", "x\n");
    write(d.path(), "proj/Cargo.lock", "lock\n");
    write(d.path(), "proj/logo.png", b"\x89PNG\0\0\0binary");
    let o = cpcat(d.path()).args(["-o", "proj"]).output().unwrap();
    let s = out(&o);
    assert!(s.contains("keep.rs") && s.contains("deep.rs"), "{s}");
    for bad in ["ignored.txt", "SECRET", ".hidden", "node_modules", "Cargo.lock", "PNG"] {
        assert!(!s.contains(bad), "{bad} leaked:\n{s}");
    }
    let e = err(&o);
    assert!(e.contains("Skipped 1 binary file (proj/logo.png)"), "{e}");

    let o = cpcat(d.path()).args(["-o", "--hidden", "--no-ignore", "proj"]).output().unwrap();
    let s = out(&o);
    assert!(s.contains("ignored.txt") && s.contains(".hidden"), "{s}");
    assert!(!s.contains("SECRET"), "global_exclude still protects .env");
}

#[test]
fn glob_exclude_and_depth() {
    let d = TempDir::new().unwrap();
    write(d.path(), "src/a.ts", "a\n");
    write(d.path(), "src/deep/b.ts", "b\n");
    write(d.path(), "src/gen/c.ts", "c\n");
    write(d.path(), "src/readme.md", "r\n");
    let o = cpcat(d.path()).args(["-o", "-q", "src/**/*.ts", "-e", "src/gen/**"]).output().unwrap();
    let s = out(&o);
    assert!(s.contains("a.ts") && s.contains("b.ts"), "{s}");
    assert!(!s.contains("c.ts") && !s.contains("readme"), "{s}");

    let o = cpcat(d.path()).args(["-o", "-q", "-d", "1", "src"]).output().unwrap();
    let s = out(&o);
    assert!(s.contains("a.ts") && !s.contains("b.ts"), "{s}");
}

#[test]
fn stdin_is_copied() {
    let d = TempDir::new().unwrap();
    let mut child = cpcat(d.path())
        .args(["-o", "-q"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"diff --git a b\n").unwrap();
    let o = child.wait_with_output().unwrap();
    assert_eq!(out(&o), "diff --git a b\n");
}

#[test]
fn cpcat_file_is_byte_exact_but_flags_still_apply() {
    let d = TempDir::new().unwrap();
    write(d.path(), "p.cpcat", "line1  \r\nline2\r\n");
    let o = cpcat(d.path()).args(["-o", "-q", "p.cpcat"]).output().unwrap();
    assert_eq!(o.stdout, b"line1  \r\nline2\r\n");
    let o = cpcat(d.path()).args(["-o", "-q", "-n", "p.cpcat"]).output().unwrap();
    assert_eq!(out(&o), "1 | line1  \n2 | line2\n");
}

#[test]
fn formats_and_overrides() {
    let d = TempDir::new().unwrap();
    write(d.path(), "a.rs", "x\n");
    let o = cpcat(d.path()).args(["-o", "-q", "-f", "markdown", "a.rs"]).output().unwrap();
    assert_eq!(out(&o), "### `a.rs`\n\n```rust\nx\n```\n");
    let o = cpcat(d.path()).args(["-o", "-q", "-H", "a.rs"]).output().unwrap();
    assert_eq!(out(&o), "// === a.rs ===\nx\n");
    // env var layer
    let o = cpcat(d.path())
        .env("CPCAT_CLI_SINGLE_FILE_FORMAT", "xml")
        .args(["-o", "-q", "a.rs"])
        .output()
        .unwrap();
    assert_eq!(out(&o), "<file path=\"a.rs\" lines=\"1\">\nx\n</file>\n");
    // CLI flag beats env
    let o = cpcat(d.path())
        .env("CPCAT_CLI_SINGLE_FILE_FORMAT", "xml")
        .args(["-o", "-q", "--raw", "a.rs"])
        .output()
        .unwrap();
    assert_eq!(out(&o), "x\n");
}

#[test]
fn guardrails_and_secrets() {
    let d = TempDir::new().unwrap();
    write(d.path(), "big.txt", vec![b'a'; 2048 * 1024]);
    let o = cpcat(d.path()).args(["-o", "big.txt"]).output().unwrap();
    assert!(!o.status.success());
    assert!(err(&o).contains("exceeds the 1 MB per-file safety limit"), "{}", err(&o));
    let o = cpcat(d.path()).args(["-o", "-q", "--force", "big.txt"]).output().unwrap();
    assert!(o.status.success());
    assert_eq!(o.stdout.len(), 2048 * 1024);

    write(d.path(), "k.txt", "key=AKIAABCDEFGHIJKLMNOP\n");
    let o = cpcat(d.path())
        .env("CPCAT_GUARDRAILS_REDACT_SECRETS", "true")
        .args(["-o", "k.txt"])
        .output()
        .unwrap();
    assert_eq!(out(&o), "key=[REDACTED_BY_COPYCAT]\n");
    assert!(err(&o).contains("Redacted 1 potential secret"));

    let o = cpcat(d.path()).args(["-o", "nope.txt"]).output().unwrap();
    assert!(!o.status.success());
    assert!(err(&o).contains("File not found: \"nope.txt\""));
}

#[test]
fn dry_run_copies_nothing() {
    let d = TempDir::new().unwrap();
    write(d.path(), "a.txt", "abcd".repeat(100));
    write(d.path(), "b.txt", "x");
    let o = cpcat(d.path()).args(["--dry-run", "a.txt", "b.txt"]).output().unwrap();
    let s = out(&o);
    assert!(o.status.success());
    assert!(s.contains("Matched 2 files:") && s.contains("tokens (nothing was copied)"), "{s}");
}

#[test]
fn config_subcommands_round_trip() {
    let d = TempDir::new().unwrap();
    let o = cpcat(d.path()).args(["config", "path"]).output().unwrap();
    assert_eq!(out(&o).trim(), d.path().join("test-config.toml").to_str().unwrap());
    assert!(cpcat(d.path()).args(["config", "init"]).output().unwrap().status.success());
    let text = fs::read_to_string(d.path().join("test-config.toml")).unwrap();
    assert!(text.contains("# CopyCat (`cpcat`) Global Configuration"));

    let o = cpcat(d.path()).args(["config", "get", "cli.single_file_format"]).output().unwrap();
    assert_eq!(out(&o).trim(), "raw");
    assert!(cpcat(d.path()).args(["config", "set", "cli.single_file_format", "comment"]).output().unwrap().status.success());
    assert!(cpcat(d.path()).args(["config", "set", "handler.show_toast", "false"]).output().unwrap().status.success());
    assert!(cpcat(d.path()).args(["config", "set", "guardrails.max_total_size_mb", "2"]).output().unwrap().status.success());
    let o = cpcat(d.path()).args(["config", "get", "cli.single_file_format"]).output().unwrap();
    assert_eq!(out(&o).trim(), "comment");
    let o = cpcat(d.path()).args(["config", "get", "handler.show_toast"]).output().unwrap();
    assert_eq!(out(&o).trim(), "false");
    // comments survive edits
    let text = fs::read_to_string(d.path().join("test-config.toml")).unwrap();
    assert!(text.contains("# Format used when running `cpcat <single-file>`"));
    // invalid values are rejected and leave the file intact
    let o = cpcat(d.path()).args(["config", "set", "cli.single_file_format", "yaml"]).output().unwrap();
    assert!(!o.status.success());
    let o = cpcat(d.path()).args(["config", "set", "nope.key", "1"]).output().unwrap();
    assert!(!o.status.success());
    // the new default applies to the copy path
    write(d.path(), "a.rs", "x\n");
    let o = cpcat(d.path()).args(["-o", "-q", "a.rs"]).output().unwrap();
    assert_eq!(out(&o), "// === a.rs ===\nx\n");
    // reset
    assert!(cpcat(d.path()).args(["config", "reset"]).output().unwrap().status.success());
    let o = cpcat(d.path()).args(["config", "get", "cli.single_file_format"]).output().unwrap();
    assert_eq!(out(&o).trim(), "raw");
}

#[test]
fn project_local_override() {
    let d = TempDir::new().unwrap();
    write(d.path(), ".cpcat.toml", "[cli]\nsingle_file_format = \"xml\"\n");
    write(d.path(), "a.rs", "x\n");
    let o = cpcat(d.path()).args(["-o", "-q", "a.rs"]).output().unwrap();
    assert!(out(&o).starts_with("<file path=\"a.rs\""));
}
