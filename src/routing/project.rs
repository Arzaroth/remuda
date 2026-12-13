use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub kind: Kind,
    pub pattern: String,
    pub policy: String,
    pub exception: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Directory,
    Namespace,
    Repository,
}

/// Never expose the original URL (it can carry a password). Preserve path
/// case for hosts that distinguish it. Do not equate nonstandard ports.
fn remote(raw: &str) -> Result<String> {
    normalize_remote(raw, Kind::Repository)
}

fn normalize_remote(raw: &str, kind: Kind) -> Result<String> {
    let (scheme, address) = raw.trim().split_once("://").unwrap_or(("", raw.trim()));
    ensure!(
        matches!(scheme, "" | "https" | "http" | "ssh" | "git"),
        "unsupported Git remote scheme"
    );
    let (host, path) = if scheme.is_empty()
        && address.split('/').next().is_some_and(|s| {
            s.split_once(':').is_some_and(|(host, port)| {
                host.contains('@') || !port.bytes().all(|c| c.is_ascii_digit())
            })
        }) {
        address.split_once(':').context("invalid Git remote")?
    } else {
        address.split_once('/').context("invalid Git remote")?
    };
    let host = host
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let host = match scheme {
        "ssh" => host.strip_suffix(":22"),
        "https" => host.strip_suffix(":443"),
        "http" => host.strip_suffix(":80"),
        _ => None,
    }
    .unwrap_or(&host);
    let path = path.trim_end_matches('/');
    let host = host.trim_end_matches('.');
    let folded;
    let path = if host == "github.com" {
        folded = path.to_ascii_lowercase();
        folded.as_str()
    } else {
        path
    };
    // A namespace has no repository suffix. Keep a doubled suffix intact
    // so the canonical spelling of a repo named widget.git is unambiguous
    // and loading or saving the rule again cannot strip a second suffix.
    let path = if kind == Kind::Repository && !path.ends_with(".git.git") {
        path.strip_suffix(".git").unwrap_or(path)
    } else {
        path
    };
    ensure!(
        !host.is_empty()
            && host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-:".contains(&c))
            && path.split('/').all(|s| !matches!(s, "" | "." | "..")
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-~".contains(&c))),
        "unsupported Git remote address"
    );
    Ok(format!("{host}/{path}"))
}

impl Rule {
    pub fn normalize(&mut self) -> Result<()> {
        self.pattern = match self.kind {
            Kind::Directory => {
                let path = Path::new(&self.pattern);
                ensure!(
                    path.is_absolute() && path.is_dir(),
                    "choose an existing absolute directory"
                );
                path.canonicalize()?
                    .to_str()
                    .context("directory is not UTF-8")?
                    .to_owned()
            }
            _ => {
                ensure!(
                    !self.pattern.contains('@') && !self.pattern.contains("://"),
                    "use host/owner or host/owner/repository"
                );
                normalize_remote(&self.pattern, self.kind)?
            }
        };
        Ok(())
    }
}

#[derive(Default)]
pub struct Project {
    pub paths: BTreeSet<PathBuf>,
    remotes: BTreeSet<String>,
}

fn regular(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) => {
            ensure!(
                m.is_file() && m.len() <= 1024 * 1024,
                "unsafe or oversized Git metadata"
            );
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

impl Project {
    pub fn repository(url: &str) -> Result<Self> {
        Ok(Self {
            paths: BTreeSet::new(),
            remotes: BTreeSet::from([remote(url)?]),
        })
    }

    pub fn discover(dir: &Path, remotes: bool) -> Result<Self> {
        let dir = dir
            .canonicalize()
            .context("cannot resolve project directory")?;
        ensure!(dir.is_dir(), "project must be a directory");
        let mut project = Self::default();
        project.paths.insert(dir.clone());
        // A nested repository cannot hide a parent checkout.
        for parent in dir.ancestors() {
            let dot = parent.join(".git");
            let git = match fs::symlink_metadata(&dot) {
                Ok(m) if m.is_dir() => dot,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                _ => {
                    ensure!(regular(&dot)?, "invalid .git file");
                    let text = fs::read_to_string(&dot)?;
                    parent
                        .join(
                            text.trim()
                                .strip_prefix("gitdir: ")
                                .context("invalid .git file")?,
                        )
                        .canonicalize()?
                }
            };
            let common = if regular(&git.join("commondir"))? {
                let common = git
                    .join(fs::read_to_string(git.join("commondir"))?.trim())
                    .canonicalize()?;
                if common.ends_with(".git") {
                    project.paths.insert(
                        common
                            .parent()
                            .context("invalid common directory")?
                            .to_owned(),
                    );
                }
                common
            } else {
                git.clone()
            };
            if !remotes {
                continue;
            }
            ensure!(regular(&common.join("config"))?, "Git config missing");
            project.read_remotes(&common.join("config"))?;
            if regular(&git.join("config.worktree"))? {
                project.read_remotes(&git.join("config.worktree"))?;
            }
        }
        Ok(project)
    }

    fn read_remotes(&mut self, file: &Path) -> Result<()> {
        // Parse just this file. No repository discovery, includes, URL
        // rewrites, hooks, credential helpers or network operations.
        let out = Command::new("/usr/bin/git")
            .current_dir("/")
            .env_clear()
            .args(["config", "--no-includes", "--null", "--file"])
            .arg(file)
            .args([
                "--get-regexp",
                r"^(remote\..*\.(push)?url|include(if\..*)?\.path)$",
            ])
            .output()
            .context("cannot read Git configuration")?;
        if out.status.code() == Some(1) {
            return Ok(());
        }
        ensure!(out.status.success(), "invalid Git configuration");
        for item in std::str::from_utf8(&out.stdout)?.split_terminator('\0') {
            let (key, url) = item.split_once('\n').context("invalid Git metadata")?;
            if !key.starts_with("remote.") {
                bail!("Git includes make routing ambiguous");
            }
            self.remotes.insert(remote(url)?);
        }
        Ok(())
    }

    pub fn matches<'a>(&self, rules: &'a [Rule]) -> Vec<&'a Rule> {
        let mut hits = BTreeSet::new();
        let mut add = |mut group: Vec<(usize, &Rule)>| {
            group.sort_by_key(|(_, r)| (r.kind == Kind::Repository, r.pattern.len()));
            let start = group.iter().rposition(|(_, r)| r.exception).unwrap_or(0);
            hits.extend(group[start..].iter().map(|(i, _)| *i));
        };
        for path in &self.paths {
            add(rules
                .iter()
                .enumerate()
                .filter(|(_, r)| r.kind == Kind::Directory && path.starts_with(&r.pattern))
                .collect());
        }
        for repo in &self.remotes {
            add(rules
                .iter()
                .enumerate()
                .filter(|(_, r)| match r.kind {
                    Kind::Directory => false,
                    Kind::Repository => *repo == r.pattern,
                    Kind::Namespace => repo
                        .strip_prefix(&r.pattern)
                        .is_some_and(|s| s.starts_with('/')),
                })
                .collect());
        }
        hits.into_iter().map(|i| &rules[i]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remotes_and_worktrees_keep_independent_restrictions() {
        assert_eq!(
            remote("git@github.com:123/Widget.git").unwrap(),
            "github.com/123/widget"
        );
        let tmp = tempfile::tempdir().unwrap();
        let main = tmp.path().join("work");
        let linked = tmp.path().join("other");
        let git = main.join(".git/worktrees/other");
        fs::create_dir_all(&git).unwrap();
        fs::create_dir_all(&linked).unwrap();
        fs::write(linked.join(".git"), format!("gitdir: {}", git.display())).unwrap();
        fs::write(git.join("commondir"), "../..").unwrap();
        fs::write(main.join(".git/config"), "[remote \"origin\"]\nurl=git@EXAMPLE.com:org/lib.git\npushurl=https://user:secret@example.com/me/lib.git\n").unwrap();
        let rule = |kind, s: &str, exception| Rule {
            kind,
            pattern: s.into(),
            policy: s.into(),
            exception,
        };
        let rules = [
            rule(
                Kind::Directory,
                main.canonicalize().unwrap().to_str().unwrap(),
                false,
            ),
            rule(Kind::Namespace, "example.com/org", false),
            rule(Kind::Repository, "example.com/org/lib", true),
            rule(Kind::Repository, "example.com/me/lib", false),
        ];
        for path in [main, linked] {
            let p = Project::discover(&path, true).unwrap();
            let hits = p.matches(&rules);
            assert_eq!(hits.len(), 3);
            assert_eq!(hits[0].kind, Kind::Directory);
            assert_eq!(hits[1].kind, Kind::Repository);
        }
        assert_eq!(
            remote("ssh://git@EXAMPLE.com:22/org/lib.git/").unwrap(),
            "example.com/org/lib"
        );
        assert!(
            Project::repository("https://example.com/organization/lib")
                .unwrap()
                .matches(&rules)
                .is_empty()
        );
    }
}
