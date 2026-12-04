//! Turns CLI inputs (files, directories, globs, `-`) into an ordered,
//! de-duplicated list of sources, honouring ignore files and excludes.

use crate::engine::{SkipReason, Skipped, Source, SourceKind};
use crate::util::{display_path, io_msg, path_str};
use anyhow::{Context, Result};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use ignore::WalkBuilder;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub struct WalkOptions {
    /// `-e/--exclude` patterns (match explicit files too).
    pub exclude: Vec<String>,
    /// `filters.global_exclude` (directory/glob traversals only).
    pub global_exclude: Vec<String>,
    pub respect_ignore: bool,
    pub hidden: bool,
    pub max_depth: Option<usize>,
}

pub struct Resolved {
    pub sources: Vec<Source>,
    pub problems: Vec<Skipped>,
    /// True when any input was a directory or a glob.
    pub multi: bool,
}

fn has_glob(s: &str) -> bool {
    s.contains(['*', '?', '[', '{'])
}

/// Build a matcher where `*` does not cross `/`, plus `**/` variants so a bare
/// `node_modules/**` or `*.lock` applies at any depth.
pub fn build_set(patterns: &[String]) -> Result<GlobSet> {
    let mut b = GlobSetBuilder::new();
    let mut add = |p: &str| -> Result<()> {
        let g = GlobBuilder::new(p)
            .literal_separator(true)
            .build()
            .with_context(|| format!("invalid glob `{p}`"))?;
        b.add(g);
        Ok(())
    };
    for raw in patterns {
        let p = if cfg!(windows) { raw.replace('\\', "/") } else { raw.clone() };
        let p = p.strip_prefix("./").unwrap_or(&p).to_string();
        add(&p)?;
        let anywhere = |s: &str| !s.starts_with("**/") && !s.starts_with('/');
        if anywhere(&p) {
            add(&format!("**/{p}"))?;
        }
        if let Some(dir) = p.strip_suffix("/**") {
            add(dir)?;
            if anywhere(dir) {
                add(&format!("**/{dir}"))?;
            }
        }
    }
    Ok(b.build()?)
}

struct Collector<'a> {
    sources: Vec<Source>,
    problems: Vec<Skipped>,
    seen: HashSet<PathBuf>,
    cwd: &'a Path,
    user: &'a GlobSet,
}

impl Collector<'_> {
    fn add_file(&mut self, p: &Path) {
        let display = display_path(p, self.cwd);
        if self.user.is_match(&display) {
            return;
        }
        let key = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        if !self.seen.insert(key) {
            return;
        }
        self.sources.push(Source {
            display,
            kind: SourceKind::File(p.to_path_buf()),
        });
    }
}

fn build_walker(
    root: &Path,
    o: &WalkOptions,
    user: &GlobSet,
    global: &GlobSet,
    cwd: &Path,
    depth: Option<usize>,
) -> ignore::Walk {
    let mut b = WalkBuilder::new(root);
    b.standard_filters(false)
        .hidden(!o.hidden)
        .follow_links(false) // symlink-loop protection
        .require_git(false)
        .max_depth(depth);
    if o.respect_ignore {
        b.git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .parents(true)
            .add_custom_ignore_filename(".cpcatignore");
    }
    b.sort_by_file_path(|x, y| x.cmp(y));
    let root_p = root.to_path_buf();
    let cwd_p = cwd.to_path_buf();
    let user = user.clone();
    let global = global.clone();
    b.filter_entry(move |e| {
        if e.depth() == 0 {
            return true;
        }
        let rel = path_str(e.path().strip_prefix(&root_p).unwrap_or(e.path()));
        if global.is_match(&rel) || user.is_match(&rel) {
            return false;
        }
        !user.is_match(&display_path(e.path(), &cwd_p))
    });
    b.build()
}

fn walk_dir(c: &mut Collector, root: &Path, o: &WalkOptions, global: &GlobSet) {
    for entry in build_walker(root, o, c.user, global, c.cwd, o.max_depth) {
        match entry {
            Ok(e) => {
                if e.file_type().map_or(false, |t| t.is_file()) {
                    c.add_file(e.path());
                }
            }
            Err(err) => c.problems.push(Skipped {
                name: path_str(root),
                reason: SkipReason::Unreadable(err.to_string()),
            }),
        }
    }
}

fn expand_glob(c: &mut Collector, pattern: &str, o: &WalkOptions, global: &GlobSet) -> Result<()> {
    let norm = if cfg!(windows) { pattern.replace('\\', "/") } else { pattern.to_string() };
    let mut base = PathBuf::new();
    let mut rest: Vec<String> = Vec::new();
    let mut in_glob = false;
    for comp in Path::new(&norm).components() {
        let s = comp.as_os_str().to_string_lossy().into_owned();
        if in_glob || has_glob(&s) {
            in_glob = true;
            rest.push(s);
        } else {
            base.push(comp.as_os_str());
        }
    }
    let rest_joined = rest.join("/");
    let base_s = path_str(&base);
    let full = if base.as_os_str().is_empty() {
        rest_joined.clone()
    } else {
        format!("{}/{}", base_s.trim_end_matches('/'), rest_joined)
    };
    let matcher = GlobBuilder::new(&full)
        .literal_separator(true)
        .build()
        .with_context(|| format!("invalid glob `{pattern}`"))?
        .compile_matcher();

    let root = if base.as_os_str().is_empty() { PathBuf::from(".") } else { base };
    // Without `**` the match can only be as deep as the pattern is long.
    let depth = if rest_joined.contains("**") { None } else { Some(rest.len()) };
    for entry in build_walker(&root, o, c.user, global, c.cwd, depth).flatten() {
        if !entry.file_type().map_or(false, |t| t.is_file()) {
            continue;
        }
        let ps = path_str(entry.path());
        let ps = ps.strip_prefix("./").unwrap_or(&ps);
        if matcher.is_match(ps) {
            c.add_file(entry.path());
        }
    }
    Ok(())
}

pub fn resolve(inputs: &[String], o: &WalkOptions, cwd: &Path) -> Result<Resolved> {
    let user = build_set(&o.exclude)?;
    let global = build_set(&o.global_exclude)?;
    let mut c = Collector {
        sources: Vec::new(),
        problems: Vec::new(),
        seen: HashSet::new(),
        cwd,
        user: &user,
    };
    let mut multi = false;

    for input in inputs {
        if input == "-" {
            c.sources.push(Source {
                display: "<stdin>".into(),
                kind: SourceKind::Stdin,
            });
            continue;
        }
        let p = Path::new(input);
        let before = c.sources.len();
        match std::fs::metadata(p) {
            Ok(m) if m.is_file() => c.add_file(p),
            Ok(m) if m.is_dir() => {
                multi = true;
                walk_dir(&mut c, p, o, &global);
                if c.sources.len() == before {
                    c.problems.push(Skipped { name: input.clone(), reason: SkipReason::NoMatch });
                }
            }
            Ok(_) => c.problems.push(Skipped {
                name: input.clone(),
                reason: SkipReason::Unreadable("not a regular file".into()),
            }),
            Err(_) if has_glob(input) => {
                multi = true;
                expand_glob(&mut c, input, o, &global)?;
                if c.sources.len() == before {
                    c.problems.push(Skipped { name: input.clone(), reason: SkipReason::NoMatch });
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => c.problems.push(Skipped {
                name: input.clone(),
                reason: SkipReason::NotFound,
            }),
            Err(e) => c.problems.push(Skipped {
                name: input.clone(),
                reason: SkipReason::Unreadable(io_msg(&e)),
            }),
        }
    }

    Ok(Resolved {
        sources: c.sources,
        problems: c.problems,
        multi,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclude_sets() {
        let s = build_set(&["node_modules/**".into(), "*.lock".into(), ".env*".into()]).unwrap();
        assert!(s.is_match("node_modules"));
        assert!(s.is_match("node_modules/a/b.js"));
        assert!(s.is_match("pkg/node_modules/x.js"));
        assert!(s.is_match("Cargo.lock"));
        assert!(s.is_match("a/b/yarn.lock"));
        assert!(s.is_match(".env.local"));
        assert!(!s.is_match("src/main.rs"));
    }
}
