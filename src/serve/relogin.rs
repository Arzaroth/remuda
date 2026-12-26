use std::collections::HashMap;
use std::sync::{Arc, Mutex, atomic::AtomicUsize};
use std::time::{Duration, Instant};

use remuda_core::capture::{LoginTarget, SavedButNotInstalled};
use remuda_proxy::Refusal;
use serde::Deserialize;
use serde_json::{Value, json};

use super::App;
use crate::{fsx, pkce, provider::PendingLogin, proxy};

const LIFETIME: Duration = Duration::from_secs(600);

#[derive(Deserialize)]
#[serde(deny_unknown_fields, tag = "action", rename_all = "lowercase")]
enum Request {
    Begin { provider: String, name: String },
    Finish { id: String, code: Option<String> },
}

struct Pending {
    id: String,
    provider: String,
    name: String,
    started: Instant,
    target: LoginTarget,
    login: Box<dyn PendingLogin>,
}

type Slot = Arc<Mutex<Option<Pending>>>;

#[derive(Default)]
pub(super) struct Sessions {
    pending: Mutex<HashMap<String, Slot>>,
    active: Arc<AtomicUsize>,
}

impl Sessions {
    pub fn forget(&self, id: &str) {
        if let Ok(mut slots) = self.pending.lock() {
            slots.remove(id);
        }
    }

    pub fn expire(&self) {
        if let Ok(mut slots) = self.pending.lock() {
            slots.retain(|_, slot| {
                Arc::strong_count(slot) > 1
                    || slot.try_lock().is_ok_and(|pending| {
                        pending
                            .as_ref()
                            .is_some_and(|p| p.started.elapsed() < LIFETIME)
                    })
            });
        }
    }

    fn current(&self, id: &str, slot: &Slot) -> bool {
        self.pending
            .lock()
            .is_ok_and(|slots| slots.get(id).is_some_and(|s| Arc::ptr_eq(s, slot)))
    }
}

fn refuse(status: u16, message: &str) -> Refusal {
    Refusal {
        status,
        message: message.into(),
        retry_after_secs: None,
    }
}

fn denied() -> Refusal {
    refuse(403, "this proxy key cannot renew that login")
}

fn unavailable() -> Refusal {
    refuse(503, "cannot start sign-in on this server")
}

impl App {
    fn permitted_key(&self, token: &str) -> Result<proxy::settings::Key, Refusal> {
        let settings = self.proxy_file().read().map_err(|_| denied())?;
        settings
            .matching(token)
            .filter(|key| settings.enabled && key.relogin)
            .cloned()
            .ok_or_else(denied)
    }

    fn permitted_login(
        &self,
        key: &proxy::settings::Key,
        id: &str,
        name: &str,
    ) -> Result<&dyn proxy::Inference, Refusal> {
        let p = self
            .providers
            .iter()
            .find(|p| p.id() == id && p.signs_out())
            .ok_or_else(denied)?;
        let entries = proxy::scoped::visible_logins(
            &self.store,
            key.scope.as_ref(),
            std::slice::from_ref(p),
            Some(name),
        )?;
        if !entries
            .iter()
            .any(|e| e.provider == id && e.name == name && e.has_verified_identity())
        {
            return Err(denied());
        }
        Ok(p.as_ref())
    }

    pub(super) fn remote_login(&self, token: &str, body: Value) -> Result<Value, Refusal> {
        let request: Request =
            serde_json::from_value(body).map_err(|_| refuse(400, "invalid sign-in request"))?;
        let _admission = remuda_proxy::http::Slot::take(&self.relogins.active, 4)
            .ok_or_else(|| refuse(503, "too many sign-ins in progress, try again later"))?;
        let lock = fsx::lock_within(self.store.root(), Duration::from_secs(2))
            .map_err(|_| unavailable())?
            .ok_or_else(unavailable)?;
        let key = self.permitted_key(token)?;
        let slot = self
            .relogins
            .pending
            .lock()
            .map_err(|_| unavailable())?
            .entry(key.id.clone())
            .or_default()
            .clone();
        let mut pending = slot
            .try_lock()
            .map_err(|_| refuse(409, "this key is completing another sign-in"))?;
        match request {
            Request::Begin { provider, name } => {
                let p = self.permitted_login(&key, &provider, &name)?;
                let target = LoginTarget::read(&self.store, p, &name, false)
                    .map_err(|_| refuse(409, "login in use or unavailable"))?;
                if !target.exists() {
                    return Err(denied());
                }
                drop(lock);
                let login = p.begin_login(true).map_err(|_| unavailable())?;
                if login.local_only() || !login.fields().is_empty() {
                    return Err(denied());
                }
                let id = pkce::random().map_err(|_| unavailable())?;
                let answer = json!({"id": id, "url":login.url(), "userCode":login.user_code(), "needsCode":login.needs_code()});
                *pending = Some(Pending {
                    id,
                    provider,
                    name,
                    started: Instant::now(),
                    target,
                    login,
                });
                Ok(answer)
            }
            Request::Finish { id, code } => {
                if !pending
                    .as_ref()
                    .is_some_and(|p| p.id == id && p.started.elapsed() < LIFETIME)
                {
                    return Err(refuse(409, "sign-in no longer open"));
                }
                let attempt = pending.take().ok_or_else(denied)?;
                let p = self.permitted_login(&key, &attempt.provider, &attempt.name)?;
                drop(lock);
                let done = attempt
                    .login
                    .finish(code.as_deref())
                    .map_err(|_| refuse(400, "the provider could not complete sign-in"))?;
                let saved = attempt.target.save(&self.store, p, done, || {
                    let current = self
                        .permitted_key(token)
                        .map_err(|_| anyhow::anyhow!("permission revoked"))?;
                    anyhow::ensure!(
                        key.id == current.id && self.relogins.current(&key.id, &slot),
                        "permission changed"
                    );
                    self.permitted_login(&current, &attempt.provider, &attempt.name)
                        .map_err(|_| anyhow::anyhow!("login unavailable"))?;
                    Ok(())
                });
                match saved {
                    Ok(_) => Ok(json!({"renewed":true})),
                    Err(error) if error.is::<SavedButNotInstalled>() => {
                        Ok(json!({"saved":true,"installed":false}))
                    }
                    Err(_) => Err(refuse(
                        409,
                        "sign in with the same account, check permissions and close active sessions on the server",
                    )),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::testing::{OFFLINE, env};

    #[test]
    fn renewal_capacity_is_separate_from_status_and_survives_revocation() {
        let e = env(&OFFLINE);
        let app = super::super::tests::app(&e, &OFFLINE);
        let file = app.proxy_file();
        let key = file.add_key("watch", None).unwrap();
        file.edit(|s| {
            s.enabled = true;
            Ok(())
        })
        .unwrap();
        let slots: Vec<_> = (0..4)
            .map(|_| remuda_proxy::http::Slot::take(&app.relogins.active, 4).unwrap())
            .collect();
        app.relogins.forget(&key.id);
        let begin = || {
            app.remote_login(
                &key.key,
                json!({"action":"begin","provider":"claude","name":"work"}),
            )
        };
        assert_eq!(begin().unwrap_err().status, 503);
        assert!(proxy::Backend::login_status(&app, &key.key).is_ok());
        drop(slots);
        assert_eq!(begin().unwrap_err().status, 403);
    }
}
