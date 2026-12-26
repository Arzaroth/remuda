use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use inferfolio::plans::{Seat, max_plan, team_seat, tier_multiplier};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::callback::{Callback, page, redirect, respond};
use crate::fsx::{Changed, now_ms, read_json, update_json};
use crate::logbook::Reset;
use crate::oauth;
use crate::paths;
use crate::pkce;
use crate::provider::{
    Copied, Identity, KnownGrant, Login, PendingLogin, Provider, RunSpec, UsageRateLimited,
};
use crate::securestorage::SecureStorage;
use crate::store::Entry;

const MIRRORS: &str = "2.1.322";
const CLIENT_ID: &str = "9d1c250a-e61b-44d9-88ed-5944d1962f5e";
const AUTHORIZE_URL: &str = "https://claude.com/cai/oauth/authorize";
const TOKEN_URL: &str = "https://platform.claude.com/v1/oauth/token";
const REDIRECT_URI: &str = "https://platform.claude.com/oauth/code/callback";
const SIGNED_IN_URL: &str = "https://platform.claude.com/oauth/code/success?app=claude-code";
const API_URL: &str = "https://api.anthropic.com";
pub const CLI_USER_AGENT: &str = "claude-cli/2.1.304 (external, cli)";
/// The rate-limit tier of an account with no Claude plan.
const FREE_TIER: &str = "default_claude_ai";
const LOGIN_SCOPES: &[&str] = &[
    "org:create_api_key",
    "user:profile",
    "user:inference",
    "user:sessions:claude_code",
    "user:mcp_servers",
    "user:file_upload",
    "user:plugins",
];

pub const OAUTH_KEY: &str = "claudeAiOauth";

#[derive(Clone)]
pub struct Api {
    client: reqwest::blocking::Client,
    token_url: String,
    api_url: String,
    claims: Arc<Mutex<HashMap<(String, String), Claim>>>,
}

/// A reset asked for and not settled, by account and grant. The endpoint spends
/// one request id once, so asking again under it cannot spend a second reset.
struct Claim {
    request_id: String,
    asked: Instant,
    /// The endpoint never said what came of it, so it may have been spent.
    unanswered: bool,
    reset: Reset,
}

/// How long a claim is taken up again rather than started over.
const CLAIM_KEPT: Duration = Duration::from_secs(3600);

impl Api {
    pub fn claude() -> Result<Self> {
        #[cfg(debug_assertions)]
        if let Some(base) = std::env::var_os("REMUDA_TEST_CLAUDE_API") {
            let base = base.to_string_lossy();
            return Self::at(&format!("{base}/v1/oauth/token"), &base);
        }
        Self::at(TOKEN_URL, API_URL)
    }

    fn at(token_url: &str, api_url: &str) -> Result<Self> {
        Ok(Api {
            client: oauth::client()?,
            token_url: token_url.to_owned(),
            api_url: api_url.to_owned(),
            claims: Arc::default(),
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn local(base: &str) -> Self {
        Self::at(&format!("{base}/v1/oauth/token"), base).unwrap()
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: i64,
    refresh_token_expires_in: Option<i64>,
    scope: Option<String>,
    account: Option<TokenAccount>,
    organization: Option<TokenAccount>,
}

#[derive(Deserialize)]
struct TokenAccount {
    uuid: String,
}

fn post_token(api: &Api, body: &Value) -> Result<TokenResponse> {
    let answer = oauth::token_request(api.client.post(&api.token_url).json(body))?;
    serde_json::from_value(answer).context("malformed token response")
}

fn apply_tokens(oauth: &mut Map<String, Value>, t: &TokenResponse) {
    let now = now_ms();
    oauth.insert("accessToken".into(), json!(t.access_token));
    if let Some(refresh) = &t.refresh_token {
        oauth.insert("refreshToken".into(), json!(refresh));
    }
    oauth.insert("expiresAt".into(), json!(now + t.expires_in * 1000));
    if let Some(secs) = t.refresh_token_expires_in {
        oauth.insert("refreshTokenExpiresAt".into(), json!(now + secs * 1000));
    }
    if let Some(scope) = &t.scope {
        let scopes: Vec<&str> = scope.split_whitespace().collect();
        oauth.insert("scopes".into(), json!(scopes));
    }
}

/// Refreshes in place and returns the account id the token endpoint reports.
fn refresh(api: &Api, oauth: &mut Map<String, Value>) -> Result<Option<String>> {
    let refresh_token = oauth
        .get("refreshToken")
        .and_then(Value::as_str)
        .context("credential has no refresh token")?;
    let scopes = oauth
        .get("scopes")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let mut body = json!({
        "grant_type": "refresh_token",
        "refresh_token": refresh_token,
        "client_id": CLIENT_ID,
    });
    if !scopes.is_empty() {
        body["scope"] = json!(scopes);
    }
    let t = post_token(api, &body)?;
    apply_tokens(oauth, &t);
    Ok(t.account.map(|a| {
        inferfolio::accounts::claude(&a.uuid, t.organization.as_ref().map(|o| o.uuid.as_str()))
    }))
}

fn profile(api: &Api, access_token: &str) -> Result<Value> {
    let resp = api
        .client
        .get(format!("{}/api/oauth/profile", api.api_url))
        .bearer_auth(access_token)
        .header("Cache-Control", "no-cache")
        .send()
        .context("profile request failed")?;
    let status = resp.status();
    if !status.is_success() {
        bail!("profile endpoint answered {status}");
    }
    resp.json().context("malformed profile response")
}

/// The `oauthAccount` block Claude Code writes into `.claude.json` from a profile.
fn oauth_account_from_profile(p: &Value) -> Result<Value> {
    let account = p.get("account").context("profile has no account")?;
    let org = p
        .get("organization")
        .context("profile has no organization")?;
    let s = |v: &Value, k: &str| v.get(k).cloned().unwrap_or(Value::Null);
    let mut out = Map::new();
    out.insert("accountUuid".into(), s(account, "uuid"));
    out.insert("emailAddress".into(), s(account, "email"));
    out.insert("organizationUuid".into(), s(org, "uuid"));
    for (key, src) in [("displayName", "display_name"), ("fullName", "full_name")] {
        if let Some(v) = account
            .get(src)
            .filter(|v| v.as_str().is_some_and(|s| !s.is_empty()))
        {
            out.insert(key.into(), v.clone());
        }
    }
    out.insert(
        "hasExtraUsageEnabled".into(),
        json!(
            org.get("has_extra_usage_enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        ),
    );
    if let Some(v) = org.get("billing_type").filter(|v| !v.is_null()) {
        out.insert("billingType".into(), v.clone());
    }
    out.insert("accountCreatedAt".into(), s(account, "created_at"));
    if let Some(v) = org.get("subscription_created_at").filter(|v| !v.is_null()) {
        out.insert("subscriptionCreatedAt".into(), v.clone());
    }
    out.insert(
        "ccOnboardingFlags".into(),
        org.get("cc_onboarding_flags")
            .cloned()
            .unwrap_or_else(|| json!({})),
    );
    out.insert(
        "claudeCodeTrialEndsAt".into(),
        s(org, "claude_code_trial_ends_at"),
    );
    out.insert(
        "claudeCodeTrialDurationDays".into(),
        s(org, "claude_code_trial_duration_days"),
    );
    out.insert("seatTier".into(), s(org, "seat_tier"));
    out.insert("profileFetchedAt".into(), json!(now_ms()));
    Ok(Value::Object(out))
}

/// What a banked reset clears, in Claude Code's words and its order of
/// reading: a grant giving Fable's use back is a Fable reset whatever its
/// `type` says.
pub const RESET_KINDS: [&str; 4] = ["session", "weekly", "full", "fable"];

fn grant_kind(grant: &Value) -> &'static str {
    if grant.get("gives_back_weekly").and_then(Value::as_bool) == Some(true) {
        return "fable";
    }
    if let Some(kind) = grant
        .get("type")
        .and_then(Value::as_str)
        .and_then(|t| RESET_KINDS[..3].iter().find(|k| **k == t))
    {
        return kind;
    }
    let clears: Vec<&str> = grant
        .get("clears")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let session = clears.contains(&"five_hour");
    let other = clears.iter().any(|c| *c != "five_hour");
    match (session, other) {
        (true, false) => "session",
        (false, true) => "weekly",
        _ => "full",
    }
}

fn kind_name(kind: &str) -> &str {
    match kind {
        "session" => "5-hour",
        "fable" => "Fable",
        other => other,
    }
}

/// The grants the usage endpoint would accept now, of `kind` when one is asked.
fn accepted<'a>(cedar_ember: &'a Value, kind: Option<&str>) -> Vec<&'a Value> {
    if cedar_ember.get("eligible").and_then(Value::as_bool) != Some(true) {
        return Vec::new();
    }
    let at_limit = cedar_ember.get("at_limit").and_then(Value::as_bool) == Some(true);
    let flag = |g: &Value, k: &str| g.get(k).and_then(Value::as_bool) == Some(true);
    cedar_ember
        .get("grants")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|g| {
            g.get("resets_left").and_then(Value::as_f64).unwrap_or(0.0) >= 1.0
                && !flag(g, "paused")
                && flag(g, "usable_now")
                && (at_limit || !flag(g, "use_requires_limit"))
                && kind.is_none_or(|k| grant_kind(g) == k)
        })
        .collect()
}

/// Every limit the grant resets is at 0%, so spending it clears nothing:
/// claude.ai greys its button out for one.
fn nothing_to_clear(grant: &Value) -> bool {
    grant
        .get("percent_used")
        .and_then(Value::as_object)
        .is_some_and(|used| !used.is_empty() && used.values().all(|p| p.as_f64() == Some(0.0)))
}

/// The banked reset to spend: the one the usage endpoint names next while it
/// is of `kind`, else any it would accept now, never one with nothing to clear.
fn selected_grant<'a>(cedar_ember: &'a Value, kind: Option<&str>) -> Option<&'a Value> {
    let next = cedar_ember.get("next_grant_id").and_then(Value::as_str);
    accepted(cedar_ember, kind)
        .into_iter()
        .filter(|g| !nothing_to_clear(g) && g["id"].is_string())
        .min_by_key(|g| g["id"].as_str() != next)
}

#[cfg(test)]
fn usable_grant<'a>(block: &'a Value, kind: Option<&str>) -> Option<&'a str> {
    selected_grant(block, kind)?["id"].as_str()
}

fn reset_details(account: &str, usage: &Value, grant: &Value) -> Reset {
    let percent = |v: &Value| {
        v.as_f64()
            .filter(|n| (0.0..=100.0).contains(n))
            .map(|n| n.round() as u64)
    };
    let used = &grant["percent_used"];
    Reset {
        account: inferfolio::usage::account_digest(account),
        kind: grant_kind(grant).to_owned(),
        clears: grant["clears"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        weekly: percent(&usage["seven_day"]["utilization"]).or_else(|| percent(&used["seven_day"])),
        fable: percent(&used["seven_day_overage_included"]).or_else(|| {
            usage["limits"].as_array()?.iter().find_map(|limit| {
                (limit["kind"] == "weekly_scoped"
                    && limit["group"] == "weekly"
                    && limit["scope"]["model"]["display_name"] == "Fable")
                    .then(|| percent(&limit["percent"]))
                    .flatten()
            })
        }),
    }
}

/// Spends one of the login's banked usage-limit resets and returns what the
/// endpoint says came of it.
fn redeem_reset(
    api: &Api,
    access_token: &str,
    organization: &str,
    account: &str,
    kind: Option<&str>,
) -> Result<(String, Option<Reset>)> {
    if let Some(grant) = unanswered(api, account, kind) {
        return spend(api, access_token, organization, &grant);
    }
    let usage = api
        .client
        .get(format!("{}/api/oauth/usage?cedar_ember=1", api.api_url))
        .bearer_auth(access_token)
        .header("anthropic-beta", "oauth-2025-04-20")
        .header("User-Agent", CLI_USER_AGENT)
        .send()
        .context("usage request failed")?;
    let status = usage.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(UsageRateLimited.into());
    }
    if !status.is_success() {
        bail!("usage endpoint answered {status}");
    }
    let usage: Value = usage.json().context("malformed usage response")?;
    let cedar_ember = usage.get("cedar_ember").unwrap_or(&Value::Null);
    let Some(grant) = selected_grant(cedar_ember, kind) else {
        let what = kind.map_or("banked".into(), |k| kind_name(k).to_string());
        if accepted(cedar_ember, kind)
            .into_iter()
            .any(nothing_to_clear)
        {
            bail!("the {what} reset has nothing to clear yet: every limit it resets is at 0%");
        }
        bail!("no {what} reset can be used right now");
    };
    let grant = KnownGrant {
        id: grant["id"]
            .as_str()
            .context("the reset has no id")?
            .to_owned(),
        reset: reset_details(account, &usage, grant),
    };
    spend(api, access_token, organization, &grant)
}

/// The reset of `kind` this account asked for and never heard back about.
/// Until it answers, another one could be a second reset for one click.
fn unanswered(api: &Api, account: &str, kind: Option<&str>) -> Option<KnownGrant> {
    let digest = inferfolio::usage::account_digest(account);
    let claims = api.claims.lock().unwrap_or_else(PoisonError::into_inner);
    claims
        .iter()
        .filter(|(_, claim)| {
            claim.unanswered
                && claim.asked.elapsed() < CLAIM_KEPT
                && claim.reset.account == digest
                && kind.is_none_or(|k| claim.reset.kind == k)
        })
        .min_by_key(|(_, claim)| claim.asked)
        .map(|((_, id), claim)| KnownGrant {
            id: id.clone(),
            // Its readings are the first attempt's, up to an hour old.
            reset: Reset {
                weekly: None,
                fable: None,
                ..claim.reset.clone()
            },
        })
}

fn spend(
    api: &Api,
    access_token: &str,
    organization: &str,
    grant: &KnownGrant,
) -> Result<(String, Option<Reset>)> {
    let key = (grant.reset.account.clone(), grant.id.clone());
    let claims = || api.claims.lock().unwrap_or_else(PoisonError::into_inner);
    let (request_id, first) = {
        let mut claims = claims();
        claims.retain(|_, claim| claim.asked.elapsed() < CLAIM_KEPT);
        match claims.get(&key) {
            Some(claim) => (claim.request_id.clone(), false),
            None => {
                let request_id = pkce::uuid()?;
                let claim = Claim {
                    request_id: request_id.clone(),
                    asked: Instant::now(),
                    unanswered: true,
                    reset: grant.reset.clone(),
                };
                claims.insert(key.clone(), claim);
                (request_id, true)
            }
        }
    };
    let resp = api
        .client
        .post(format!(
            "{}/api/organizations/{organization}/reset_rate_limits",
            api.api_url
        ))
        .bearer_auth(access_token)
        .header("anthropic-beta", "oauth-2025-04-20")
        .header("User-Agent", CLI_USER_AGENT)
        .json(&json!({"program": "cedar_ember", "grant_id": grant.id, "request_id": request_id}))
        .send()
        .context("reset request failed, and it may have gone through: check the card once TokenGauge updates before trying again")?;
    let status = resp.status();
    if !status.is_success() {
        // A refusal is about this attempt and says nothing of an earlier one.
        if first && status.is_client_error() && status != reqwest::StatusCode::REQUEST_TIMEOUT {
            claims().remove(&key);
        }
        let body = resp.text().unwrap_or_default();
        bail!(
            "reset endpoint answered {status}: {}",
            oauth::excerpt(&body)
        );
    }
    let answer: Value = resp.json().unwrap_or(Value::Null);
    let result = answer["result"].as_str().unwrap_or("unknown");
    match result {
        "unknown" => {}
        "unavailable" => {
            if let Some(claim) = claims().get_mut(&key) {
                claim.unanswered = false;
            }
        }
        _ => {
            claims().remove(&key);
        }
    }
    let confirmed = matches!(result, "reset" | "applied");
    Ok((result.to_owned(), confirmed.then(|| grant.reset.clone())))
}

fn subscription_type(org_type: Option<&str>) -> Value {
    match org_type {
        Some("claude_max") => json!("max"),
        Some("claude_pro") => json!("pro"),
        Some("claude_enterprise") => json!("enterprise"),
        Some("claude_team") => json!("team"),
        _ => Value::Null,
    }
}

struct Pkce {
    pub url: String,
    redirect_uri: String,
    verifier: String,
    state: String,
}

/// `redirect_uri` is Claude's page that shows the code to paste, or a local
/// callback.
fn start_login(redirect_uri: &str, state: String) -> Result<Pkce> {
    let verifier = pkce::random()?;
    let challenge = pkce::challenge(&verifier);
    let url = reqwest::Url::parse_with_params(
        AUTHORIZE_URL,
        &[
            ("code", "true"),
            ("client_id", CLIENT_ID),
            ("response_type", "code"),
            ("redirect_uri", redirect_uri),
            ("scope", &LOGIN_SCOPES.join(" ")),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", &state),
        ],
    )?
    .to_string();
    Ok(Pkce {
        url,
        redirect_uri: redirect_uri.to_owned(),
        verifier,
        state,
    })
}

struct ClaudeLogin {
    pub oauth: Value,
    pub oauth_account: Value,
}

/// Exchanges the `code#state` string the callback page shows.
fn finish_pasted(api: &Api, pkce: &Pkce, pasted: &str) -> Result<ClaudeLogin> {
    let pasted = pasted.trim();
    let (code, state) = pasted
        .split_once('#')
        .unwrap_or((pasted, pkce.state.as_str()));
    if state != pkce.state {
        bail!("the pasted code belongs to another login attempt");
    }
    finish_login(api, pkce, code)
}

fn finish_login(api: &Api, pkce: &Pkce, code: &str) -> Result<ClaudeLogin> {
    let t = post_token(
        api,
        &json!({
            "grant_type": "authorization_code",
            "code": code,
            "redirect_uri": pkce.redirect_uri,
            "client_id": CLIENT_ID,
            "code_verifier": pkce.verifier,
            "state": pkce.state,
        }),
    )?;
    let p = profile(api, &t.access_token)?;
    let mut oauth = Map::new();
    apply_tokens(&mut oauth, &t);
    apply_plan(&mut oauth, &p);
    Ok(ClaudeLogin {
        oauth: Value::Object(oauth),
        oauth_account: oauth_account_from_profile(&p)?,
    })
}

/// The plan a profile names, as Claude Code files it beside the tokens.
fn apply_plan(oauth: &mut Map<String, Value>, p: &Value) {
    let org = p.get("organization");
    oauth.insert(
        "subscriptionType".into(),
        subscription_type(
            org.and_then(|o| o.get("organization_type"))
                .and_then(Value::as_str),
        ),
    );
    oauth.insert(
        "rateLimitTier".into(),
        org.and_then(|o| o.get("rate_limit_tier"))
            .cloned()
            .unwrap_or(Value::Null),
    );
}

fn identity_of(oauth_account: Value) -> Result<Identity> {
    let field = |k: &str| {
        oauth_account
            .get(k)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    Ok(Identity {
        account_id: inferfolio::accounts::claude(
            &field("accountUuid").context("oauthAccount has no accountUuid")?,
            field("organizationUuid").as_deref(),
        ),
        email: field("emailAddress").unwrap_or_default(),
        oauth_account: Some(oauth_account),
    })
}

/// Claude Code names the session each of its processes runs in
/// `sessions/<pid>.json`, with the process's start time, and removes it on
/// exit. A `/clear` moves the process to a new session id.
fn session_of(home: &std::path::Path, pid: u32, start: u64) -> Option<String> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Running {
        session_id: String,
        proc_start: String,
    }
    let path = home.join("sessions").join(format!("{pid}.json"));
    let running: Running = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (running.proc_start == crate::pidstart::claude_proc_start(start)
        && !running.session_id.is_empty())
    .then_some(running.session_id)
}

/// Claude Code: the login is `claudeAiOauth` in `.credentials.json`, and the
/// account its UI shows is `oauthAccount` in `.claude.json`.
pub struct Claude {
    storage: SecureStorage,
    config_path: PathBuf,
    api: Api,
}

impl Claude {
    /// The token and organization a reset of this login's is spent with.
    fn spender<'a>(&self, entry: &'a Entry) -> Result<(&'a str, &'a str)> {
        if self
            .expires_at(&entry.creds)
            .is_some_and(|at| at <= now_ms())
        {
            bail!(
                "{}'s access token has expired: refresh it, or run claude if it is the login in use, then try again",
                entry.qualified()
            );
        }
        let access = self
            .access_token(&entry.creds)
            .context("stored credential has no access token")?;
        let organization = account_field(entry, "organizationUuid")
            .filter(|o| !o.is_empty() && o.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
            .context("stored credential names no organization")?;
        Ok((access, organization))
    }

    pub fn api_base(&self) -> &str {
        &self.api.api_url
    }

    pub fn from_env() -> Result<Self> {
        Ok(Claude {
            storage: match crate::keychain::tool() {
                Some(security) => SecureStorage::with_keychain(
                    paths::claude_credentials(),
                    crate::keychain::Keychain::new(
                        security,
                        paths::claude_keychain_service(),
                        crate::keychain::account(std::env::var("USER").ok()),
                    ),
                ),
                None => SecureStorage::in_file(paths::claude_credentials()),
            },
            config_path: paths::claude_config(),
            api: Api::claude()?,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn at(dir: &std::path::Path, api: Api) -> Self {
        Claude {
            storage: SecureStorage::in_file(dir.join(".credentials.json")),
            config_path: dir.join(".claude.json"),
            api,
        }
    }

    #[cfg(test)]
    pub fn in_keychain(
        dir: &std::path::Path,
        api: Api,
        keychain: crate::keychain::Keychain,
    ) -> Self {
        Claude {
            storage: SecureStorage::with_keychain(dir.join(".credentials.json"), keychain),
            config_path: dir.join(".claude.json"),
            api,
        }
    }

    fn oauth(creds: &Value) -> Option<&Map<String, Value>> {
        creds.get(OAUTH_KEY).and_then(Value::as_object)
    }
}

impl Provider for Claude {
    fn id(&self) -> &'static str {
        "claude"
    }

    fn name(&self) -> &'static str {
        "Claude Code"
    }

    fn home(&self) -> PathBuf {
        self.storage
            .file()
            .parent()
            .map(PathBuf::from)
            .unwrap_or_default()
    }

    fn run_sessions(&self) -> Option<crate::provider::SessionsOf> {
        Some(|home, pid, start, _| session_of(home, pid, start).into_iter().collect())
    }

    fn live_file(&self) -> Option<PathBuf> {
        self.storage.live_file().map(PathBuf::from)
    }

    fn access_token<'a>(&self, creds: &'a Value) -> Option<&'a str> {
        Self::oauth(creds)?.get("accessToken")?.as_str()
    }

    fn refresh_token<'a>(&self, creds: &'a Value) -> Option<&'a str> {
        Self::oauth(creds)?.get("refreshToken")?.as_str()
    }

    fn expires_at(&self, creds: &Value) -> Option<i64> {
        Self::oauth(creds)?.get("expiresAt")?.as_i64()
    }

    fn refresh_expires_at(&self, creds: &Value) -> Option<i64> {
        Self::oauth(creds)?.get("refreshTokenExpiresAt")?.as_i64()
    }

    fn plan(&self, creds: &Value) -> String {
        let o = Self::oauth(creds);
        let get = |k| o.and_then(|o| o.get(k)).and_then(Value::as_str);
        let Some(sub) = get("subscriptionType") else {
            return match get("rateLimitTier") {
                Some(FREE_TIER) => "free",
                _ => "-",
            }
            .to_owned();
        };
        let tier = get("rateLimitTier").filter(|_| !is_team(sub));
        if let Some(plan) = tier
            .filter(|_| sub.eq_ignore_ascii_case("max"))
            .and_then(max_plan)
        {
            return plan.name().to_lowercase();
        }
        match tier.and_then(tier_multiplier) {
            Some(n) => format!("{sub} {n}x"),
            None => sub.to_owned(),
        }
    }

    fn live(&self) -> Result<Option<Value>> {
        let Some(file) = self.storage.read()? else {
            return Ok(None);
        };
        Ok(Self::oauth(&file)
            .filter(|o| {
                o.get("accessToken")
                    .and_then(Value::as_str)
                    .is_some_and(|t| !t.is_empty())
            })
            .map(|o| json!({ OAUTH_KEY: o })))
    }

    fn live_identity(&self, _creds: &Value) -> Result<Option<Identity>> {
        read_json(&self.config_path)?
            .and_then(|c| c.get("oauthAccount").cloned())
            .map(identity_of)
            .transpose()
    }

    fn identify(&self, creds: &Value) -> Result<Identity> {
        let access = self
            .access_token(creds)
            .context("credential has no access token")?;
        identity_of(oauth_account_from_profile(&profile(&self.api, access)?)?)
    }

    /// Writes the account first and the login second: Claude Code adopts a
    /// login when the credentials file changes, and by then the account the
    /// UI shows is already the new one. Every other key in both files is kept.
    fn install(&self, entry: &Entry, outgoing: Option<&Value>) -> Result<()> {
        let oauth = Self::oauth(&entry.creds)
            .context("stored credential has no login")?
            .clone();
        let account = entry
            .meta
            .oauth_account
            .clone()
            .context("stored credential has no oauthAccount")?;
        if read_json(&self.config_path)?.is_some_and(|v| !v.is_object()) {
            bail!("{} is not a JSON object", self.config_path.display());
        }
        if self.storage.read()?.is_some_and(|v| !v.is_object()) {
            bail!("{} is not a JSON object", self.storage.file().display());
        }
        let expected = outgoing.and_then(|o| o.get(OAUTH_KEY));
        let previous = read_json(&self.config_path)?.and_then(|c| c.get("oauthAccount").cloned());
        update_json(&self.config_path, |config| {
            config["oauthAccount"] = account.clone();
            Ok(())
        })?;
        let written = self.storage.update(|file| {
            if expected.is_some_and(|e| file.get(OAUTH_KEY) != Some(e)) {
                return Err(Changed.into());
            }
            file[OAUTH_KEY] = Value::Object(oauth.clone());
            Ok(())
        });
        if written.is_err() {
            let _ = update_json(&self.config_path, |config| {
                if config.get("oauthAccount") == Some(&account) {
                    match &previous {
                        Some(p) => config["oauthAccount"] = p.clone(),
                        None => {
                            config.as_object_mut().map(|c| c.remove("oauthAccount"));
                        }
                    }
                }
                Ok(())
            });
        }
        written
    }

    fn signs_out(&self) -> bool {
        true
    }

    /// The login goes first and the account second, the reverse of
    /// [`Self::install`], so Claude Code never shows an account it has no
    /// login for.
    fn sign_out(&self, outgoing: &Value) -> Result<()> {
        let expected = outgoing.get(OAUTH_KEY);
        self.storage.update(|file| {
            if file.get(OAUTH_KEY) != expected {
                return Err(Changed.into());
            }
            file.as_object_mut().map(|f| f.remove(OAUTH_KEY));
            Ok(())
        })?;
        if read_json(&self.config_path)?.is_some_and(|c| c.get("oauthAccount").is_some()) {
            update_json(&self.config_path, |config| {
                config.as_object_mut().map(|c| c.remove("oauthAccount"));
                Ok(())
            })?;
        }
        Ok(())
    }

    fn mirrors(&self) -> Option<&'static str> {
        Some(MIRRORS)
    }

    fn run_spec(&self) -> Option<RunSpec> {
        Some(RunSpec {
            command: "claude",
            var: "CLAUDE_CONFIG_DIR",
            dir: self.home(),
            unset: &[],
            copied: vec![
                Copied {
                    from: self.storage.file().to_owned(),
                    name: ".credentials.json",
                    login_keys: &[OAUTH_KEY],
                },
                Copied {
                    from: self.config_path.clone(),
                    name: ".claude.json",
                    login_keys: &["oauthAccount", "primaryApiKey", "customApiKeyResponses"],
                },
            ],
            private: &[".credentials.json", ".claude.json"],
        })
    }

    fn read_copied(&self, c: &Copied) -> Result<Option<Value>> {
        match c.from == self.storage.file() {
            true => self.storage.read(),
            false => read_json(&c.from),
        }
    }

    fn update_copied(&self, c: &Copied, edit: &dyn Fn(&mut Value) -> Result<()>) -> Result<()> {
        match c.from == self.storage.file() {
            true => self.storage.update(edit),
            false => update_json(&c.from, edit),
        }
    }

    fn forget_outside(&self) -> Result<()> {
        self.storage.forget()
    }

    fn access_only(&self, creds: &mut Value) -> bool {
        let Some(oauth) = creds.get_mut(OAUTH_KEY).and_then(Value::as_object_mut) else {
            return false;
        };
        oauth.insert("refreshToken".into(), json!(""));
        true
    }

    fn relocated(&self, dir: &std::path::Path) -> Option<Box<dyn Provider>> {
        Some(Box::new(Claude {
            storage: self.storage.relocated(dir),
            config_path: dir.join(".claude.json"),
            api: self.api.clone(),
        }))
    }

    fn refresh(&self, creds: &mut Value) -> Result<Option<String>> {
        let oauth = creds
            .get_mut(OAUTH_KEY)
            .and_then(Value::as_object_mut)
            .context("stored credential has no login")?;
        refresh(&self.api, oauth)
    }

    fn replan(&self, creds: &mut Value) -> Result<Option<Identity>> {
        let access = self
            .access_token(creds)
            .context("credential has no access token")?;
        let p = profile(&self.api, access)?;
        let identity = identity_of(oauth_account_from_profile(&p)?)?;
        let oauth = creds
            .get_mut(OAUTH_KEY)
            .and_then(Value::as_object_mut)
            .context("stored credential has no login")?;
        apply_plan(oauth, &p);
        Ok(Some(identity))
    }

    fn redeem_reset(&self, entry: &Entry, kind: Option<&str>) -> Result<String> {
        self.redeem_reset_with_details(entry, kind)
            .map(|(message, _)| message)
    }

    fn redeem_reset_with_details(
        &self,
        entry: &Entry,
        kind: Option<&str>,
    ) -> Result<(String, Option<Reset>)> {
        let (access, organization) = self.spender(entry)?;
        let (result, details) = redeem_reset(
            &self.api,
            access,
            organization,
            &entry.meta.account_id,
            kind,
        )?;
        Ok((
            format!("{}: banked reset {result}", entry.qualified()),
            details,
        ))
    }

    fn redeem_grant(&self, entry: &Entry, grant: &KnownGrant) -> Result<(String, Option<Reset>)> {
        let (access, organization) = self.spender(entry)?;
        let (result, details) = spend(&self.api, access, organization, grant)?;
        Ok((
            format!("{}: banked reset {result}", entry.qualified()),
            details,
        ))
    }

    fn begin_login(&self, paste: bool) -> Result<Box<dyn PendingLogin>> {
        let state = pkce::random()?;
        if paste {
            return Ok(Box::new(ClaudePending {
                api: self.api.clone(),
                pkce: start_login(REDIRECT_URI, state)?,
                callback: None,
            }));
        }
        let callback = Callback::bind(0, "/callback", state.clone(), "")?;
        let redirect_uri = format!("http://localhost:{}/callback", callback.port());
        let pkce = start_login(&redirect_uri, state)?;
        Ok(Box::new(ClaudePending {
            api: self.api.clone(),
            pkce,
            callback: Some(callback),
        }))
    }
}

struct ClaudePending {
    api: Api,
    pkce: Pkce,
    callback: Option<Callback>,
}

impl PendingLogin for ClaudePending {
    fn url(&self) -> &str {
        &self.pkce.url
    }

    fn needs_code(&self) -> bool {
        self.callback.is_none()
    }

    fn local_only(&self) -> bool {
        self.callback.is_some()
    }

    fn canceller(&self) -> Box<dyn Fn() + Send + Sync> {
        match &self.callback {
            Some(callback) => callback.canceller(),
            None => Box::new(|| {}),
        }
    }

    fn finish(self: Box<Self>, code: Option<&str>) -> Result<Login> {
        let done = match &self.callback {
            None => {
                let code = code.context("Claude needs the code the sign-in page shows")?;
                finish_pasted(&self.api, &self.pkce, code)?
            }
            Some(callback) => {
                let (stream, query) = callback.wait()?;
                let param = |k: &str| query.get(k).and_then(Value::as_str);
                let done = match (param("error"), param("code")) {
                    (Some(error), _) => Err(anyhow::anyhow!(
                        "the sign-in was refused: {}",
                        param("error_description").unwrap_or(error)
                    )),
                    (None, None) => Err(anyhow::anyhow!("the callback carried no code")),
                    (None, Some(code)) => finish_login(&self.api, &self.pkce, code),
                };
                match &done {
                    Ok(_) => redirect(&stream, SIGNED_IN_URL),
                    Err(e) => respond(
                        &stream,
                        "400 Bad Request",
                        &page(&format!("Sign-in failed: {e}")),
                    ),
                }
                done?
            }
        };
        Ok(Login {
            creds: json!({ OAUTH_KEY: done.oauth }),
            identity: identity_of(done.oauth_account)?,
        })
    }
}

fn is_team(subscription: &str) -> bool {
    subscription.to_ascii_lowercase().contains("team")
}

/// Whether a stored login holds a Team seat: its tokens say `team`, or say
/// nothing and its profile reported a Team seat tier. A token that names
/// another plan has left Team, whatever seat its profile last reported.
pub fn on_team(e: &Entry) -> bool {
    match token_field(e, "subscriptionType").map(str::trim) {
        Some(sub) if !sub.is_empty() => is_team(sub),
        _ => reported_seat(e).is_some_and(|t| t.starts_with("team_")),
    }
}

fn token_field<'a>(e: &'a Entry, key: &str) -> Option<&'a str> {
    Claude::oauth(&e.creds)?.get(key)?.as_str()
}

fn account_field<'a>(e: &'a Entry, key: &str) -> Option<&'a str> {
    e.meta.oauth_account.as_ref()?.get(key)?.as_str()
}

/// The seat a Team login holds, read off its seat tier and every rate-limit
/// tier it carries (`inferfolio::plans::team_seat`). `None` off a Team plan, and
/// for a seat tier nothing says the weight of.
pub fn seat(e: &Entry) -> Option<Seat> {
    if !on_team(e) {
        return None;
    }
    team_seat(
        account_field(e, "seatTier"),
        &[
            account_field(e, "userRateLimitTier"),
            token_field(e, "rateLimitTier")
                .filter(|_| token_field(e, "subscriptionType").is_some_and(is_team)),
        ],
    )
}

/// A seat as the user reads it.
pub fn seat_word(seat: Seat) -> &'static str {
    match seat {
        Seat::Standard => "standard",
        Seat::Premium => "premium",
    }
}

/// The seat tier the profile reported when the login was captured.
fn reported_seat(e: &Entry) -> Option<&str> {
    account_field(e, "seatTier").filter(|t| !t.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn browse(url: &str) -> String {
        use std::io::{Read, Write};
        let url = reqwest::Url::parse(url).unwrap();
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", url.port().unwrap())).unwrap();
        let target = format!("{}?{}", url.path(), url.query().unwrap_or_default());
        write!(stream, "GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    fn param(url: &str, key: &str) -> String {
        reqwest::Url::parse(url)
            .unwrap()
            .query_pairs()
            .find(|(k, _)| k == key)
            .unwrap()
            .1
            .into_owned()
    }

    #[test]
    fn a_sign_in_calls_back_to_a_local_port_and_lands_on_claudes_page() {
        let mut server = mockito::Server::new();
        let claude = Claude::at(
            std::path::Path::new("/nonexistent"),
            Api::local(&server.url()),
        );
        let pending = claude.begin_login(false).unwrap();
        assert!(!pending.needs_code());
        assert!(pending.local_only());
        let url = pending.url().to_owned();
        let redirect = param(&url, "redirect_uri");
        assert!(redirect.starts_with("http://localhost:"), "{redirect}");
        assert!(redirect.ends_with("/callback"), "{redirect}");
        assert_eq!(param(&url, "code"), "true");
        let state = param(&url, "state");
        let exchange = server
            .mock("POST", "/v1/oauth/token")
            .match_body(mockito::Matcher::PartialJson(json!({
                "grant_type": "authorization_code",
                "code": "the-code",
                "redirect_uri": redirect,
                "state": state,
            })))
            .with_body(
                json!({"access_token": "a-new", "refresh_token": "r-new", "expires_in": 28800})
                    .to_string(),
            )
            .create();
        server
            .mock("GET", "/api/oauth/profile")
            .with_body(crate::ops::testing::profile_body("u-new"))
            .create();

        let browser = std::thread::spawn(move || {
            let local = redirect.replace("localhost", "127.0.0.1");
            let forged = browse(&format!("{local}?code=x&state=forged"));
            let done = browse(&format!("{local}?code=the-code&state={state}"));
            (forged, done)
        });
        let login = pending.finish(None).unwrap();
        let (forged, done) = browser.join().unwrap();

        exchange.assert();
        assert!(forged.starts_with("HTTP/1.1 400"), "{forged}");
        assert!(done.starts_with("HTTP/1.1 302"), "{done}");
        assert!(
            done.contains(&format!("Location: {SIGNED_IN_URL}")),
            "{done}"
        );
        assert_eq!(login.identity.account_id, "u-new__o-1");
        assert_eq!(login.creds[OAUTH_KEY]["refreshToken"], "r-new");
    }

    #[test]
    fn a_refused_callback_ends_the_sign_in_and_says_why() {
        let claude = Claude::at(
            std::path::Path::new("/nonexistent"),
            Api::local("http://127.0.0.1:1"),
        );
        let pending = claude.begin_login(false).unwrap();
        let local = param(pending.url(), "redirect_uri").replace("localhost", "127.0.0.1");
        let state = param(pending.url(), "state");
        let browser = std::thread::spawn(move || {
            browse(&format!(
                "{local}?error=access_denied&error_description=no%20thanks&state={state}"
            ))
        });

        let err = pending.finish(None).err().unwrap();

        assert!(err.to_string().contains("no thanks"), "{err}");
        let answer = browser.join().unwrap();
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
    }

    #[test]
    fn pasting_keeps_claudes_own_redirect_and_no_local_port() {
        let claude = Claude::at(
            std::path::Path::new("/nonexistent"),
            Api::local("http://127.0.0.1:1"),
        );
        let pending = claude.begin_login(true).unwrap();
        assert!(pending.needs_code());
        assert!(!pending.local_only());
        assert_eq!(param(pending.url(), "redirect_uri"), REDIRECT_URI);
    }

    #[test]
    fn a_profile_maps_onto_the_block_claude_code_writes() {
        let p = json!({
            "account": {"uuid": "a-1", "email": "me@example.com", "display_name": "", "full_name": "Me", "created_at": "2025-01-01"},
            "organization": {"uuid": "o-1", "organization_type": "claude_max", "rate_limit_tier": "default_claude_max_20x", "billing_type": "stripe_subscription"}
        });
        let a = oauth_account_from_profile(&p).unwrap();
        assert_eq!(a["accountUuid"], "a-1");
        assert_eq!(a["emailAddress"], "me@example.com");
        assert_eq!(a["organizationUuid"], "o-1");
        assert!(a.get("displayName").is_none());
        assert_eq!(a["fullName"], "Me");
        assert_eq!(a["hasExtraUsageEnabled"], false);
        assert_eq!(a["billingType"], "stripe_subscription");
    }

    #[test]
    fn a_refresh_keeps_the_old_refresh_token_when_none_comes_back() {
        let mut oauth = Map::new();
        oauth.insert("refreshToken".into(), json!("old"));
        oauth.insert("subscriptionType".into(), json!("max"));
        let t: TokenResponse = serde_json::from_value(json!({
            "access_token": "new-access", "expires_in": 3600, "scope": "user:inference user:profile"
        }))
        .unwrap();
        apply_tokens(&mut oauth, &t);
        assert_eq!(oauth["refreshToken"], "old");
        assert_eq!(oauth["accessToken"], "new-access");
        assert_eq!(oauth["subscriptionType"], "max");
        assert_eq!(oauth["scopes"], json!(["user:inference", "user:profile"]));
    }

    #[test]
    fn a_failing_token_endpoint_reports_only_the_status() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/oauth/token")
            .with_status(503)
            .with_body("upstream down")
            .create();
        let mut oauth = Map::new();
        oauth.insert("refreshToken".into(), json!("r"));
        let err = refresh(&Api::local(&server.url()), &mut oauth).unwrap_err();
        assert!(err.to_string().contains("503"), "{err}");
        assert!(!err.to_string().contains("upstream down"), "{err}");
        assert_eq!(oauth["refreshToken"], "r");
    }

    #[test]
    fn every_organization_type_maps_onto_a_plan() {
        for (org, plan) in [
            ("claude_max", json!("max")),
            ("claude_pro", json!("pro")),
            ("claude_team", json!("team")),
            ("claude_enterprise", json!("enterprise")),
            ("api", Value::Null),
        ] {
            assert_eq!(subscription_type(Some(org)), plan, "{org}");
        }
    }

    fn grant(id: &str) -> Value {
        json!({"id": id, "resets_left": 1, "paused": false, "usable_now": true, "use_requires_limit": false})
    }

    fn known(id: &str, kind: &str) -> KnownGrant {
        KnownGrant {
            id: id.into(),
            reset: Reset {
                account: inferfolio::usage::account_digest("u"),
                kind: kind.into(),
                clears: Vec::new(),
                weekly: None,
                fable: None,
            },
        }
    }

    fn request_ids(answers: &[(usize, &str)]) -> Vec<String> {
        let mut server = mockito::Server::new();
        let api = Api::local(&server.url());
        let ids = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        for (status, body) in answers {
            server.reset();
            let seen = ids.clone();
            server
                .mock("POST", "/api/organizations/o/reset_rate_limits")
                .match_request(move |r| {
                    let sent: Value = serde_json::from_slice(r.body().unwrap()).unwrap();
                    let id = sent["request_id"].as_str().unwrap().to_owned();
                    let mut seen = seen.lock().unwrap();
                    if seen.last() != Some(&id) {
                        seen.push(id);
                    }
                    true
                })
                .with_status(*status)
                .with_body(*body)
                .create();
            let _ = spend(&api, "a", "o", &known("launch", "fable"));
        }
        ids.lock().unwrap().clone()
    }

    #[test]
    fn a_reset_with_no_answer_is_asked_again_under_the_same_request() {
        let reset = (200, r#"{"result":"reset"}"#);
        for unanswered in [
            (500, ""),
            (408, ""),
            (200, "not json"),
            (200, r#"{"result":"unavailable"}"#),
        ] {
            assert_eq!(request_ids(&[unanswered, reset]).len(), 1, "{unanswered:?}");
        }
        for answered in [
            reset,
            (200, r#"{"result":"cooldown"}"#),
            (429, ""),
            (403, ""),
        ] {
            assert_eq!(request_ids(&[answered, reset]).len(), 2, "{answered:?}");
        }
        for refused in [(429, ""), (401, ""), (403, "")] {
            assert_eq!(
                request_ids(&[(500, ""), refused, reset]).len(),
                1,
                "{refused:?} says nothing of the attempt before it"
            );
        }
    }

    #[test]
    fn only_a_reset_nobody_answered_for_is_taken_up_first() {
        for (status, body, pending) in [
            (500, "", true),
            (200, "not json", true),
            (200, r#"{"result":"unavailable"}"#, false),
            (200, r#"{"result":"reset"}"#, false),
            (409, "", false),
        ] {
            let mut server = mockito::Server::new();
            let api = Api::local(&server.url());
            server
                .mock("POST", "/api/organizations/o/reset_rate_limits")
                .with_status(status)
                .with_body(body)
                .create();
            let grant = known("launch", "fable");
            let _ = spend(&api, "a", "o", &grant);
            let expected = pending.then_some(grant);
            assert_eq!(unanswered(&api, "u", Some("fable")), expected, "{body}");
            assert_eq!(unanswered(&api, "u", None), expected, "{body}");
            assert_eq!(unanswered(&api, "u", Some("weekly")), None);
            assert_eq!(unanswered(&api, "someone-else", None), None);
        }
    }

    fn banked(grants: Vec<Value>) -> Value {
        json!({"eligible": true, "at_limit": false, "grants": grants, "next_grant_id": null})
    }

    #[test]
    fn only_a_grant_the_endpoint_would_accept_now_is_spent() {
        assert_eq!(usable_grant(&banked(vec![grant("g")]), None), Some("g"));
        assert_eq!(usable_grant(&json!({}), None), None);
        let mut ineligible = banked(vec![grant("g")]);
        ineligible["eligible"] = json!(false);
        assert_eq!(usable_grant(&ineligible, None), None);
        for (key, value) in [
            ("resets_left", json!(0)),
            ("paused", json!(true)),
            ("usable_now", json!(false)),
            ("use_requires_limit", json!(true)),
        ] {
            let mut g = grant("g");
            g[key] = value;
            assert_eq!(usable_grant(&banked(vec![g]), None), None, "{key}");
        }
        let mut at_limit = grant("g");
        at_limit["use_requires_limit"] = json!(true);
        let mut wall = banked(vec![at_limit]);
        wall["at_limit"] = json!(true);
        assert_eq!(usable_grant(&wall, None), Some("g"));
    }

    #[test]
    fn the_grant_the_endpoint_names_next_goes_first_while_it_is_usable() {
        let mut both = banked(vec![grant("a"), grant("b")]);
        both["next_grant_id"] = json!("b");
        assert_eq!(usable_grant(&both, None), Some("b"));
        both["next_grant_id"] = json!("retired");
        assert_eq!(usable_grant(&both, None), Some("a"));
    }

    #[test]
    fn a_grant_is_named_the_way_claude_code_names_it() {
        let kind = |g: Value| grant_kind(&g);
        assert_eq!(
            kind(json!({"type": "full", "gives_back_weekly": true})),
            "fable"
        );
        assert_eq!(kind(json!({"type": "weekly"})), "weekly");
        assert_eq!(kind(json!({"clears": ["five_hour"]})), "session");
        assert_eq!(kind(json!({"clears": ["seven_day"]})), "weekly");
        assert_eq!(
            kind(json!({"type": "lunar", "clears": ["five_hour", "seven_day"]})),
            "full"
        );
    }

    #[test]
    fn a_reset_asked_by_kind_takes_the_next_grant_only_while_it_is_of_that_kind() {
        let mut fable = grant("launch");
        fable["gives_back_weekly"] = json!(true);
        let mut weekly = grant("weekly-1");
        weekly["type"] = json!("weekly");
        let mut block = banked(vec![fable, weekly]);
        block["next_grant_id"] = json!("launch");
        assert_eq!(usable_grant(&block, None), Some("launch"));
        assert_eq!(usable_grant(&block, Some("fable")), Some("launch"));
        assert_eq!(usable_grant(&block, Some("weekly")), Some("weekly-1"));
        assert_eq!(usable_grant(&block, Some("session")), None);
    }

    #[test]
    fn a_grant_whose_limits_are_all_unused_is_never_spent() {
        let mut fable = grant("launch-2610-fable");
        fable["clears"] = json!(["seven_day_overage_included"]);
        fable["gives_back_weekly"] = json!(true);
        fable["percent_used"] = json!({"seven_day_overage_included": 0});
        let mut block = banked(vec![fable.clone(), grant("other")]);
        block["next_grant_id"] = json!("launch-2610-fable");
        assert_eq!(usable_grant(&block, None), Some("other"));
        assert_eq!(usable_grant(&banked(vec![fable.clone()]), None), None);
        assert!(
            accepted(&banked(vec![fable.clone()]), None)
                .into_iter()
                .any(nothing_to_clear)
        );
        for used in [
            json!({"seven_day_overage_included": 12}),
            json!({}),
            Value::Null,
        ] {
            fable["percent_used"] = used.clone();
            assert_eq!(
                usable_grant(&banked(vec![fable.clone()]), None),
                Some("launch-2610-fable"),
                "{used}"
            );
        }
    }

    #[test]
    fn an_expired_token_spends_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let claude = Claude::at(tmp.path(), Api::local(&crate::ops::testing::OFFLINE));
        let mut identity = crate::ops::testing::identity("u-work");
        identity.oauth_account.as_mut().unwrap()["organizationUuid"] = json!("o-work");
        let creds = crate::ops::testing::oauth("a-work", "r-work", -1000);
        let entry = Entry::new("claude", "work", creds, identity, 1);
        let err = claude.redeem_reset(&entry, None).unwrap_err();
        assert!(err.to_string().contains("expired"), "{err}");
    }

    #[test]
    fn the_authorize_url_carries_pkce() {
        let pkce = start_login(REDIRECT_URI, "s".into()).unwrap();
        let url = reqwest::Url::parse(&pkce.url).unwrap();
        let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["state"], pkce.state);
        assert_eq!(q["code_challenge"], crate::pkce::challenge(&pkce.verifier));
    }
}
