use crate::format::Format;
use clap::{Parser, Subcommand};

/// CopyCat: copy file contents to the clipboard without opening an editor.
#[derive(Parser, Debug)]
#[command(
    name = "cpcat",
    version,
    about = "Copy file contents to the system clipboard",
    args_conflicts_with_subcommands = true
)]
pub struct Cli {
    /// Files, directories or glob patterns (`-` reads stdin)
    #[arg(value_name = "PATHS_OR_GLOBS")]
    pub paths: Vec<String>,

    // ---- Output & formatting ------------------------------------------------
    /// Header/wrapper format
    #[arg(short = 'f', long, value_enum, value_name = "STYLE")]
    pub format: Option<Format>,
    /// Shorthand for `--format raw`
    #[arg(short = 'r', long, conflicts_with = "format")]
    pub raw: bool,
    /// Force file header wrapper even for a single file
    #[arg(short = 'H', long, conflicts_with = "raw")]
    pub header: bool,
    /// Prepend an ASCII directory tree of all copied files
    #[arg(short = 't', long)]
    pub tree: bool,
    /// Prefix each line with its line number
    #[arg(short = 'n', long = "line-numbers")]
    pub line_numbers: bool,
    /// Custom delimiter placed between concatenated files (`\n`, `\t` allowed)
    #[arg(short = 's', long, value_name = "STR")]
    pub separator: Option<String>,
    /// Print output to stdout instead of the clipboard
    #[arg(short = 'o', long)]
    pub stdout: bool,

    // ---- Filtering & traversal ---------------------------------------------
    /// Exclude matching paths (repeatable)
    #[arg(short = 'e', long = "exclude", value_name = "GLOB")]
    pub exclude: Vec<String>,
    /// Limit directory recursion depth
    #[arg(short = 'd', long = "max-depth", value_name = "N")]
    pub max_depth: Option<usize>,
    /// Ignore .gitignore and .cpcatignore rules
    #[arg(long)]
    pub no_ignore: bool,
    /// Include hidden files and directories
    #[arg(long)]
    pub hidden: bool,

    // ---- Safety, feedback & utility ----------------------------------------
    /// Suppress terminal output and desktop notifications
    #[arg(short = 'q', long)]
    pub quiet: bool,
    /// Force a desktop toast notification even from the CLI
    #[arg(long)]
    pub notify: bool,
    /// Bypass size limits and binary-file detection
    #[arg(long)]
    pub force: bool,
    /// List matched files, size and token estimate without copying
    #[arg(long)]
    pub dry_run: bool,
    /// Register the .cpcat association and the "Open With"/context-menu entry
    #[arg(long)]
    pub install_context: bool,
    /// Remove what --install-context created
    #[arg(long)]
    pub uninstall_context: bool,
    /// (Internal) invoked by OS file associations
    #[arg(long)]
    pub gui_handler: bool,
    /// (Internal) Linux clipboard-holder process
    #[arg(long, hide = true)]
    pub daemon_hold: bool,
    /// (Internal) Linux toast-with-action helper
    #[arg(long, hide = true)]
    pub toast_helper: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Inspect and change settings
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
}

#[derive(Subcommand, Debug)]
pub enum ConfigAction {
    /// Create a commented default config.toml if none exists
    Init,
    /// Open config.toml in $EDITOR (or the OS default editor)
    Edit,
    /// Set one value, e.g. `cpcat config set cli.single_file_format comment`
    Set { key: String, value: String },
    /// Print the active value of a setting
    Get { key: String },
    /// Print the path of the active config.toml
    Path,
    /// Reset config.toml to factory defaults
    Reset,
}
