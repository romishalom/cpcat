# CopyCat (`cpcat`)

Copy file contents to the clipboard from the terminal or the file manager.
Implements `CopyCat_Technical_Specification.md` (v1.1.0-draft) in Rust.

| Piece | What it is |
| :--- | :--- |
| `cpcat` | CLI + the engine (config, walker, guardrails, formatter, clipboard, toasts) |
| `CopyCat` | Headless shim for OS file associations (GUI subsystem on Windows, so no console flash). Same as `cpcat --gui-handler` |
| `.cpcat` | Plain text. Double-click copies the exact bytes to the clipboard |

## Build & install

Needs a current stable Rust toolchain (built and tested with 1.100).

```sh
cargo install --path .          # installs cpcat and CopyCat
cpcat --install-context         # .cpcat association + Open With / context menu (per user, no admin)
cpcat --uninstall-context       # undo
```

Linux build deps: none beyond a C linker (D-Bus is pure Rust). Wayland support needs a compositor with the
`wlr-data-control` protocol; GNOME/Mutter falls back to X11 via XWayland.

## Usage

```sh
cpcat Cargo.toml                 # one file, raw
cpcat src/main.rs src/lib.rs     # several files: headers + tree
cpcat "src/**/*.ts" -e "**/*.test.ts"
cpcat src/ -d 2                  # directory, honours .gitignore/.cpcatignore
git diff | cpcat                 # stdin (or `-` anywhere in the list)
cpcat -f markdown -n -t src/     # format, line numbers, tree
cpcat --dry-run src/             # what would be copied, size, ~tokens
cpcat -o a.rs | less             # print instead of copy
cpcat config set cli.single_file_format comment
```

Config precedence: built-in defaults < `config.toml` < `.cpcat.toml` (Git root, then cwd) < `CPCAT_<SECTION>_<KEY>`
env vars < CLI flags. Arrays in env vars are comma-separated. `CPCAT_CONFIG=/path/to/file.toml` overrides the
global config location.

## Behaviour worth knowing

* **Exact `.cpcat`**: a lone `.cpcat` file is copied byte-for-byte (no headers, no line-ending changes) unless you pass a
  formatting flag (`-f`, `-H`, `-t`, `-n`).
* **Multi mode** (`multi_file_format`) applies when there are 2+ inputs, or any input is a directory/glob. The auto tree
  needs 2+ resulting files and a non-raw format.
* **Explicit files** bypass `.gitignore` and `global_exclude` (you named them) but still respect `-e` and all guardrails.
* **GUI mode** never prints. Success toasts follow `handler.show_toast`; warnings, blocks and errors always toast.
* **Windows** registers everything under HKCU (no admin) and registers the toast app id (`CopyCat.Utility`) automatically
  before each toast, so toasts work even without `--install-context`. If a toast still doesn't appear, run
  `cpcat --notify <file>`: the CLI prints why. Also check Settings > System > Notifications and Focus Assist/Do Not Disturb.
* **Linux** spawns a detached `cpcat --daemon-hold` that serves the clipboard until another app takes it (exits within ~1 s).
  The "Clear clipboard" toast button works on Linux and Windows.
* `--force` lifts size and binary checks; secret redaction (opt-in via config) stays active.
* Token counts use the `chars / 4` heuristic.

## Tests

`cargo test` runs unit tests plus CLI integration tests (they use `-o`/`--dry-run`, so no display is needed).
