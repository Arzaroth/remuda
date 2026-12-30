use crate::{Access, Refusal, forward, http::Head, provider::ClientFormat};
use serde_json::Value;
use std::io::Write;

pub enum Decline {
    Quota,
    Unavailable,
}

pub trait Mesh: Send + Sync {
    fn capabilities(&self, key: &Access) -> Option<Value>;
    fn allowed(&self, key: &Access) -> bool;
    fn decline(&self, key: &Access, model: &str, quota: bool) -> Option<Decline>;
    fn models(&self, local: &mut Vec<(String, String)>);
    fn dispatch(&self, request: Request<'_>, out: &mut dyn Write) -> Option<Result<(), Refusal>>;
}

pub struct Request<'a> {
    pub body: &'a Value,
    pub path: &'static str,
    head: &'a Head,
}

impl<'a> Request<'a> {
    pub(crate) fn new(call: &'a forward::Call<'_>) -> Self {
        let path = match call.format {
            ClientFormat::Chat => "/v1/chat/completions",
            ClientFormat::Responses => "/v1/responses",
            ClientFormat::Messages if call.count_tokens => "/v1/messages/count_tokens",
            ClientFormat::Messages => "/v1/messages",
            ClientFormat::Gemini if call.count_tokens => "/gemini/count",
            ClientFormat::Gemini if call.json_stream => "/gemini/json",
            ClientFormat::Gemini => "/gemini/content",
        };
        Self {
            body: &call.body,
            path,
            head: call.head,
        }
    }
    pub fn headers(&self) -> impl Iterator<Item = (&'static str, &str)> {
        forward::PASSED
            .iter()
            .copied()
            .chain(["anthropic-beta", "user-agent"])
            .filter_map(|k| self.head.header(k).map(|v| (k, v)))
    }
}
