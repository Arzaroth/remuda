//! A private directory the user can put first on PATH. No shell edits,
//! no replacement of dispatchers belonging to another program.
use std::env;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

use crate::{fsx, store::Store};

/// The CLIs a shim stands in for.
pub const CLIS: [&str; 3] = ["claude", "codex", "grok"];

pub fn install(store: &Store, remove: bool) -> Result<()> {
    let dir = store.root().join(".shims");
    let exe = env::current_exe()?;
    if !remove {
        fsx::create_private_dir(&dir)?;
    }
    let mut changes = Vec::new();
    for cli in CLIS {
        let path = dir.join(cli);
        match fs::symlink_metadata(&path) {
            Ok(_) => {
                ensure!(
                    fs::read_link(&path).ok().as_ref() == Some(&exe),
                    "refusing to change {}",
                    path.display()
                );
                if remove {
                    changes.push(path);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !remove {
                    changes.push(path);
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    for path in changes {
        if remove {
            fs::remove_file(path)?;
        } else {
            symlink(&exe, path)?;
        }
    }
    println!("{}", dir.display());
    Ok(())
}

pub fn command(cli: &str, configured: bool) -> Result<Command> {
    let me = env::current_exe()?.metadata()?;
    let path = env::var_os("PATH").context("PATH is missing")?;
    let mut dirs = Vec::new();
    let mut target = None;
    let mut dispatcher = false;
    for dir in env::split_paths(&path) {
        let file = dir.join(cli);
        if let Ok(meta) = file.metadata() {
            let resolved = dir.canonicalize().unwrap_or_else(|_| dir.clone());
            if (meta.ino() == me.ino() && meta.dev() == me.dev())
                || (resolved.ends_with(".shims")
                    && file.is_symlink()
                    && file
                        .canonicalize()
                        .is_ok_and(|path| path.ends_with("remuda")))
            {
                continue;
            }
            // Even an unmatched project can launch a protected child. Omarchy
            // would remove our shim from PATH for that child.
            let dispatcher_dir = "omarchy/agent-accounts/bin";
            let omarchy = dir.ends_with(dispatcher_dir)
                || resolved.ends_with(dispatcher_dir)
                || file
                    .canonicalize()
                    .is_ok_and(|f| f.parent().is_some_and(|d| d.ends_with(dispatcher_dir)));
            if target.is_none()
                && meta.is_file()
                && meta.permissions().mode() & 0o111 != 0
                && (!configured || (dir.is_absolute() && !omarchy))
            {
                target = Some(std::path::absolute(file)?);
                dispatcher = omarchy;
            }
        }
        dirs.push(dir);
    }
    let Some(target) = target else {
        bail!("no executable {cli} beyond the dispatchers on PATH")
    };
    let mut cmd = Command::new(target);
    // Omarchy does a second PATH lookup. It must not find our shim again.
    if dispatcher {
        cmd.env("PATH", env::join_paths(dirs)?);
    }
    Ok(cmd)
}
