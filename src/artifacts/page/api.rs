use std::collections::BTreeSet;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use reqwest::blocking::{RequestBuilder, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{segment, slug};

pub(super) struct Client<'a> {
    base: &'a str,
    token: &'a str,
    account: &'a str,
    http: reqwest::blocking::Client,
}

#[derive(Deserialize)]
struct Listing {
    artifacts: Vec<Value>,
    next_page_token: Option<String>,
}

pub(super) struct Page {
    pub id: String,
    pub url: String,
    pub title: String,
    description: Option<String>,
    pub owned: bool,
    pub version: String,
    public: bool,
    audience: String,
    role: String,
    external: bool,
    asset: Option<String>,
    owner: String,
}

impl Page {
    pub fn keys(&self) -> Vec<String> {
        if self.owned {
            vec![self.id.clone(), slug(&self.url).unwrap().to_owned()]
        } else {
            vec![]
        }
    }

    pub fn writable(&self) -> bool {
        self.owned || self.role == "writer"
    }

    pub fn metadata(&self) -> Value {
        json!({"url":self.url, "artifact_id":self.id, "title":self.title, "version":self.version,
            "owned":self.owned, "public":self.public,"audience":self.audience, "role":self.role})
    }
}

fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .filter(|s| !s.is_empty())
        .with_context(|| format!("missing artifact field {k}"))
}

fn send(req: RequestBuilder) -> Result<Response> {
    let res = req
        .send()
        .map_err(|_| anyhow::anyhow!("artifact request interrupted"))?;
    let status = res.status();
    if status.as_u16() == 409 {
        bail!("artifact conflict. Read the latest version and merge your edits");
    }
    ensure!(
        status.is_success(),
        "artifact request failed (HTTP {})",
        status.as_u16()
    );
    Ok(res)
}

fn data<T: serde::de::DeserializeOwned>(req: RequestBuilder) -> Result<T> {
    send(req)?
        .json()
        .map_err(|_| anyhow::anyhow!("invalid artifact response"))
}

impl<'a> Client<'a> {
    pub fn new(base: &'a str, token: &'a str, account: &'a str) -> Result<Self> {
        let http = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(60))
            .user_agent(concat!("remuda/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            base,
            token,
            account,
            http,
        })
    }

    fn request(&self, method: reqwest::Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}/api/frame/{path}", self.base))
            .bearer_auth(self.token)
            .header("anthropic-beta", "oauth-2025-04-20")
            .header("X-Frame-CP", "go")
            .header("X-Frame-Surface", "code")
            .header("X-Frame-Platform", "cli")
            .header(
                "Accept",
                "application/json, application/vnd.ant.frame-refusal+json",
            )
    }

    fn listing(&self, scope: &str, limit: u8, cursor: Option<&str>) -> Result<Listing> {
        let mut req = self.request(reqwest::Method::GET, "artifacts").query(&[
            ("rel", scope),
            ("kind", "page"),
            ("sort", "last_viewed"),
            ("limit", &limit.to_string()),
        ]);
        if let Some(cursor) = cursor {
            req = req.query(&[("page_token", cursor)]);
        }
        data(req.header("Cache-Control", "no-cache"))
    }

    pub fn list(
        &self,
        scope: &str,
        limit: u8,
        cursor: Option<&str>,
    ) -> Result<(Value, Vec<String>)> {
        let listing = self.listing(scope, limit, cursor)?;
        let mut rows = Vec::new();
        let mut keys = Vec::new();
        for row in listing.artifacts {
            if row["kind"] != "page" || (scope != "all" && row["rel"] != scope) {
                continue;
            }
            let id = field(&row, "id")?;
            ensure!(uuid(id), "invalid page identifier");
            let key = slug(field(&row, "open_url")?)?;
            if scope == "mine" {
                keys.extend([key.to_owned(), id.to_owned()]);
            }
            rows.push(
                json!({"url":format!("https://claude.ai/artifact/{key}"),"artifact_id":id,
                "title":row["title"],"updatedAt":row["updated_at"],"rel":row["rel"]}),
            );
        }
        Ok((
            json!({"artifacts":rows,"next_page_token":listing.next_page_token}),
            keys,
        ))
    }

    fn lookup(&self, target: &str) -> Result<Value> {
        let mut cursor = None;
        let mut seen = BTreeSet::new();
        loop {
            let listing = self.listing("all", 100, cursor.as_deref())?;
            for row in listing.artifacts {
                if row["kind"] != "page" {
                    continue;
                }
                let key = row["open_url"].as_str().and_then(|u| slug(u).ok());
                if row["id"] != target && key != Some(target) {
                    continue;
                }
                ensure!(
                    row["plain_page"] == true,
                    "this artifact requires its native editor"
                );
                return Ok(row);
            }
            let Some(next) = listing.next_page_token.filter(|s| !s.is_empty()) else {
                bail!("page not found for this login. Use --account to select another login")
            };
            ensure!(seen.insert(next.clone()), "repeated artifact page token");
            cursor = Some(next);
        }
    }

    pub fn resolve(&self, target: &str) -> Result<Page> {
        let row = self.lookup(target)?;
        let page = self.read(field(&row, "id")?)?;
        ensure!(
            slug(field(&row, "open_url")?)? == slug(&page.url)?
                && page.owned == (row["rel"] == "mine"),
            "page identity or owner changed"
        );
        Ok(page)
    }

    pub fn description(&self, page: &Page) -> Result<Option<String>> {
        if let Some(desc) = &page.description {
            return Ok(Some(desc.clone()));
        }
        let row = self.lookup(&page.id)?;
        ensure!(
            row["id"] == page.id && slug(field(&row, "open_url")?)? == slug(&page.url)?,
            "page identity changed"
        );
        Ok(row["description"].as_str().map(str::to_owned))
    }

    fn read(&self, id: &str) -> Result<Page> {
        ensure!(uuid(id), "invalid page identifier");
        let access: Value = data(self.request(reqwest::Method::GET, &format!("read/{id}")))?;
        let owned = access["owned"].as_bool().context("missing ownership")?;
        let owner = field(&access, "owner_account_id")?;
        ensure!(
            !owned || owner == self.account,
            "selected login does not own this page"
        );
        let state: Value =
            data(self.request(reqwest::Method::GET, &format!("{id}?via=model_read")))?;
        let version = field(&state, "ver")?;
        ensure!(
            segment(version)
                && state["files"]
                    .as_array()
                    .is_some_and(|files| files.iter().any(|f| f["path"] == "index.html")),
            "invalid version or missing index.html"
        );
        let link = format!("https://claude.ai{}", field(&state, "viewerPath")?);
        let url = format!("https://claude.ai/artifact/{}", slug(&link)?);
        let perm = &state["perm"];
        Ok(Page {
            id: id.into(),
            url,
            version: version.into(),
            owned,
            owner: owner.into(),
            public: access["public"].as_bool().context("missing visibility")?,
            title: field(&state, "title")?.into(),
            description: state["description"].as_str().map(str::to_owned),
            role: field(perm, "role")?.into(),
            audience: field(perm, "level")?.into(),
            external: state["mode"] == "external",
            asset: state["assetToken"].as_str().map(str::to_owned),
        })
    }

    pub fn source(&self, page: &Page) -> Result<Vec<u8>> {
        ensure!(
            !page.external || page.writable(),
            "external viewers cannot download source"
        );
        let asset = page.asset.as_deref().context("source unavailable")?;
        let host = format!("https://{}.frame.claudeusercontent.com", page.id);
        #[cfg(any(test, debug_assertions))]
        let host = if self.base.starts_with("http://127.0.0.1:") {
            self.base.to_string()
        } else {
            host
        };
        let req = self
            .http
            .get(format!("{host}/_f/{}/_src/index.html", page.version))
            .query(&[("__frame_t", asset)]);
        send(req)?
            .bytes()
            .map(|b| b.to_vec())
            .map_err(|_| anyhow::anyhow!("source download interrupted"))
    }

    pub fn deploy(&self, body: &Value, prior: Option<&Page>, content: &[u8]) -> Result<Page> {
        let req = self
            .request(reqwest::Method::POST, "deploy/direct")
            .query(&[("attempt_id", crate::pkce::uuid()?)]);
        let result: Value = data(req.json(body))?;
        let id = field(&result, "slug")?;
        ensure!(
            prior.is_none_or(|p| p.id == id),
            "unexpected publish target"
        );
        ensure!(uuid(id), "invalid page identifier");
        let verified = self.verify(id, &result["version"], prior, content);
        if prior.is_none() {
            return verified.with_context(|| format!(
                "Frame returned a page ID. Check it with the same account before creating another page: remuda artifact read https://claude.ai/artifact/{id}"
            ));
        }
        verified
    }

    fn verify(
        &self,
        id: &str,
        version: &Value,
        prior: Option<&Page>,
        content: &[u8],
    ) -> Result<Page> {
        let page = self.read(id)?;
        let matches = match prior {
            Some(p) => {
                page.url == p.url
                    && page.owner == p.owner
                    && page.owned == p.owned
                    && page.public == p.public
                    && page.audience == p.audience
                    && page.role == p.role
            }
            None => page.owned,
        };
        ensure!(
            matches && page.version == *version && self.source(&page)? == content,
            "published version, permissions or source changed"
        );
        Ok(page)
    }

    pub fn delete(&self, page: &Page) -> Result<()> {
        send(self.request(reqwest::Method::DELETE, &page.id))?;
        Ok(())
    }
}
