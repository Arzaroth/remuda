//! A private directory the user can put first on PATH. No shell edits,
//! no replacement of dispatchers belonging to another program.
use std::env;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

use crate::{fsx, store::Store};

pub fn install(store: &Store, remove: bool) -> Result<()> {
    let dir = store.root().join(".shims");
    let exe = env::current_exe()?;
    if !remove {
        fsx::create_private_dir(&dir)?;
    }
    for cli in ["claude", "codex"] {
        let path = dir.join(cli);
        match fs::symlink_metadata(&path) {
            Ok(_) => {
                ensure!(
                    fs::read_link(&path).ok().as_ref() == Some(&exe),
                    "refusing to change {}",
                    path.display()
                );
                if remove {
                    fs::remove_file(path)?;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !remove {
                    symlink(&exe, &path)?;
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    println!("{}", dir.display());
    Ok(())
}

pub fn command(cli: &str, managed: bool) -> Result<Command> {
    let me = env::current_exe()?.metadata()?;
    let path = env::var_os("PATH").context("PATH is missing")?;
    let mut dirs = Vec::new();
    let mut target = None;
    let mut dispatcher = false;
    for dir in env::split_paths(&path) {
        let file = dir.join(cli);
        if let Ok(meta) = file.metadata() {
            if meta.ino() == me.ino() && meta.dev() == me.dev() {
                continue;
            }
            let omarchy = dir.ends_with("omarchy/agent-accounts/bin");
            if target.is_none()
                && meta.is_file()
                && meta.permissions().mode() & 0o111 != 0
                && (!managed || (dir.is_absolute() && !omarchy))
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
