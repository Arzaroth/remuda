use anyhow::Result;
use serde_json::Value;

/// A wire format the proxy sends upstream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// OpenAI's `/v1/chat/completions`.
    Chat,
    /// OpenAI's `/v1/responses`.
    Responses,
    /// Anthropic's `/v1/messages`.
    Messages,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClientFormat {
    Gemini,
    Chat,
    Responses,
    Messages,
}

impl From<Format> for ClientFormat {
    fn from(format: Format) -> Self {
        match format {
            Format::Chat => Self::Chat,
            Format::Responses => Self::Responses,
            Format::Messages => Self::Messages,
        }
    }
}

impl ClientFormat {
    pub fn target(self, formats: &[Format]) -> Option<Format> {
        formats
            .iter()
            .find(|&&f| Self::from(f) == self)
            .or_else(|| formats.first())
            .copied()
    }
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Format::Chat => "OpenAI chat completions",
            Format::Responses => "OpenAI responses",
            Format::Messages => "Anthropic messages",
        }
    }
}

/// Where the proxy sends a request that spends a login, and with what.
pub struct Upstream {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
}

/// Read-only access to one inference provider. A login can be an opaque
/// handle into the host. The engine cannot switch or refresh it.
pub trait Provider {
    type Login;
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn live(&self) -> Result<Option<Self::Login>>;
    /// Unix milliseconds, if the login expires.
    fn expires_at(&self, _login: &Self::Login) -> Option<i64> {
        None
    }
    fn signed_out_message(&self) -> String {
        format!("{} is signed out", self.name())
    }
    fn expired_message(&self) -> String {
        format!("the active {} login has expired", self.name())
    }
    /// In preference order. An empty list means the model is unsupported.
    fn formats(&self, model: &str) -> Vec<Format>;
    fn upstream(&self, login: &Self::Login, format: Format, model: &str) -> Option<Upstream>;
    fn shape(&self, _format: Format, _body: &mut Value, _user_agent: Option<&str>) -> Result<()> {
        Ok(())
    }
    /// Configure prompt caching for a translated generation request.
    fn cache_prompt(&self, _body: &mut Value, _session_id: Option<&str>, _upstream: &mut Upstream) {
    }
}
