use std::collections::{HashMap, HashSet, VecDeque};

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

use super::emit::{CLAUDE_SIGNATURE, SIGNATURE};
use super::{Conversation, Effort, Image, Part, Role, Tool, ToolChoice, Turn, text_of};
use crate::provider::ClientFormat as Format;

pub fn parse(format: Format, body: &Value) -> Result<Conversation> {
    let request = body;
    let Some(body) = body.as_object() else {
        bail!("the request body is not an object");
    };
    let mut c = Conversation {
        model: str_of(body, "model").unwrap_or_default().to_owned(),
        stream: body.get("stream").and_then(Value::as_bool).unwrap_or(false),
        temperature: body.get("temperature").and_then(Value::as_f64),
        top_p: body.get("top_p").and_then(Value::as_f64),
        parallel_tools: body.get("parallel_tool_calls").and_then(Value::as_bool),
        ..Conversation::default()
    };
    match format {
        Format::Gemini => gemini(request, &mut c)?,
        Format::Chat => chat(body, &mut c)?,
        Format::Responses => responses(body, &mut c)?,
        Format::Messages => messages(body, &mut c)?,
    }
    Ok(c)
}

fn str_of<'a>(o: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    o.get(key).and_then(Value::as_str)
}

fn stops(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// Appends to the last turn when it has the same role, as the Anthropic
/// format requires and the OpenAI ones allow.
fn push(c: &mut Conversation, role: Role, parts: Vec<Part>) {
    if parts.is_empty() {
        return;
    }
    match c.turns.last_mut() {
        Some(last) if last.role == role => last.parts.extend(parts),
        _ => c.turns.push(Turn { role, parts }),
    }
}

fn image_url(url: &str) -> Image {
    if let Some(rest) = url.strip_prefix("data:")
        && let Some((media_type, data)) = rest.split_once(";base64,")
    {
        return Image::Base64 {
            media_type: media_type.to_owned(),
            data: data.to_owned(),
        };
    }
    Image::Url(url.to_owned())
}

/// Text and images in any of the formats' content shapes.
fn content(v: Option<&Value>) -> Vec<Part> {
    match v {
        Some(Value::String(s)) if !s.is_empty() => vec![Part::Text(s.clone())],
        Some(Value::Array(items)) => items.iter().filter_map(content_part).collect(),
        _ => Vec::new(),
    }
}

fn content_part(item: &Value) -> Option<Part> {
    let kind = item.get("type").and_then(Value::as_str).unwrap_or("text");
    match kind {
        "text" | "input_text" | "output_text" => Some(Part::Text(
            item.get("text").and_then(Value::as_str)?.to_owned(),
        )),
        "image_url" => {
            let url = item
                .pointer("/image_url/url")
                .or_else(|| item.get("image_url"))
                .and_then(Value::as_str)?;
            Some(Part::Image(image_url(url)))
        }
        "input_image" => Some(Part::Image(image_url(
            item.get("image_url").and_then(Value::as_str)?,
        ))),
        "image" => {
            let source = item.get("source")?;
            match source.get("type").and_then(Value::as_str) {
                Some("base64") => Some(Part::Image(Image::Base64 {
                    media_type: source.get("media_type")?.as_str()?.to_owned(),
                    data: source.get("data")?.as_str()?.to_owned(),
                })),
                Some("url") => Some(Part::Image(Image::Url(
                    source.get("url")?.as_str()?.to_owned(),
                ))),
                _ => None,
            }
        }
        _ => None,
    }
}

fn tool_result_content(v: Option<&Value>) -> Vec<Part> {
    match v {
        Some(Value::String(s)) => vec![Part::Text(s.clone())],
        Some(Value::Array(_)) => content(v),
        Some(Value::Null) | None => Vec::new(),
        Some(other) => vec![Part::Text(other.to_string())],
    }
}

fn openai_tools(c: &mut Conversation, tools: Option<&Value>, nested: bool) {
    for t in tools.and_then(Value::as_array).into_iter().flatten() {
        if t.get("type").and_then(Value::as_str).unwrap_or("function") != "function" {
            continue;
        }
        let f = if nested { t.get("function") } else { Some(t) };
        let Some(f) = f else { continue };
        let Some(name) = f.get("name").and_then(Value::as_str) else {
            continue;
        };
        c.tools.push(Tool {
            name: name.to_owned(),
            description: f
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_owned),
            schema: f
                .get("parameters")
                .cloned()
                .unwrap_or_else(|| serde_json::json!({"type": "object", "properties": {}})),
        });
    }
}

fn openai_tool_choice(v: Option<&Value>) -> Option<ToolChoice> {
    match v? {
        Value::String(s) => match s.as_str() {
            "auto" => Some(ToolChoice::Auto),
            "none" => Some(ToolChoice::None),
            "required" => Some(ToolChoice::Required),
            _ => None,
        },
        Value::Object(o) => o
            .get("name")
            .or_else(|| o.get("function").and_then(|f| f.get("name")))
            .and_then(Value::as_str)
            .map(|n| ToolChoice::Named(n.to_owned())),
        _ => None,
    }
}

fn chat(body: &Map<String, Value>, c: &mut Conversation) -> Result<()> {
    c.max_tokens = body
        .get("max_completion_tokens")
        .or_else(|| body.get("max_tokens"))
        .and_then(Value::as_u64);
    c.stop = stops(body.get("stop"));
    c.reasoning = str_of(body, "reasoning_effort").and_then(Effort::named);
    c.stream_usage = body
        .get("stream_options")
        .and_then(|o| o.get("include_usage"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    openai_tools(c, body.get("tools"), true);
    c.tool_choice = openai_tool_choice(body.get("tool_choice"));
    let Some(messages) = body.get("messages").and_then(Value::as_array) else {
        bail!("messages is required");
    };
    for m in messages {
        let role = m.get("role").and_then(Value::as_str).unwrap_or("user");
        match role {
            "system" | "developer" => {
                let text = text_of(&content(m.get("content")));
                if !text.is_empty() {
                    c.system.push(text);
                }
            }
            "user" => push(c, Role::User, content(m.get("content"))),
            "assistant" => {
                let mut parts = Vec::new();
                if let Some(r) = m.get("reasoning_content").and_then(Value::as_str)
                    && !r.is_empty()
                {
                    parts.push(Part::Thinking {
                        text: r.to_owned(),
                        signature: None,
                    });
                }
                parts.extend(content(m.get("content")));
                for call in m
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let f = call.get("function");
                    parts.push(Part::ToolCall {
                        id: call
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        name: f
                            .and_then(|f| f.get("name"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        arguments: f
                            .and_then(|f| f.get("arguments"))
                            .and_then(Value::as_str)
                            .unwrap_or("{}")
                            .to_owned(),
                    });
                }
                push(c, Role::Assistant, parts);
            }
            "tool" | "function" => {
                let id = m
                    .get("tool_call_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                push(
                    c,
                    Role::User,
                    vec![Part::ToolResult {
                        id,
                        content: tool_result_content(m.get("content")),
                        is_error: false,
                    }],
                );
            }
            _ => {}
        }
    }
    Ok(())
}

fn responses(body: &Map<String, Value>, c: &mut Conversation) -> Result<()> {
    c.max_tokens = body.get("max_output_tokens").and_then(Value::as_u64);
    c.reasoning = body
        .get("reasoning")
        .and_then(|r| r.get("effort"))
        .and_then(Value::as_str)
        .and_then(Effort::named);
    if let Some(i) = str_of(body, "instructions")
        && !i.is_empty()
    {
        c.system.push(i.to_owned());
    }
    openai_tools(c, body.get("tools"), false);
    c.tool_choice = openai_tool_choice(body.get("tool_choice"));
    let items: Vec<Value> = match body.get("input") {
        Some(Value::String(s)) => vec![serde_json::json!({"role": "user", "content": s})],
        Some(Value::Array(a)) => a.clone(),
        _ => bail!("input is required"),
    };
    for item in &items {
        let kind = item
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("message");
        match kind {
            "message" => {
                let role = item.get("role").and_then(Value::as_str).unwrap_or("user");
                let parts = content(item.get("content"));
                match role {
                    "system" | "developer" => {
                        let text = text_of(&parts);
                        if !text.is_empty() {
                            c.system.push(text);
                        }
                    }
                    "assistant" => push(c, Role::Assistant, parts),
                    _ => push(c, Role::User, parts),
                }
            }
            "function_call" => push(
                c,
                Role::Assistant,
                vec![Part::ToolCall {
                    id: item
                        .get("call_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    name: item
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    arguments: item
                        .get("arguments")
                        .and_then(Value::as_str)
                        .unwrap_or("{}")
                        .to_owned(),
                }],
            ),
            "function_call_output" => {
                let output = match item.get("output") {
                    Some(Value::String(s)) => vec![Part::Text(s.clone())],
                    other => tool_result_content(other),
                };
                push(
                    c,
                    Role::User,
                    vec![Part::ToolResult {
                        id: item
                            .get("call_id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        content: output,
                        is_error: false,
                    }],
                );
            }
            "reasoning" => {
                let text = item
                    .get("summary")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n");
                push(
                    c,
                    Role::Assistant,
                    vec![Part::Thinking {
                        text,
                        signature: item
                            .get("encrypted_content")
                            .and_then(Value::as_str)
                            .map(|e| {
                                if e.starts_with(CLAUDE_SIGNATURE) {
                                    e.to_owned()
                                } else {
                                    format!("{SIGNATURE}{e}")
                                }
                            }),
                    }],
                );
            }
            _ => {}
        }
    }
    Ok(())
}

fn claude_code_session(body: &Map<String, Value>) -> Option<String> {
    let user = body.get("metadata")?.get("user_id")?.as_str()?;
    let metadata: Value = serde_json::from_str(user).ok()?;
    let id = metadata.get("session_id")?.as_str()?;
    let valid = id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        });
    valid.then(|| id.to_owned())
}

fn messages(body: &Map<String, Value>, c: &mut Conversation) -> Result<()> {
    c.session_id = claude_code_session(body);
    c.max_tokens = body.get("max_tokens").and_then(Value::as_u64);
    c.stop = stops(body.get("stop_sequences"));
    match body.get("system") {
        Some(Value::String(s)) if !s.is_empty() => c.system.push(s.clone()),
        Some(Value::Array(blocks)) => c.system.extend(
            blocks
                .iter()
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .filter(|t| !t.is_empty())
                .map(str::to_owned),
        ),
        _ => {}
    }
    let thinking = body.get("thinking");
    match thinking.and_then(|t| t.get("type")).and_then(Value::as_str) {
        Some("enabled") => {
            c.reasoning = Some(
                thinking
                    .and_then(|t| t.get("budget_tokens"))
                    .and_then(Value::as_u64)
                    .map_or(Effort::Medium, Effort::from_budget),
            )
        }
        Some("adaptive") => {
            c.reasoning = Some(
                body.get("output_config")
                    .and_then(|o| o.get("effort"))
                    .and_then(Value::as_str)
                    .and_then(Effort::named)
                    .unwrap_or(Effort::Medium),
            )
        }
        _ => {}
    }
    for t in body
        .get("tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(name) = t.get("name").and_then(Value::as_str) else {
            continue;
        };
        if t.get("input_schema").is_none() {
            continue;
        }
        c.tools.push(Tool {
            name: name.to_owned(),
            description: t
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_owned),
            schema: t["input_schema"].clone(),
        });
    }
    c.tool_choice =
        body.get("tool_choice")
            .and_then(|tc| match tc.get("type").and_then(Value::as_str)? {
                "auto" => Some(ToolChoice::Auto),
                "any" => Some(ToolChoice::Required),
                "none" => Some(ToolChoice::None),
                "tool" => Some(ToolChoice::Named(tc.get("name")?.as_str()?.to_owned())),
                _ => None,
            });
    let serial = body
        .get("tool_choice")
        .and_then(|tc| tc.get("disable_parallel_tool_use"))
        .and_then(Value::as_bool);
    if serial == Some(true) {
        c.parallel_tools = Some(false);
    }
    let Some(messages) = body.get("messages").and_then(Value::as_array) else {
        bail!("messages is required");
    };
    for m in messages {
        let role = match m.get("role").and_then(Value::as_str) {
            Some("assistant") => Role::Assistant,
            _ => Role::User,
        };
        let parts = match m.get("content") {
            Some(Value::String(s)) => vec![Part::Text(s.clone())],
            Some(Value::Array(blocks)) => blocks.iter().filter_map(message_block).collect(),
            _ => Vec::new(),
        };
        push(c, role, parts);
    }
    Ok(())
}

fn message_block(b: &Value) -> Option<Part> {
    match b.get("type").and_then(Value::as_str)? {
        "tool_use" => Some(Part::ToolCall {
            id: b.get("id")?.as_str()?.to_owned(),
            name: b.get("name")?.as_str()?.to_owned(),
            arguments: b
                .get("input")
                .map(Value::to_string)
                .unwrap_or_else(|| "{}".to_owned()),
        }),
        "tool_result" => Some(Part::ToolResult {
            id: b.get("tool_use_id")?.as_str()?.to_owned(),
            content: tool_result_content(b.get("content")),
            is_error: b.get("is_error").and_then(Value::as_bool).unwrap_or(false),
        }),
        "thinking" => Some(Part::Thinking {
            text: b
                .get("thinking")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            signature: b
                .get("signature")
                .and_then(Value::as_str)
                .map(str::to_owned),
        }),
        "redacted_thinking" => None,
        _ => content_part(b),
    }
}

fn field<'a>(v: &'a Value, camel: &str, snake: &str) -> &'a Value {
    v.get(camel).unwrap_or(&v[snake])
}

#[derive(Default)]
struct PendingCalls<'a> {
    calls: Vec<Option<String>>,
    by_name: HashMap<&'a str, VecDeque<usize>>,
    by_id: HashMap<(&'a str, &'a str), VecDeque<usize>>,
}

impl<'a> PendingCalls<'a> {
    fn push(&mut self, name: &'a str, explicit_id: Option<&'a str>, id: &str) {
        let index = self.calls.len();
        self.calls.push(Some(id.to_owned()));
        self.by_name.entry(name).or_default().push_back(index);
        if let Some(key) = explicit_id {
            self.by_id.entry((name, key)).or_default().push_back(index);
        }
    }

    fn take(&mut self, name: &'a str, id: Option<&'a str>) -> Option<String> {
        let queue = match id {
            Some(id) => self.by_id.get_mut(&(name, id))?,
            None => self.by_name.get_mut(name)?,
        };
        while let Some(index) = queue.pop_front() {
            if let Some(id) = self.calls[index].take() {
                return Some(id);
            }
        }
        None
    }
}

fn gemini(body: &Value, c: &mut Conversation) -> Result<()> {
    let config = field(body, "generationConfig", "generation_config");
    let mime = field(config, "responseMimeType", "response_mime_type");
    if (!mime.is_null() && mime != "text/plain")
        || !field(config, "responseSchema", "response_schema").is_null()
        || !field(config, "responseJsonSchema", "response_json_schema").is_null()
    {
        bail!("Gemini output schemas and non-text response formats are unsupported");
    }
    for settings in [&body["generationConfig"], &body["generation_config"]] {
        for count in [&settings["candidateCount"], &settings["candidate_count"]] {
            if !count.is_null() && count.as_u64() != Some(1) {
                bail!("only one candidate is supported");
            }
        }
    }
    c.temperature = config["temperature"].as_f64();
    c.top_p = field(config, "topP", "top_p").as_f64();
    c.parallel_tools = None;
    c.max_tokens = field(config, "maxOutputTokens", "max_output_tokens").as_u64();
    c.stop = stops(Some(field(config, "stopSequences", "stop_sequences")));
    let thinking = field(config, "thinkingConfig", "thinking_config");
    c.include_thoughts = field(thinking, "includeThoughts", "include_thoughts") == true;
    c.reasoning = field(thinking, "thinkingLevel", "thinking_level")
        .as_str()
        .and_then(|v| Effort::named(&v.to_ascii_lowercase()))
        .or_else(|| {
            field(thinking, "thinkingBudget", "thinking_budget")
                .as_u64()
                .filter(|&n| n > 0)
                .map(Effort::from_budget)
        });
    let system = field(body, "systemInstruction", "system_instruction");
    if !system.is_null() {
        for p in system["parts"].as_array().context("missing system parts")? {
            c.system.push(
                p["text"]
                    .as_str()
                    .context("system instructions must be text")?
                    .to_owned(),
            );
        }
    }
    let mut pending = PendingCalls::default();
    let contents = body["contents"].as_array().context("missing contents")?;
    let explicit_ids: HashSet<_> = contents
        .iter()
        .filter_map(|turn| turn["parts"].as_array())
        .flatten()
        .filter_map(|p| field(p, "functionCall", "function_call")["id"].as_str())
        .collect();
    for (turn, content) in contents.iter().enumerate() {
        let role = match content["role"].as_str().unwrap_or("user") {
            "user" | "function" => Role::User,
            "model" => Role::Assistant,
            _ => bail!("invalid content role"),
        };
        let mut parts = Vec::new();
        for (i, p) in content["parts"]
            .as_array()
            .context("missing content parts")?
            .iter()
            .enumerate()
        {
            let inline = field(p, "inlineData", "inline_data");
            let call = field(p, "functionCall", "function_call");
            let result = field(p, "functionResponse", "function_response");
            if let Some(text) = p["text"].as_str() {
                if p["thought"] != true {
                    parts.push(Part::Text(text.to_owned()));
                }
            } else if !inline.is_null() {
                let mime = field(inline, "mimeType", "mime_type")
                    .as_str()
                    .filter(|s| s.starts_with("image/"))
                    .context("only inline images are supported")?;
                parts.push(Part::Image(Image::Base64 {
                    media_type: mime.to_owned(),
                    data: inline["data"]
                        .as_str()
                        .context("missing image data")?
                        .to_owned(),
                }));
            } else if role == Role::Assistant && !call.is_null() {
                let name = call["name"].as_str().context("missing function name")?;
                let explicit_id = call["id"].as_str().filter(|v| !v.is_empty());
                let id = explicit_id.map(str::to_owned).unwrap_or_else(|| {
                    let mut id = format!("call_{turn}_{i}");
                    while explicit_ids.contains(id.as_str()) {
                        id.push('_');
                    }
                    id
                });
                let args = call
                    .get("args")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({}));
                if !args.is_object() {
                    bail!("function args must be an object");
                }
                pending.push(name, explicit_id, &id);
                parts.push(Part::ToolCall {
                    id,
                    name: name.to_owned(),
                    arguments: args.to_string(),
                });
            } else if role == Role::User && !result.is_null() {
                let name = result["name"].as_str().context("missing function name")?;
                let id = result["id"].as_str().filter(|v| !v.is_empty());
                let id = pending
                    .take(name, id)
                    .context("unmatched function response")?;
                let value = result
                    .get("response")
                    .context("missing function response")?;
                parts.push(Part::ToolResult {
                    id,
                    content: vec![Part::Text(value.to_string())],
                    is_error: value.get("error").is_some(),
                });
            } else {
                bail!("unsupported Gemini content part");
            }
        }
        push(c, role, parts);
    }
    if c.turns.is_empty() {
        bail!("empty contents");
    }
    for group in body["tools"].as_array().into_iter().flatten() {
        for f in field(group, "functionDeclarations", "function_declarations")
            .as_array()
            .context("only function tools are supported")?
        {
            let mut schema = f
                .get("parameters")
                .or_else(|| f.get("parametersJsonSchema"))
                .or_else(|| f.get("parameters_json_schema"))
                .cloned()
                .unwrap_or_else(|| serde_json::json!({"type":"object","properties":{}}));
            schema_types(&mut schema)?;
            c.tools.push(Tool {
                name: f["name"]
                    .as_str()
                    .context("missing function name")?
                    .to_owned(),
                description: f["description"].as_str().map(str::to_owned),
                schema,
            });
        }
    }
    let choice = field(
        field(body, "toolConfig", "tool_config"),
        "functionCallingConfig",
        "function_calling_config",
    );
    c.tool_choice = match choice["mode"].as_str() {
        Some("NONE") => Some(ToolChoice::None),
        Some("ANY") => {
            if let Some(names) = field(choice, "allowedFunctionNames", "allowed_function_names")
                .as_array()
                .filter(|a| !a.is_empty())
            {
                c.tools.retain(|t| names.iter().any(|name| name == &t.name));
            }
            match c.tools.as_slice() {
                [] => bail!("no allowed functions"),
                [tool] => Some(ToolChoice::Named(tool.name.clone())),
                _ => Some(ToolChoice::Required),
            }
        }
        Some("AUTO") => Some(ToolChoice::Auto),
        Some("VALIDATED") => bail!(
            "VALIDATED function calling requires schema enforcement that this proxy cannot guarantee"
        ),
        None => None,
        _ => bail!("unsupported function calling mode"),
    };
    Ok(())
}

fn array_bound(bound: &Value) -> Option<u64> {
    let number = match bound {
        Value::String(text) => return text.parse().ok(),
        Value::Number(number) => number,
        _ => return None,
    };
    if let Some(count) = number.as_u64() {
        return Some(count);
    }
    let raw = number.as_str();
    let (mantissa, exponent) = raw.split_once(['e', 'E']).unwrap_or((raw, "0"));
    if mantissa.bytes().all(|b| matches!(b, b'0' | b'.' | b'-')) {
        return Some(0);
    }
    let decimals = mantissa.split_once('.').map_or(0, |(_, frac)| frac.len());
    let digits = mantissa.replace('.', "");
    let significant = digits.trim_end_matches('0');
    let trailing = digits.len() - significant.len();
    let power = exponent
        .parse::<i64>()
        .ok()?
        .checked_add(trailing as i64 - decimals as i64)?;
    let scale = 10_u64.checked_pow(u32::try_from(power).ok()?)?;
    significant.parse::<u64>().ok()?.checked_mul(scale)
}

fn schema_types(value: &mut Value) -> Result<()> {
    let Some(schema) = value.as_object_mut() else {
        return Ok(());
    };
    for (name, alias) in [("minItems", "min_items"), ("maxItems", "max_items")] {
        for key in [name, alias] {
            if let Some(bound) = schema.get_mut(key) {
                let count = array_bound(bound)
                    .with_context(|| format!("{key} must be a nonnegative integer"))?;
                *bound = Value::from(count);
            }
        }
        if let Some(bound) = schema.remove(alias) {
            schema.entry(name).or_insert(bound);
        }
    }
    let nullable = schema.remove("nullable") == Some(Value::Bool(true));
    if let Some(kind) = schema.get_mut("type") {
        if let Value::String(name) = kind {
            name.make_ascii_lowercase();
        }
        if nullable {
            match kind {
                Value::String(name) if name != "null" => *kind = serde_json::json!([name, "null"]),
                Value::Array(types) if !types.iter().any(|t| t == "null") => {
                    types.push(Value::String("null".into()))
                }
                _ => {}
            }
        }
    }
    if nullable
        && let Some(values) = schema.get_mut("enum").and_then(Value::as_array_mut)
        && !values.contains(&Value::Null)
    {
        values.push(Value::Null);
    }
    if let Some(props) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        for property in props.values_mut() {
            schema_types(property)?;
        }
    }
    if let Some(items) = schema.get_mut("items") {
        schema_types(items)?;
    }
    if let Some(choices) = schema.remove("any_of") {
        schema.entry("anyOf").or_insert(choices);
    }
    if let Some(choices) = schema.get_mut("anyOf").and_then(Value::as_array_mut) {
        for choice in choices.iter_mut() {
            schema_types(choice)?;
        }
        if nullable && !choices.iter().any(|choice| choice["type"] == "null") {
            choices.push(serde_json::json!({"type":"null"}));
        }
    }
    Ok(())
}
