use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use anyhow::Result;
use inferfolio::credentials::digest;
use serde::{Deserialize, Serialize};

use crate::{
    fsx, gauge,
    store::{Entry, Store},
};

const MAX_AGE_MS: i64 = 30 * 60_000;
const LIMIT: u64 = 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Rejections {
    version: u8,
    access_token_sha256: String,
    first_rejected_at_ms: i64,
    last_rejected_at_ms: i64,
}

impl Rejections {
    fn matches(&self, access: &str, now: i64, grace: i64) -> bool {
        let first = self.first_rejected_at_ms;
        let last = self.last_rejected_at_ms;
        self.version == 1
            && first > 0
            && first < last
            && last <= now
            && now - last <= MAX_AGE_MS
            && last - first >= grace
            && self.access_token_sha256 == digest(access.as_bytes())
    }
}

fn local_record<T: serde::de::DeserializeOwned>(
    path: &Path,
    limit: u64,
    forbidden: u32,
) -> io::Result<T> {
    let dir = fs::symlink_metadata(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    // SAFETY: geteuid takes no arguments and cannot fail.
    let uid = unsafe { libc::geteuid() };
    if !dir.is_dir() || dir.uid() != uid || dir.mode() & 0o022 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != uid || meta.mode() & forbidden != 0 || meta.nlink() != 1 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    serde_json::from_slice(&bytes).map_err(|_| io::ErrorKind::InvalidData.into())
}

fn private_record<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<T> {
    local_record(path, LIMIT, 0o7177)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
enum Budget {
    Spent(i64),
    Recovered(i64),
}

pub fn reserve(
    store: &Store,
    entry: &Entry,
    access: &str,
    pending: bool,
    snapshot: &Path,
    grace: i64,
    now: i64,
) -> Result<bool> {
    let Some(dir) = snapshot.parent() else {
        return Ok(false);
    };
    let evidence = private_record::<Rejections>(&dir.join("tokengauge-codex-401.json"));
    let rejected = evidence
        .as_ref()
        .ok()
        .filter(|r| r.matches(access, now, grace));
    if pending {
        return Ok(rejected.is_some());
    }

    let seat = digest(entry.meta.account_id.as_bytes());
    let path = store.root().join(format!(".codex-recovery-{seat}.json"));
    let save = |state: Budget| -> Result<()> {
        fsx::write_private(&path, &serde_json::to_string(&state)?)?;
        File::open(store.root())?.sync_all()?;
        Ok(())
    };
    let since = match private_record::<Budget>(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
        Ok(Budget::Recovered(at)) if at > 0 => at,
        Ok(Budget::Spent(at)) if at > 0 && at <= now => {
            if entry.meta.captured_at > at {
                entry.meta.captured_at
            } else {
                if evidence
                    .as_ref()
                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
                    && let Ok(data) = local_record(snapshot, gauge::LIMIT, 0o022)
                    && let Some(asked) = gauge::confirmed_codex_usage(&data, &entry.name, now)
                    && asked > at
                    && asked > store.credential_changed_at("codex", &entry.name)?
                {
                    save(Budget::Recovered(asked))?;
                }
                return Ok(false);
            }
        }
        _ => return Ok(false),
    };
    if rejected.is_some_and(|r| r.first_rejected_at_ms > since) {
        save(Budget::Spent(now))?;
        return Ok(true);
    }
    Ok(false)
}
