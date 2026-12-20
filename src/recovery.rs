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
    if bytes.len() as u64 > limit || !bytes.trim_ascii_start().starts_with(b"{") {
        return Err(io::ErrorKind::InvalidData.into());
    }
    serde_json::from_slice(&bytes).map_err(|_| io::ErrorKind::InvalidData.into())
}

fn private_record<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<T> {
    local_record(path, LIMIT, 0o7177)
}

#[derive(Clone, Copy, Deserialize, Serialize)]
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
) -> Result<Option<remuda_core::ops::CancelRecovery>> {
    let Some(dir) = snapshot.parent() else {
        return Ok(None);
    };
    let evidence = private_record::<Rejections>(&dir.join("tokengauge-codex-401.json"));
    let rejected = evidence
        .as_ref()
        .ok()
        .filter(|r| r.matches(access, now, grace));
    if pending {
        return if rejected.is_some() {
            Ok(Some(Box::new(|| Ok(()))))
        } else {
            Ok(None)
        };
    }

    let seat = digest(entry.meta.account_id.as_bytes());
    let path = store.root().join(format!(".codex-recovery-{seat}.json"));
    let previous = match private_record::<Budget>(&path) {
        Ok(state) => Some(state),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(_) => return Ok(None),
    };
    let root = store.root().to_owned();
    let save = move |state: Option<Budget>| -> Result<()> {
        match state {
            Some(state) => fsx::write_private(&path, &serde_json::to_string(&state)?)?,
            None => fs::remove_file(&path)?,
        }
        File::open(&root)?.sync_all()?;
        Ok(())
    };
    let since = match previous {
        None => 0,
        Some(Budget::Recovered(at)) if at > 0 => at,
        Some(Budget::Spent(at)) if at > 0 && at <= now => {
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
                    save(Some(Budget::Recovered(asked)))?;
                }
                return Ok(None);
            }
        }
        _ => return Ok(None),
    };
    if rejected.is_some_and(|r| r.first_rejected_at_ms > since) {
        save(Some(Budget::Spent(now)))?;
        return Ok(Some(Box::new(move || save(previous))));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use remuda_core::Identity;
    use serde_json::{Value, json};
    use std::os::unix::fs::{PermissionsExt, symlink};

    const V1: &str = include_str!("../tests/fixtures/tokengauge-codex-401.json");
    const ACCESS: &str = "synthetic-access";
    const LAST: i64 = 1_700_001_200_000;

    #[test]
    fn shared_v1_fixture_requires_two_recent_observations_of_the_exact_access_token() {
        let mut r: Rejections = serde_json::from_str(V1).unwrap();
        assert!(r.matches(ACCESS, LAST + 1_800_000, 1_200_000));
        assert!(!r.matches(ACCESS, LAST + 1_800_001, 0));
        assert!(!r.matches(ACCESS, LAST, 1_200_001));
        assert!(!r.matches(ACCESS, LAST - 1, 0));
        assert!(!r.matches("synthetic-access ", LAST, 0));
        for first in [i64::MIN, 0, LAST, LAST + 1] {
            r.first_rejected_at_ms = first;
            assert!(!r.matches(ACCESS, LAST, 0));
        }
        r.first_rejected_at_ms = LAST - 1;
        assert!(r.matches(ACCESS, LAST, 0));
        r.version = 2;
        assert!(!r.matches(ACCESS, LAST, 0));
        r.version = 1;
        r.access_token_sha256.make_ascii_uppercase();
        assert!(!r.matches(ACCESS, LAST, 0));
    }

    #[test]
    fn evidence_is_private_bounded_and_strict() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("evidence");
        let read = || private_record::<Rejections>(&path).is_ok();
        assert!(!read());
        let r: Rejections = serde_json::from_str(V1).unwrap();
        for body in [
            "{".into(),
            json!([
                r.version,
                r.access_token_sha256,
                r.first_rejected_at_ms,
                r.last_rejected_at_ms
            ])
            .to_string(),
            V1.replace("1,", "1,\"version\":1,"),
            V1.replace("1,", "1,\"extra\":1,"),
            format!("{V1}{}", " ".repeat(1024)),
        ] {
            fsx::write_private(&path, &body).unwrap();
            assert!(!read());
        }
        fsx::write_private(&path, V1).unwrap();
        assert!(read());
        let other = tmp.path().join("other");
        fs::hard_link(&path, &other).unwrap();
        assert!(!read());
        fs::remove_file(&path).unwrap();
        symlink(&other, &path).unwrap();
        assert!(!read());
        fs::remove_file(&path).unwrap();
        fs::rename(&other, &path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!read());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o777)).unwrap();
        assert!(!read());
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o700)).unwrap();
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(!read());
    }

    #[test]
    fn only_a_later_sign_in_or_confirmed_quota_rearms_the_seat() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        let mut entry = Entry::new(
            "codex",
            "work",
            json!({}),
            Identity {
                account_id: "seat".into(),
                email: String::new(),
                oauth_account: None,
            },
            1,
        );
        store.save(&entry).unwrap();
        let at = store.credential_changed_at("codex", "work").unwrap() + 1000;
        let snapshot = tmp.path().join("usage.json");
        let evidence = tmp.path().join("tokengauge-codex-401.json");
        let publish = |first: i64| {
            fsx::write_json(
                &evidence,
                &json!({
                    "version":1,"accessTokenSha256":digest(ACCESS.as_bytes()),
                    "firstRejectedAtMs":first,"lastRejectedAtMs":first + 1
                }),
            )
            .unwrap()
        };
        let attempt = |entry: &Entry, now| {
            reserve(&store, entry, ACCESS, false, &snapshot, 0, now)
                .unwrap()
                .is_some()
        };
        let defer = |now| {
            let cancel = reserve(&store, &entry, ACCESS, false, &snapshot, 0, now)
                .unwrap()
                .unwrap();
            cancel().unwrap();
        };
        publish(at);
        defer(at + 1);
        assert!(attempt(&entry, at + 1));
        assert!(!attempt(&entry, at + 1));
        fs::remove_file(&evidence).unwrap();
        let asked = at + 2;
        let quota = json!({"meta":{"updatedAtMs":asked}, "payloads":[{"provider":"codex","credential":"work",
            "usage":{"updatedAt":jiff::Timestamp::from_millisecond(asked).unwrap().to_string(),"primary":{"usedPercent":3}}}]});
        for (key, value) in [
            ("stale", json!(true)),
            ("error", json!({})),
            ("credential", json!("other")),
            ("usage", Value::Null),
        ] {
            let mut bad = quota.clone();
            bad["payloads"][0][key] = value;
            assert_eq!(gauge::confirmed_codex_usage(&bad, "work", asked), None);
        }
        assert_eq!(
            gauge::confirmed_codex_usage(&quota, "work", asked - 1),
            None
        );
        assert_eq!(
            gauge::confirmed_codex_usage(&quota, "work", asked + 1_800_001),
            None
        );
        assert!(!attempt(&entry, asked));
        fsx::write_json(&snapshot, &quota).unwrap();
        assert!(!attempt(&entry, asked));
        publish(at);
        assert!(!attempt(&entry, asked + 1));
        publish(asked + 1);
        defer(asked + 2);
        publish(at);
        assert!(!attempt(&entry, asked + 2));
        publish(asked + 1);
        assert!(attempt(&entry, asked + 2));
        entry.name = "renamed".into();
        publish(asked + 3);
        assert!(!attempt(&entry, asked + 4));
        entry.meta.captured_at = asked + 4;
        assert!(!attempt(&entry, asked + 5));
        publish(asked + 5);
        assert!(attempt(&entry, asked + 6));
        let path = tmp
            .path()
            .join(format!(".codex-recovery-{}.json", digest(b"seat")));
        fs::write(path, "{").unwrap();
        assert!(!attempt(&entry, asked + 7));
    }
}
