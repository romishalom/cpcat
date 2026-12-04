# CopyCat (`cpcat`) — Technical Specification

**Version:** 1.1.0-draft  
**Ecosystem Components:** CopyCat Desktop Handler (`CopyCat`), CLI Tool (`cpcat`), Instant-Copy File Extension (`.cpcat`)  
**Target Platforms:** Windows (10/11), macOS (12+), Linux (X11 & Wayland)  
**Core Language:** Rust  

---

## 1. Executive Summary & Philosophy

**CopyCat** is a lightweight, zero-overhead developer utility designed to eliminate the friction of opening heavy IDEs or text editors simply to copy file contents to the system clipboard. It bridges graphical file managers and terminal workflows through a unified Rust binary (`cpcat`) that functions as a headless OS "Open With" / context-menu target, a default handler for `.cpcat` files, and a composable command-line concatenation tool.

### Core Design Principles
1. **Sub-50ms Execution:** Cold start to clipboard write and process exit must complete in under 50 milliseconds for standard text files.
2. **Zero-Syntax `.cpcat` Files:** Any `.cpcat` file is pure plain text. Double-clicking it immediately copies its exact contents to the clipboard with zero parsing or special syntax required.
3. **Unified Hybrid Configuration:** Both the CLI and the OS file handler read from a single shared TOML configuration file, with full support for environment variables and per-command CLI flag overrides.
4. **Safe by Default:** Automatic binary detection, size guardrails, and `.gitignore` awareness prevent accidental clipboard freezes or secret leaks.

---

## 2. System Architecture

CopyCat compiles into a single primary binary (`cpcat`) with an optional lightweight GUI wrapper/shim (`CopyCat.exe` / `CopyCat.app`) to ensure headless execution without flashing terminal windows on desktop environments.

```text
┌─────────────────────────────────────────────────────────────┐
│                        Trigger Layer                        │
├─────────────────────────────┬───────────────────────────────┤
│   OS File Manager / GUI     │         Terminal / CLI        │
│ • "Open With -> CopyCat"    │ • `cpcat src/**/*.rs`         │
│ • Context Menu Action       │ • `cpcat snippet.cpcat`       │
│ • Double-click `.cpcat`     │ • Piped stdin (`cat a | cpcat`)│
└──────────────┬──────────────┴───────────────┬───────────────┘
               │                              │
               ▼                              ▼
┌─────────────────────────────────────────────────────────────┐
│                   Core Engine (`cpcat`)                     │
│ 1. Config Resolver (`config.toml` -> Env Vars -> CLI Flags) │
│ 2. File Walker & Filter Engine (`.gitignore` + Excludes)    │
│ 3. Guardrail Validator (Binary check, Size cap, Secret scan)│
│ 4. Formatter & Template Engine (Headers, Line numbers, XML) │
└──────────────┬──────────────────────────────┬───────────────┘
               │                              │
               ▼                              ▼
┌─────────────────────────────┐┌──────────────────────────────┐
│     Clipboard Subsystem     ││    Notification Subsystem    │
│ • `arboard` (Win/Mac/Linux) ││ • Native OS Toasts           │
│ • Linux Wayland/X11 daemon  ││ • Silent/Headless fallback   │
└─────────────────────────────┘└──────────────────────────────┘
```

### Linux Clipboard Persistence Note
On X11 and Wayland, clipboard contents are owned by the process that copied them; if the process exits immediately, the clipboard clears. On Linux targets, `cpcat` must spawn a detached background daemon subprocess (`cpcat --daemon-hold`) that holds the clipboard buffer until another application claims clipboard ownership, at which point the daemon exits cleanly.

---

## 3. The `.cpcat` File Extension

The `.cpcat` extension is registered at the OS level to associate directly with the **CopyCat** handler.

* **Zero Special Syntax:** A `.cpcat` file has **no** manifest headers, TOML blocks, or special markup. It is 100% plain text (e.g., a reusable prompt, SQL query, boilerplate snippet, or command sequence).
* **Double-Click Behavior:** Double-clicking `my-prompt.cpcat` in Windows Explorer, macOS Finder, or a Linux file manager invokes `CopyCat` headlessly (`cpcat --gui-handler <path>`), copies the exact raw contents of the file to the system clipboard, and triggers a confirmation toast notification.
* **Customizable Handler Rules:** Because GUI actions cannot pass ad-hoc CLI flags, the file handler's default formatting, toast behavior, and single-vs-multi-file rules are controlled directly via the `[handler]` section in `config.toml`.

---

## 4. Command-Line Interface (`cpcat`) Specification

### Basic Usage
```bash
cpcat [OPTIONS] [PATHS_OR_GLOBS]...
cpcat <SUBCOMMAND>
```

### Common Workflows
* **Copy a single file:** `cpcat Cargo.toml`
* **Copy a `.cpcat` snippet:** `cpcat prompt.cpcat`
* **Copy multiple files:** `cpcat src/main.rs src/lib.rs`
* **Copy via glob pattern:** `cpcat "src/**/*.ts"`
* **Copy an entire directory (respecting `.gitignore`):** `cpcat src/`
* **Copy from `stdin`:** `git diff | cpcat`

### Configuration Subcommands (`cpcat config`)
To make inspecting and adjusting default settings effortless without hunting down file paths:
* `cpcat config init` — Generates a well-commented default `config.toml` if one does not exist.
* `cpcat config edit` — Opens `config.toml` in `$EDITOR` (or the OS default text editor).
* `cpcat config set <key> <value>` — Quickly updates a single setting from the terminal (e.g., `cpcat config set cli.single_file_format comment` or `cpcat config set handler.show_toast false`).
* `cpcat config get <key>` — Prints the currently active value for a setting.
* `cpcat config path` — Prints the exact filesystem path to the active `config.toml`.
* `cpcat config reset` — Resets `config.toml` back to factory defaults.

### CLI Flags & Options

#### Output & Formatting
| Flag | Long Flag | Description |
| :--- | :--- | :--- |
| `-f` | `--format <STYLE>` | Header/wrapper format: `raw` (no headers), `comment`, `markdown`, `xml`, or `custom`. |
| `-r` | `--raw` | Shorthand for `--format raw` (copies exact file contents with no headers). |
| `-H` | `--header` | Force file header wrapper even when copying a single file. |
| `-t` | `--tree` | Prepend an ASCII directory tree of all copied files at the top of the clipboard. |
| `-n` | `--line-numbers` | Prefix each line of code with its line number (`1 | ...`). |
| `-s` | `--separator <STR>` | Custom delimiter string placed between concatenated files. |
| `-o` | `--stdout` | Print concatenated output to `stdout` instead of (or in addition to) the clipboard. |

#### Filtering & Traversal
| Flag | Long Flag | Description |
| :--- | :--- | :--- |
| `-e` | `--exclude <GLOB>` | Exclude matching paths/patterns (can be passed multiple times). |
| `-d` | `--max-depth <N>` | Limit directory recursion depth. |
| | `--no-ignore` | Do not respect `.gitignore` or `.cpcatignore` rules. |
| | `--hidden` | Include hidden files and directories (dotfiles). |

#### Safety, Feedback & Utility
| Flag | Long Flag | Description |
| :--- | :--- | :--- |
| `-q` | `--quiet` | Suppress terminal output and desktop toast notifications. |
| | `--notify` | Force desktop toast notification even when invoked from the CLI. |
| | `--force` | Bypass size warnings and binary file heuristics. |
| | `--dry-run` | List matched files, total size, and estimated LLM token count without copying. |
| | `--install-context` | Register `.cpcat` file association and the OS right-click context menu / "Open With" entry. |
| | `--gui-handler` | *(Internal)* Invoked by OS file associations to apply `[handler]` defaults and suppress terminal output. |

---

## 5. Hybrid Configuration Architecture

CopyCat resolves settings using a strict, predictable precedence hierarchy so that GUI double-clicks and terminal runs share a single source of truth while remaining flexible:

1. **Built-in Safe Defaults** *(Lowest priority — ensures zero-config operation out of the box)*
2. **Global User Config (`config.toml`)**
   * **Windows:** `%APPDATA%\CopyCat\config.toml`
   * **macOS:** `~/Library/Application Support/CopyCat/config.toml`
   * **Linux:** `~/.config/copycat/config.toml`
3. **Project-Local Override (`.cpcat.toml`)** *(Optional file in current working directory or Git root)*
4. **Environment Variables** *(Prefixed with `CPCAT_`, e.g., `CPCAT_CLI_SINGLE_FILE_FORMAT=comment`)*
5. **Explicit CLI Flags** *(Highest priority — e.g., `--raw`, `--format xml`, `--notify`)*

### Full `config.toml` Reference

```toml
# ==============================================================================
# CopyCat (`cpcat`) Global Configuration
# Edit manually or run `cpcat config set <section.key> <value>`
# ==============================================================================

[cli]
# Format used when running `cpcat <single-file>` in the terminal ("raw", "comment", "markdown", "xml")
single_file_format = "raw"
# Format used when running `cpcat` with 2+ files, directories, or globs
multi_file_format = "comment"
# Include ASCII file tree at the top when copying 2 or more files
auto_tree_on_multi = true
# Show desktop toast notifications on CLI runs (terminal summary always prints unless --quiet)
show_toast = false

[handler]
# Format used when double-clicking a `.cpcat` file or using "Open With -> CopyCat" on 1 file
single_file_format = "raw"
# Format used when selecting multiple files in Finder/Explorer and choosing "Open With -> CopyCat"
multi_file_format = "comment"
# Include ASCII file tree when opening multiple files via the GUI handler
auto_tree_on_multi = false
# Show native OS toast notification when triggered via GUI / double-click
show_toast = true
# Optional action on Windows/Linux toasts ("none", "clear_clipboard")
toast_action = "clear_clipboard"

[formatting]
# Automatically strip trailing whitespace from copied files
trim_trailing_whitespace = false
# Normalize line endings ("lf", "crlf", "preserve")
line_endings = "lf"
# Prefix lines with line numbers by default
line_numbers = false
# Custom header/footer templates when format = "custom"
# Available variables: {{path}}, {{filename}}, {{ext}}, {{size}}, {{lines}}
custom_header = "--- BEGIN FILE: {{path}} ({{lines}} lines) ---\n"
custom_footer = "\n--- END FILE: {{path}} ---\n\n"

[notifications]
# Toast auto-dismiss duration in milliseconds
duration_ms = 3000
# Play system notification sound on toast
sound = false
# Include estimated LLM token count in toast and CLI summaries
show_token_estimate = true

[guardrails]
# Maximum total clipboard payload size in Megabytes before blocking (0 = unlimited)
max_total_size_mb = 5.0
# Maximum individual file size in Kilobytes before skipping
max_file_size_kb = 1024
# Skip files detected as non-UTF8 / binary via null-byte inspection
skip_binary_files = true
# Built-in regex scanner to warn/redact potential API keys or private keys
redact_secrets = false
secret_patterns = [
    "AKIA[0-9A-Z]{16}",
    "-----BEGIN (RSA|EC|OPENSSH) PRIVATE KEY-----"
]

[filters]
# Respect .gitignore and .cpcatignore files automatically
respect_gitignore = true
# Global exclusion patterns applied to directory/glob traversals
global_exclude = [
    ".git/**",
    "node_modules/**",
    "target/**",
    "dist/**",
    "*.lock",
    "package-lock.json",
    ".env*"
]
```

---

## 6. Desktop Integration & Toast Notifications

When triggered via the OS GUI (double-clicking a `.cpcat` file or *Right-Click → Open With → CopyCat*), the OS launches `cpcat --gui-handler <files...>` with no terminal window.

### Cross-Platform Notification Architecture
Implemented via the `notify-rust` crate with platform-specific native bindings:

1. **Windows 10/11:**
   * Uses WinRT `ToastNotificationManager` (`Windows.UI.Notifications`).
   * Registers `.cpcat` file association in `HKCU\Software\Classes\.cpcat` and an AppUserModelID (`CopyCat.Utility`) so toasts display the CopyCat icon cleanly without requiring admin privileges.
2. **macOS:**
   * Uses `NSUserNotificationCenter` / `UNUserNotificationCenter` via a minimal `.app` bundle wrapper (`CopyCat.app/Contents/MacOS/cpcat`) with `CFBundleDocumentTypes` configured for `.cpcat` in `Info.plist`.
3. **Linux (X11 / Wayland):**
   * Installs a `.desktop` entry (`copycat.desktop`) with `MimeType=application/x-cpcat;text/plain;` and communicates over D-Bus (`org.freedesktop.Notifications`) for native GNOME, KDE Plasma, `dunst`, and `mako` toasts.

### Notification States & Messaging

| State | Trigger Condition | Toast Title | Toast Body |
| :--- | :--- | :--- | :--- |
| **Success (Single)** | 1 file or `.cpcat` copied | `CopyCat: Copied` | `Copied "prompt.cpcat" (4.2 KB)` |
| **Success (Multi)** | Multiple files selected | `CopyCat: Files Copied` | `Copied 6 files (18.4 KB • ~4,600 tokens)` |
| **Warning (Partial)** | Some files skipped (e.g., binary files) | `CopyCat: Copied with Warnings` | `Copied 4 files. Skipped 1 binary file (logo.png).` |
| **Blocked (Guardrail)** | File exceeds max size or is pure binary | `CopyCat: Copy Blocked` | `"database.sqlite" (450 MB) exceeds the 5 MB safety limit.` |
| **Error** | Permission denied or missing file | `CopyCat: Error` | `Failed to read "secret.key": Permission denied.` |

---

## 7. Security & Safety Guardrails

Because CopyCat reads arbitrary files and writes directly to a shared system buffer (the clipboard), it enforces four non-negotiable guardrails unless `--force` is explicitly provided:

1. **Binary File Heuristic:** Reads the first 8,192 bytes of every target file. If null bytes (`0x00`) are detected or invalid UTF-8 sequences exceed a 5% threshold, the file is classified as binary and skipped safely.
2. **Memory & Clipboard Cap:** Enforces `max_total_size_mb` (default `5.0 MB`) to prevent accidentally copying multi-gigabyte log files or build artifacts that could freeze desktop window managers.
3. **Secret & `.env` Protection:** `.env` and `.env.*` files are excluded by default during directory walks, and optional regex secret redaction replaces matched keys with `[REDACTED_BY_COPYCAT]` before touching the clipboard.
4. **Symlink Loop Prevention:** Directory traversal disables symlink following by default to prevent infinite recursion loops.

---

## 8. Rust Crate Stack

* **CLI Parsing:** `clap` (v4, derive API)
* **Clipboard Access:** `arboard` (v3.4+)
* **Directory Traversal & `.gitignore`:** `ignore` (the same battle-tested crate powering `ripgrep`)
* **Glob Matching:** `globset`
* **Configuration & Precedence:** `figment` or `config` + `serde` + `toml` + `directories`
* **Desktop Notifications:** `notify-rust`
* **Token Estimation:** Fast heuristic (`chars / 4`) or `tiktoken-rs` (optional feature flag)