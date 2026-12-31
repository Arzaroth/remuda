//! Inference adapters for Remuda's built-in credential providers.
use anyhow::{Result, bail};
use remuda_core::{
    Provider,
    antigravity::Antigravity,
    apikey::ApiKey,
    claude::{CLI_USER_AGENT, Claude},
    codex::Codex,
    cursor::Cursor,
    grok::Grok,
    kimi::Kimi,
};
use remuda_proxy::{Format, Upstream};
use serde_json::{Value, json};

pub trait Inference: Provider {
    /// The formats the CLI's inference endpoint takes for `model`, best
    /// first. Empty when the proxy cannot spend this login.
    fn formats(&self, _model: &str) -> Vec<Format> {
        Vec::new()
    }
    /// Where a `format` request for `model` goes, spending `creds`.
    fn upstream(&self, _creds: &Value, _format: Format, _model: &str) -> Option<Upstream> {
        None
    }
    /// Brings a request body to what the endpoint accepts from a client
    /// sending `user_agent`, or says why it cannot.
    fn shape(&self, _format: Format, _body: &mut Value, _user_agent: Option<&str>) -> Result<()> {
        Ok(())
    }
    /// Configure prompt caching for a translated generation request.
    fn cache_prompt(&self, _body: &mut Value, _session_id: Option<&str>, _upstream: &mut Upstream) {
    }
}

impl Inference for Cursor {}

impl Inference for Antigravity {}

impl Inference for Claude {
    fn formats(&self, _model: &str) -> Vec<Format> {
        vec![Format::Messages]
    }

    fn upstream(&self, creds: &Value, format: Format, _model: &str) -> Option<Upstream> {
        remuda_proxy::claude::upstream(
            self.api_base(),
            self.access_token(creds)?,
            format,
            CLI_USER_AGENT,
        )
    }

    fn shape(&self, _format: Format, body: &mut Value, user_agent: Option<&str>) -> Result<()> {
        remuda_proxy::claude::shape(body, user_agent)
    }

    fn cache_prompt(&self, body: &mut Value, _session_id: Option<&str>, _upstream: &mut Upstream) {
        if let Some(system) = body.get_mut("system").and_then(Value::as_array_mut) {
            mark_last_cacheable(system.iter_mut());
        }
        if let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) {
            mark_last_cacheable(
                messages
                    .iter_mut()
                    .filter_map(|m| m["content"].as_array_mut())
                    .flatten(),
            );
        }
    }
}

fn mark_last_cacheable<'a>(mut blocks: impl DoubleEndedIterator<Item = &'a mut Value>) {
    let block = blocks.rfind(|block| match block["type"].as_str() {
        Some("text") => block["text"].as_str().is_some_and(|text| !text.is_empty()),
        Some("image" | "tool_use" | "tool_result") => true,
        _ => false,
    });
    if let Some(block) = block {
        block["cache_control"] = json!({"type": "ephemeral"});
    }
}

impl Inference for Codex {
    fn formats(&self, _model: &str) -> Vec<Format> {
        vec![Format::Responses]
    }

    fn upstream(&self, creds: &Value, format: Format, _model: &str) -> Option<Upstream> {
        if format != Format::Responses {
            return None;
        }
        let mut headers = vec![
            (
                "authorization",
                format!("Bearer {}", self.access_token(creds)?),
            ),
            ("originator", "codex_cli_rs".to_owned()),
            ("accept", "text/event-stream".to_owned()),
        ];
        if let Some(workspace) = Self::workspace_id(creds) {
            headers.push(("chatgpt-account-id", workspace.to_owned()));
        }
        Some(Upstream {
            url: format!("{}/responses", self.api_base()),
            headers,
        })
    }

    /// The ChatGPT backend takes only streamed, unstored responses, and
    /// refuses the API's sampling and storage fields. A client that did not
    /// ask for a stream gets the whole answer collected from it.
    fn shape(&self, _format: Format, body: &mut Value, _user_agent: Option<&str>) -> Result<()> {
        let Some(fields) = body.as_object_mut() else {
            bail!("the request body is not an object");
        };
        fields.insert("stream".to_owned(), json!(true));
        fields.insert("store".to_owned(), json!(false));
        fields.entry("instructions").or_insert_with(|| json!(""));
        for drop in [
            "previous_response_id",
            "max_output_tokens",
            "max_completion_tokens",
            "temperature",
            "top_p",
            "stream_options",
            "safety_identifier",
            "prompt_cache_retention",
        ] {
            fields.remove(drop);
        }
        Ok(())
    }

    fn cache_prompt(&self, body: &mut Value, session_id: Option<&str>, upstream: &mut Upstream) {
        let Some(id) = session_id else { return };
        upstream.headers.push(("session-id", id.to_owned()));
        if let Some(text) = body["instructions"].as_str().filter(|s| !s.is_empty()) {
            let developer = json!({
                "type": "message", "role": "developer",
                "content": [{"type": "input_text", "text": text}]
            });
            if let Some(input) = body["input"].as_array_mut() {
                input.insert(0, developer);
                body["instructions"] = json!("");
            }
        }
    }
}

impl Inference for Kimi {
    fn formats(&self, _model: &str) -> Vec<Format> {
        vec![Format::Chat, Format::Responses, Format::Messages]
    }

    fn upstream(&self, creds: &Value, format: Format, _model: &str) -> Option<Upstream> {
        let path = match format {
            Format::Chat => "chat/completions",
            Format::Responses => "responses",
            Format::Messages => "messages",
        };
        let mut headers = vec![(
            "authorization",
            format!("Bearer {}", self.access_token(creds)?),
        )];
        headers.extend(self.headers());
        Some(Upstream {
            url: format!("{}/{path}", self.api_base()),
            headers,
        })
    }
}

/// The chat proxy refuses a client older than its floor with a 426; this is
/// the grok CLI release its headers are copied from.
const CLI_VERSION: &str = "1.0.46";

impl Inference for Grok {
    fn formats(&self, _model: &str) -> Vec<Format> {
        vec![Format::Responses]
    }

    fn upstream(&self, creds: &Value, format: Format, _model: &str) -> Option<Upstream> {
        if format != Format::Responses {
            return None;
        }
        Some(Upstream {
            url: format!("{}/responses", self.api_base()),
            headers: vec![
                (
                    "authorization",
                    format!("Bearer {}", self.access_token(creds)?),
                ),
                ("x-xai-token-auth", "xai-grok-cli".to_owned()),
                ("x-grok-client-version", CLI_VERSION.to_owned()),
                ("x-grok-client-identifier", "grok-shell".to_owned()),
                ("x-authenticateresponse", "authenticate-response".to_owned()),
                ("user-agent", format!("xai-grok-workspace/{CLI_VERSION}")),
            ],
        })
    }
}

/// Z.ai's coding plan, whose quota only these paths draw on.
fn glm_routes(_model: &str) -> &'static [(Format, &'static str)] {
    &[
        (Format::Messages, "/anthropic/v1/messages"),
        (Format::Chat, "/coding/paas/v4/chat/completions"),
    ]
}

/// opencode Go serves each model family in its own maker's format; Gemini's
/// is Google's, which the proxy does not speak.
fn opencode_routes(model: &str) -> &'static [(Format, &'static str)] {
    if model.starts_with("gemini-") {
        &[]
    } else if model.starts_with("claude-") {
        &[(Format::Messages, "/anthropic/v1/messages")]
    } else if model.starts_with("gpt-") || model.starts_with("grok-") {
        &[(Format::Responses, "/openai/v1/responses")]
    } else {
        &[(Format::Chat, "/openai/v1/chat/completions")]
    }
}

fn routes(id: &str, model: &str) -> &'static [(Format, &'static str)] {
    match id {
        "glm" => glm_routes(model),
        "opencode" => opencode_routes(model),
        _ => &[],
    }
}

impl Inference for ApiKey {
    fn formats(&self, model: &str) -> Vec<Format> {
        routes(self.id(), model).iter().map(|(f, _)| *f).collect()
    }

    fn upstream(&self, creds: &Value, format: Format, model: &str) -> Option<Upstream> {
        let key = self.access_token(creds)?.trim();
        let (_, path) = routes(self.id(), model)
            .iter()
            .find(|(f, _)| *f == format)?;
        let mut headers = vec![("authorization", format!("Bearer {key}"))];
        if format == Format::Messages {
            headers.push(("x-api-key", key.to_owned()));
        }
        Some(Upstream {
            url: format!("{}{path}", self.api_base()),
            headers,
        })
    }
}

#[test]
fn cache_marks_skip_thinking_empty_text_and_nested_content() {
    for candidate in [
        json!({"type":"text","text":"prefix"}),
        json!({"type":"image","source":{}}),
        json!({"type":"tool_use","id":"call"}),
        json!({"type":"tool_result","content":[{"type":"text","text":"result"}]}),
    ] {
        let mut blocks = [
            json!({"type":"text","text":"earlier"}),
            candidate.clone(),
            json!({"type":"thinking","thinking":"private"}),
            json!({"type":"text","text":""}),
        ];
        let mut expected = blocks.clone();
        expected[1]["cache_control"] = json!({"type":"ephemeral"});
        mark_last_cacheable(blocks.iter_mut());
        assert_eq!(blocks, expected);
    }
}
