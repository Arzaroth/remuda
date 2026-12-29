use serde_json::{Value, json};

use std::io::Read;

use super::*;

fn events(raw: &str) -> Vec<Value> {
    sse::Reader::new(raw.as_bytes())
        .filter(|e| e.data != "[DONE]")
        .map(|e| serde_json::from_str(&e.data).unwrap())
        .collect()
}

fn run(from: Format, to: impl Into<ClientFormat>, stream: bool, upstream: &str) -> (u16, String) {
    let c = Conversation {
        model: "client-model".into(),
        stream,
        stream_usage: true,
        include_thoughts: true,
        ..Conversation::default()
    };
    let mut out = Vec::new();
    let mut status = 0;
    respond(
        from,
        to,
        &c,
        &Names::default(),
        upstream.as_bytes(),
        &mut out,
        |_, s, _, _| {
            status = s;
            Ok(())
        },
        &mut Seen::default(),
    )
    .unwrap();
    (status, String::from_utf8(out).unwrap())
}

const CLAUDE_STREAM: &str = "event: message_start\n\
data: {\"type\":\"message_start\",\"message\":{\"id\":\"m1\",\"model\":\"claude-x\",\"usage\":{\"input_tokens\":10,\"cache_read_input_tokens\":5,\"output_tokens\":1}}}\n\n\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"hmm\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig\"}}\n\n\
event: content_block_stop\n\
data: {\"type\":\"content_block_stop\",\"index\":0}\n\n\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hel\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"lo\"}}\n\n\
event: content_block_stop\n\
data: {\"type\":\"content_block_stop\",\"index\":1}\n\n\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"read\",\"input\":{}}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"path\\\":\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"\\\"a\\\"}\"}}\n\n\
event: content_block_stop\n\
data: {\"type\":\"content_block_stop\",\"index\":2}\n\n\
event: message_delta\n\
data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":7}}\n\n\
event: message_stop\n\
data: {\"type\":\"message_stop\"}\n\n";

const CODEX_STREAM: &str = "event: response.created\n\
data: {\"type\":\"response.created\",\"response\":{\"id\":\"r1\",\"model\":\"gpt-5\"}}\n\n\
data: {\"type\":\"response.output_item.added\",\"item\":{\"type\":\"reasoning\"}}\n\n\
data: {\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"plan\"}\n\n\
data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"reasoning\",\"encrypted_content\":\"ENC\"}}\n\n\
data: {\"type\":\"response.output_item.added\",\"item\":{\"type\":\"message\"}}\n\n\
data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hi\"}\n\n\
data: {\"type\":\"response.output_item.added\",\"item\":{\"type\":\"function_call\",\"call_id\":\"call_1\",\"name\":\"read\"}}\n\n\
data: {\"type\":\"response.function_call_arguments.delta\",\"delta\":\"{\\\"path\\\":\\\"a\\\"}\"}\n\n\
data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"function_call\",\"call_id\":\"call_1\",\"arguments\":\"{\\\"path\\\":\\\"a\\\"}\"}}\n\n\
data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":20,\"input_tokens_details\":{\"cached_tokens\":4},\"output_tokens\":9,\"output_tokens_details\":{\"reasoning_tokens\":3}}}}\n\n";

#[test]
fn a_chat_request_becomes_an_anthropic_one() {
    let body = json!({
        "model": "claude-x",
        "stream": false,
        "max_tokens": 100,
        "temperature": 0.5,
        "stop": "END",
        "messages": [
            {"role": "system", "content": "be brief"},
            {"role": "user", "content": [
                {"type": "text", "text": "look"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}},
            ]},
            {"role": "assistant", "content": null, "tool_calls": [
                {"id": "call_1", "type": "function", "function": {"name": "read", "arguments": "{\"path\":\"a\"}"}},
            ]},
            {"role": "tool", "tool_call_id": "call_1", "content": "contents"},
            {"role": "user", "content": "and?"},
        ],
        "tools": [{"type": "function", "function": {"name": "read", "description": "Read", "parameters": {"type": "object"}}}],
        "tool_choice": "required",
    });
    let (out, _, c) = request(Format::Chat, Format::Messages, &body).unwrap();
    assert!(!c.stream);
    assert_eq!(out["stream"], true);
    assert_eq!(out["max_tokens"], 100);
    assert_eq!(out["temperature"], 0.5);
    assert_eq!(out["stop_sequences"], json!(["END"]));
    assert_eq!(out["system"], json!([{"type": "text", "text": "be brief"}]));
    assert_eq!(out["tools"][0]["input_schema"], json!({"type": "object"}));
    assert_eq!(out["tool_choice"], json!({"type": "any"}));
    let m = out["messages"].as_array().unwrap();
    assert_eq!(m.len(), 3);
    assert_eq!(
        m[0]["content"][1]["source"],
        json!({"type": "base64", "media_type": "image/png", "data": "AAAA"})
    );
    assert_eq!(
        m[1]["content"][0],
        json!({"type": "tool_use", "id": "call_1", "name": "read", "input": {"path": "a"}})
    );
    assert_eq!(m[2]["content"][0]["type"], "tool_result");
    assert_eq!(m[2]["content"][0]["content"][0]["text"], "contents");
    assert_eq!(m[2]["content"][1], json!({"type": "text", "text": "and?"}));
}

#[test]
fn an_anthropic_request_becomes_a_responses_one() {
    let long = "mcp__a_very_long_server_name__with_a_tool_whose_name_runs_past_sixty_four";
    let body = json!({
        "model": "gpt-5",
        "max_tokens": 4000,
        "stream": true,
        "system": [{"type": "text", "text": "sys"}],
        "thinking": {"type": "enabled", "budget_tokens": 20000},
        "messages": [
            {"role": "user", "content": "hi"},
            {"role": "assistant", "content": [
                {"type": "thinking", "thinking": "plan", "signature": "remuda-reasoning:ENC"},
                {"type": "thinking", "thinking": "theirs", "signature": "claude-sig"},
                {"type": "text", "text": "ok"},
                {"type": "tool_use", "id": "toolu_1", "name": long, "input": {"x": 1}},
            ]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "done"}]},
        ],
        "tools": [{"name": long, "description": "d", "input_schema": {"type": "object"}},
                  {"type": "web_search_20250305", "name": "web_search"}],
    });
    let (out, names, c) = request(Format::Messages, Format::Responses, &body).unwrap();
    assert!(c.stream);
    assert_eq!(out["instructions"], "sys");
    assert_eq!(out["store"], false);
    assert_eq!(
        out["reasoning"],
        json!({"effort": "high", "summary": "auto"})
    );
    assert_eq!(out["include"], json!(["reasoning.encrypted_content"]));
    let tools = out["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    let short = tools[0]["name"].as_str().unwrap();
    assert!(short.len() <= 64);
    assert_eq!(names.original(short), long);
    let input = out["input"].as_array().unwrap();
    let kinds: Vec<&str> = input.iter().map(|i| i["type"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "message",
            "reasoning",
            "message",
            "function_call",
            "function_call_output"
        ]
    );
    assert_eq!(input[1]["encrypted_content"], "ENC");
    assert_eq!(
        input[2]["content"][0],
        json!({"type": "output_text", "text": "ok"})
    );
    assert_eq!(input[3]["name"], short);
    assert_eq!(input[3]["arguments"], "{\"x\":1}");
    assert_eq!(
        input[4],
        json!({"type": "function_call_output", "call_id": "toolu_1", "output": "done"})
    );
}

#[test]
fn a_responses_request_becomes_an_anthropic_one() {
    let body = json!({
        "model": "claude-x",
        "instructions": "be kind",
        "input": [
            {"role": "developer", "content": "more rules"},
            {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "hi"}]},
            {"type": "function_call", "call_id": "c1", "name": "f", "arguments": "{}"},
            {"type": "function_call_output", "call_id": "c1", "output": "42"},
        ],
        "reasoning": {"effort": "low"},
        "max_output_tokens": 100,
    });
    let (out, _, _) = request(Format::Responses, Format::Messages, &body).unwrap();
    assert_eq!(
        out["system"],
        json!([{"type": "text", "text": "be kind"}, {"type": "text", "text": "more rules"}])
    );
    assert_eq!(
        out["thinking"],
        Value::Null,
        "an unsigned tool call cannot think"
    );
    let m = out["messages"].as_array().unwrap();
    assert_eq!(m[1]["content"][0]["type"], "tool_use");
    assert_eq!(
        m[2]["content"][0],
        json!({"type": "tool_result", "tool_use_id": "c1", "content": [{"type": "text", "text": "42"}]})
    );
    let text_input = json!({"model": "claude-x", "input": "just text"});
    let (out, _, _) = request(Format::Responses, Format::Messages, &text_input).unwrap();
    assert_eq!(
        out["messages"],
        json!([{"role": "user", "content": [{"type": "text", "text": "just text"}]}])
    );
}

#[test]
fn a_chat_request_becomes_a_responses_one() {
    let body = json!({
        "model": "gpt-5",
        "reasoning_effort": "minimal",
        "messages": [
            {"role": "developer", "content": "rules"},
            {"role": "user", "content": "hi"},
        ],
        "tool_choice": {"type": "function", "function": {"name": "f"}},
        "tools": [{"type": "function", "function": {"name": "f", "parameters": {"type": "object"}}}],
    });
    let (out, _, _) = request(Format::Chat, Format::Responses, &body).unwrap();
    assert_eq!(out["instructions"], "rules");
    assert_eq!(out["reasoning"]["effort"], "low");
    assert_eq!(out["tool_choice"], json!({"type": "function", "name": "f"}));
    assert_eq!(
        out["input"],
        json!([{"type": "message", "role": "user", "content": [{"type": "input_text", "text": "hi"}]}])
    );
}

#[test]
fn a_claude_stream_reaches_a_chat_client_as_chunks() {
    let (status, out) = run(Format::Messages, Format::Chat, true, CLAUDE_STREAM);
    assert_eq!(status, 200);
    assert!(out.trim_end().ends_with("data: [DONE]"));
    let chunks = events(&out);
    let deltas: Vec<&Value> = chunks
        .iter()
        .filter_map(|c| c.pointer("/choices/0/delta"))
        .collect();
    assert_eq!(deltas[0]["role"], "assistant");
    assert!(deltas.iter().any(|d| d["reasoning_content"] == "hmm"));
    let text: String = deltas
        .iter()
        .filter_map(|d| d["content"].as_str())
        .collect();
    assert_eq!(text, "Hello");
    let calls: Vec<&Value> = deltas.iter().filter_map(|d| d.get("tool_calls")).collect();
    assert_eq!(calls[0][0]["id"], "toolu_1");
    assert_eq!(calls[0][0]["function"]["name"], "read");
    let args: String = calls[1..]
        .iter()
        .filter_map(|c| c[0]["function"]["arguments"].as_str())
        .collect();
    assert_eq!(args, "{\"path\":\"a\"}");
    let finish = chunks.iter().find_map(|c| {
        c.pointer("/choices/0/finish_reason")
            .and_then(Value::as_str)
    });
    assert_eq!(finish, Some("tool_calls"));
    let usage = &chunks.last().unwrap()["usage"];
    assert_eq!(usage["prompt_tokens"], 15);
    assert_eq!(usage["completion_tokens"], 7);
    assert_eq!(usage["prompt_tokens_details"]["cached_tokens"], 5);
    assert_eq!(chunks[0]["model"], "client-model");
}

#[test]
fn a_claude_answer_reaches_a_chat_client_whole() {
    let (status, out) = run(Format::Messages, Format::Chat, false, CLAUDE_STREAM);
    assert_eq!(status, 200);
    let v: Value = serde_json::from_str(&out).unwrap();
    let m = &v["choices"][0]["message"];
    assert_eq!(m["content"], "Hello");
    assert_eq!(m["reasoning_content"], "hmm");
    assert_eq!(
        m["tool_calls"][0]["function"]["arguments"],
        "{\"path\":\"a\"}"
    );
    assert_eq!(v["choices"][0]["finish_reason"], "tool_calls");
    assert_eq!(v["object"], "chat.completion");
}

#[test]
fn a_codex_stream_reaches_an_anthropic_client_as_events() {
    let (_, out) = run(Format::Responses, Format::Messages, true, CODEX_STREAM);
    let names: Vec<String> = sse::Reader::new(out.as_bytes())
        .map(|e| e.event.unwrap())
        .collect();
    assert_eq!(names.first().map(String::as_str), Some("message_start"));
    assert_eq!(names.last().map(String::as_str), Some("message_stop"));
    let all = events(&out);
    let starts: Vec<&Value> = all
        .iter()
        .filter(|e| e["type"] == "content_block_start")
        .map(|e| &e["content_block"])
        .collect();
    assert_eq!(starts[0]["type"], "thinking");
    assert_eq!(starts[1]["type"], "text");
    assert_eq!(
        starts[2],
        &json!({"type": "tool_use", "id": "call_1", "name": "read", "input": {}})
    );
    let sig = all
        .iter()
        .find(|e| e.pointer("/delta/type") == Some(&json!("signature_delta")))
        .unwrap();
    assert_eq!(sig["delta"]["signature"], "remuda-reasoning:ENC");
    let args: Vec<&Value> = all
        .iter()
        .filter(|e| e.pointer("/delta/type") == Some(&json!("input_json_delta")))
        .collect();
    assert_eq!(
        args.len(),
        1,
        "arguments streamed in deltas are not sent twice"
    );
    let stops = all
        .iter()
        .filter(|e| e["type"] == "content_block_stop")
        .count();
    assert_eq!(stops, 3);
    let delta = all.iter().find(|e| e["type"] == "message_delta").unwrap();
    assert_eq!(delta["delta"]["stop_reason"], "tool_use");
    assert_eq!(delta["usage"]["input_tokens"], 16);
    assert_eq!(delta["usage"]["cache_read_input_tokens"], 4);
    assert_eq!(delta["usage"]["output_tokens"], 9);
}

#[test]
fn a_codex_answer_reaches_an_anthropic_client_whole() {
    let (status, out) = run(Format::Responses, Format::Messages, false, CODEX_STREAM);
    assert_eq!(status, 200);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["type"], "message");
    assert_eq!(v["stop_reason"], "tool_use");
    assert_eq!(
        v["content"][0],
        json!({"type": "thinking", "thinking": "plan", "signature": "remuda-reasoning:ENC"})
    );
    assert_eq!(v["content"][1], json!({"type": "text", "text": "Hi"}));
    assert_eq!(v["content"][2]["input"], json!({"path": "a"}));
}

#[test]
fn a_claude_stream_reaches_a_responses_client_as_items() {
    let (_, out) = run(Format::Messages, Format::Responses, true, CLAUDE_STREAM);
    let all = events(&out);
    let kinds: Vec<&str> = all.iter().map(|e| e["type"].as_str().unwrap()).collect();
    assert_eq!(kinds[0], "response.created");
    assert_eq!(*kinds.last().unwrap(), "response.completed");
    let seqs: Vec<u64> = all
        .iter()
        .map(|e| e["sequence_number"].as_u64().unwrap())
        .collect();
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1));
    let done = all.last().unwrap();
    let output = done["response"]["output"].as_array().unwrap();
    assert_eq!(output[0]["type"], "reasoning");
    assert_eq!(output[1]["content"][0]["text"], "Hello");
    assert_eq!(output[2]["type"], "function_call");
    assert_eq!(output[2]["arguments"], "{\"path\":\"a\"}");
    assert_eq!(done["response"]["usage"]["input_tokens"], 15);
    assert!(kinds.contains(&"response.function_call_arguments.done"));
}

#[test]
fn a_tool_name_shortened_on_the_way_out_comes_back_whole() {
    let long = "x".repeat(80);
    let mut names = Names::default();
    let short = names.shorten(&long, Some(64));
    assert_eq!(short.len(), 64);
    assert_eq!(names.shorten("short", Some(64)), "short");
    let upstream = format!(
        "data: {}\n\ndata: {}\n\n",
        json!({"type": "response.output_item.added", "item": {"type": "function_call", "call_id": "c", "name": short}}),
        json!({"type": "response.completed", "response": {}}),
    );
    let c = Conversation::default();
    let mut out = Vec::new();
    respond(
        Format::Responses,
        Format::Messages,
        &c,
        &names,
        upstream.as_bytes(),
        &mut out,
        |_, _, _, _| Ok(()),
        &mut Seen::default(),
    )
    .unwrap();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["content"][0]["name"], long);
}

#[test]
fn a_stream_cut_short_or_failed_says_so() {
    let cut =
        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"m\"}}\n\n";
    let (_, out) = run(Format::Messages, Format::Chat, true, cut);
    assert!(out.contains("ended before the answer did"), "{out}");
    let (status, out) = run(Format::Messages, Format::Chat, false, cut);
    assert_eq!(status, 502);
    assert!(out.contains("ended before"), "{out}");
    let failed = "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"server_error\",\"message\":\"boom\"}}}\n\n";
    let (_, out) = run(Format::Responses, Format::Messages, true, failed);
    let last = events(&out).pop().unwrap();
    assert_eq!(last["type"], "error");
    assert_eq!(last["error"]["message"], "boom");
}

#[test]
fn an_upstream_error_message_is_found() {
    assert_eq!(error_message(r#"{"error":{"message":"bad"}}"#), "bad");
    assert_eq!(error_message(r#"{"detail":"nope"}"#), "nope");
    assert_eq!(error_message("plain"), "plain");
}

#[test]
fn thinking_takes_the_shape_the_model_wants() {
    let ask = |model: &str, extra: Value| {
        let mut body = json!({"model": model, "messages": [{"role": "user", "content": "hi"}], "reasoning_effort": "low"});
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        request(Format::Chat, Format::Messages, &body).unwrap().0
    };
    let old = ask("claude-sonnet-4-5", json!({}));
    assert_eq!(
        old["thinking"],
        json!({"type": "enabled", "budget_tokens": 2048})
    );
    assert!(old["max_tokens"].as_u64().unwrap() > 2048);
    assert_eq!(
        ask("claude-3-7-sonnet-20250219", json!({}))["thinking"]["type"],
        "enabled"
    );
    for new in [
        "claude-opus-4-6",
        "claude-opus-5-5",
        "claude-fable-5-1",
        "claude-x",
    ] {
        let out = ask(new, json!({}));
        assert_eq!(out["thinking"], json!({"type": "adaptive"}), "{new}");
        assert_eq!(out["output_config"], json!({"effort": "low"}), "{new}");
    }
    let forced = ask(
        "claude-opus-5-5",
        json!({"tools": [{"type": "function", "function": {"name": "f"}}], "tool_choice": "required"}),
    );
    assert_eq!(forced["thinking"], Value::Null);
    assert_eq!(forced["tool_choice"], json!({"type": "any"}));
}

#[test]
fn claudes_signature_survives_a_responses_client() {
    let (_, out) = run(Format::Messages, Format::Responses, false, CLAUDE_STREAM);
    let v: Value = serde_json::from_str(&out).unwrap();
    let reasoning = &v["output"][0];
    assert_eq!(reasoning["encrypted_content"], "remuda-claude:sig");
    let body = json!({
        "model": "claude-opus-5-5",
        "reasoning": {"effort": "high"},
        "input": [
            {"type": "message", "role": "user", "content": "hi"},
            reasoning,
            {"type": "function_call", "call_id": "toolu_1", "name": "read", "arguments": "{}"},
            {"type": "function_call_output", "call_id": "toolu_1", "output": "x"},
        ],
    });
    let (out, _, _) = request(Format::Responses, Format::Messages, &body).unwrap();
    assert_eq!(out["thinking"], json!({"type": "adaptive"}));
    assert_eq!(
        out["messages"][1]["content"][0],
        json!({"type": "thinking", "thinking": "hmm", "signature": "sig"})
    );
    let openai = json!({"model": "claude-x", "input": [
        {"type": "reasoning", "summary": [], "encrypted_content": "OPENAI"},
        {"type": "message", "role": "user", "content": "hi"},
    ]});
    let (out, _, _) = request(Format::Responses, Format::Messages, &openai).unwrap();
    assert!(
        !out.to_string().contains("OPENAI"),
        "an OpenAI signature never reaches Claude"
    );
}

#[test]
fn a_chat_only_provider_takes_any_client() {
    let body = json!({
        "model": "glm-4.6",
        "system": "rules",
        "max_tokens": 50,
        "messages": [
            {"role": "user", "content": [{"type": "text", "text": "hi"}]},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "t1", "name": "f", "input": {"a": 1}}]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": "done"}]},
        ],
        "tools": [{"name": "f", "input_schema": {"type": "object"}}],
    });
    let (out, _, _) = request(Format::Messages, Format::Chat, &body).unwrap();
    assert_eq!(out["stream"], true);
    assert_eq!(out["stream_options"], json!({"include_usage": true}));
    let m = out["messages"].as_array().unwrap();
    assert_eq!(m[0], json!({"role": "system", "content": "rules"}));
    assert_eq!(
        m[2]["tool_calls"][0]["function"],
        json!({"name": "f", "arguments": "{\"a\":1}"})
    );
    assert_eq!(
        m[3],
        json!({"role": "tool", "tool_call_id": "t1", "content": "done"})
    );
    assert_eq!(out["tools"][0]["function"]["name"], "f");

    let chunks = [
        json!({"id": "c1", "choices": [{"delta": {"role": "assistant", "content": "He"}}]}),
        json!({"id": "c1", "choices": [{"delta": {"reasoning_content": "think"}}]}),
        json!({"id": "c1", "choices": [{"delta": {"content": "llo"}}]}),
        json!({"id": "c1", "choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_a", "function": {"name": "f", "arguments": "{\"x\""}}]}}]}),
        json!({"id": "c1", "choices": [{"delta": {"tool_calls": [{"index": 0, "function": {"arguments": ":1}"}}]}}]}),
        json!({"id": "c1", "choices": [{"delta": {"tool_calls": [{"index": 1, "id": "call_b", "function": {"name": "g", "arguments": "{}"}}]}}]}),
        json!({"id": "c1", "choices": [{"delta": {}, "finish_reason": "tool_calls"}]}),
        json!({"id": "c1", "choices": [], "usage": {"prompt_tokens": 9, "completion_tokens": 4, "prompt_tokens_details": {"cached_tokens": 2}}}),
    ];
    let mut upstream: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
    upstream.push_str("data: [DONE]\n\n");
    let (status, out) = run(Format::Chat, Format::Messages, false, &upstream);
    assert_eq!(status, 200, "{out}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["stop_reason"], "tool_use");
    let content = v["content"].as_array().unwrap();
    assert_eq!(content[0], json!({"type": "text", "text": "He"}));
    assert_eq!(content[1]["type"], "thinking");
    assert_eq!(content[2], json!({"type": "text", "text": "llo"}));
    assert_eq!(
        content[3],
        json!({"type": "tool_use", "id": "call_a", "name": "f", "input": {"x": 1}})
    );
    assert_eq!(content[4]["id"], "call_b");
    assert_eq!(v["usage"]["input_tokens"], 7);
    assert_eq!(v["usage"]["cache_read_input_tokens"], 2);

    let (_, out) = run(Format::Chat, Format::Responses, true, &upstream);
    assert!(out.contains("response.completed"), "{out}");
}

#[test]
fn two_tool_calls_reach_a_chat_client_on_their_own_indices() {
    let upstream = [
        json!({"type": "response.output_item.added", "item": {"type": "function_call", "call_id": "a", "name": "f"}}),
        json!({"type": "response.function_call_arguments.delta", "delta": "{}"}),
        json!({"type": "response.output_item.added", "item": {"type": "function_call", "call_id": "b", "name": "g"}}),
        json!({"type": "response.function_call_arguments.delta", "delta": "{\"y\":2}"}),
        json!({"type": "response.incomplete", "response": {"incomplete_details": {"reason": "max_output_tokens"}}}),
    ]
    .iter()
    .map(|e| format!("data: {e}\n\n"))
    .collect::<String>();
    let (_, out) = run(Format::Responses, Format::Chat, true, &upstream);
    let calls: Vec<Value> = events(&out)
        .iter()
        .filter_map(|c| c.pointer("/choices/0/delta/tool_calls/0").cloned())
        .collect();
    assert_eq!(calls[0]["index"], 0);
    assert_eq!(calls[1]["index"], 0);
    assert_eq!(calls[2]["index"], 1);
    assert_eq!(
        calls[3],
        json!({"index": 1, "function": {"arguments": "{\"y\":2}"}})
    );
    assert!(out.contains(r#""finish_reason":"length""#), "{out}");
}

#[test]
fn an_error_in_a_stream_keeps_its_kind_for_a_whole_answer() {
    let limited = "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"rate_limit_exceeded\",\"message\":\"slow down\"}}}\n\n";
    let (status, out) = run(Format::Responses, Format::Messages, false, limited);
    assert_eq!(status, 429);
    assert!(out.contains("slow down"), "{out}");
    let overloaded = "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"busy\"}}\n\n";
    assert_eq!(
        run(Format::Messages, Format::Chat, false, overloaded).0,
        529
    );
}

#[test]
fn codex_answers_are_collected_as_codex_sent_them() {
    let upstream = [
        json!({"type": "response.output_item.done", "output_index": 1, "item": {"type": "message", "content": [{"type": "output_text", "text": "hi"}]}}),
        json!({"type": "response.output_item.done", "output_index": 0, "item": {"type": "reasoning", "encrypted_content": "ENC", "summary": []}}),
        json!({"type": "response.output_item.done", "output_index": 2, "item": {"type": "custom_tool_call", "name": "x"}}),
        json!({"type": "response.completed", "response": {"id": "resp_1", "object": "response", "status": "completed", "output": []}}),
    ]
    .iter()
    .map(|e| format!("data: {e}\n\n"))
    .collect::<String>();
    let v = collect(upstream.as_bytes()).unwrap();
    assert_eq!(v["id"], "resp_1");
    let kinds: Vec<&str> = v["output"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["reasoning", "message", "custom_tool_call"]);
    assert_eq!(v["output"][0]["encrypted_content"], "ENC");
    let failed =
        "data: {\"type\":\"error\",\"code\":\"rate_limit_exceeded\",\"message\":\"no\"}\n\n";
    assert_eq!(
        collect(failed.as_bytes()).unwrap_err().0,
        "rate_limit_exceeded"
    );
}

#[test]
fn a_stream_line_with_no_end_is_not_held_whole() {
    let mut reader = sse::Reader::new(std::io::BufReader::new(
        std::io::repeat(b'x').take(super::sse::MAX_LINE + 10),
    ));
    assert!(reader.next().is_none());
    let bad = b"data: {\"a\":\"\xff\"}\n\n";
    assert_eq!(sse::Reader::new(&bad[..]).count(), 1);
}

#[test]
fn reasoning_items_keep_their_own_signatures_and_summary_parts_their_breaks() {
    let upstream = [
        json!({"type": "response.reasoning_summary_text.delta", "delta": "one"}),
        json!({"type": "response.reasoning_summary_part.added", "summary_index": 1}),
        json!({"type": "response.reasoning_summary_text.delta", "delta": "two"}),
        json!({"type": "response.output_item.done", "item": {"type": "reasoning", "encrypted_content": "E1"}}),
        json!({"type": "response.output_item.done", "item": {"type": "reasoning", "encrypted_content": "E2"}}),
        json!({"type": "response.completed", "response": {}}),
    ]
    .iter()
    .map(|e| format!("data: {e}\n\n"))
    .collect::<String>();
    let (_, out) = run(Format::Responses, Format::Messages, false, &upstream);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        v["content"][0],
        json!({"type": "thinking", "thinking": "one\n\ntwo", "signature": "remuda-reasoning:E1"})
    );
    assert_eq!(v["content"][1]["signature"], "remuda-reasoning:E2");
}

#[test]
fn an_id_keeps_a_prefix_it_already_has() {
    assert_eq!(encode::id_or("resp_1", "resp_"), "resp_1");
    assert_eq!(encode::id_or("1", "resp_"), "resp_1");
}

struct BreaksOff(&'static [u8]);

impl Read for BreaksOff {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.0.is_empty() {
            return Err(std::io::Error::other("connection reset"));
        }
        let n = self.0.len().min(buf.len());
        buf[..n].copy_from_slice(&self.0[..n]);
        self.0 = &self.0[n..];
        Ok(n)
    }
}

#[test]
fn a_relayed_stream_the_upstream_broke_off_is_a_failure() {
    let head = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"m1\",\"usage\":{\"input_tokens\":3}}}\n\n";
    let mut out = Vec::new();
    let mut seen = Seen::default();
    assert!(relay(
        Format::Messages,
        BreaksOff(head.as_bytes()),
        &mut out,
        &mut seen
    ));
    assert_eq!(String::from_utf8(out).unwrap(), head);
    assert_eq!(seen.id.as_deref(), Some("m1"));
    assert!(seen.failed);
}

#[test]
fn gemini_turns_keep_images_tools_settings_and_parallel_results() {
    let v = json!({
        "model":"client","system_instruction":{"parts":[{"text":"be kind"}]},
        "contents":[
          {"parts":[{"text":"check"},{"inline_data":{"mime_type":"image/png","data":"AAAA"}}]},
          {"role":"model","parts":[{"text":"private","thought":true},{"functionCall":{"name":"read","args":{"key":"a"}}},{"functionCall":{"name":"read","id":"known","args":{"key":"b"}}}]},
          {"role":"user","parts":[{"functionResponse":{"name":"read","id":"known","response":{"answer":42}}},{"function_response":{"name":"read","response":{"error":"gone"}}}]}
        ],
        "tools":[{"functionDeclarations":[{"name":"read","description":"load","parameters":{"type":"OBJECT","properties":{"key":{"type":"STRING"}}}},{"name":"unused"}]}],
        "toolConfig":{"functionCallingConfig":{"mode":"ANY","allowedFunctionNames":["read"]}},
        "generationConfig":{"temperature":0.1,"maxOutputTokens":150,"topP":0.5,"stopSequences":["end"],"thinkingConfig":{"thinkingLevel":"HIGH"}}
    });
    let (a, _, c) = request(ClientFormat::Gemini, Format::Messages, &v).unwrap();
    assert_eq!(a["system"][0]["text"], "be kind");
    assert_eq!(a["messages"][0]["content"][1]["source"]["data"], "AAAA");
    let calls = &a["messages"][1]["content"];
    assert_eq!(calls[0]["input"]["key"], "a");
    let results = &a["messages"][2]["content"];
    assert_eq!(results[0]["tool_use_id"], "known");
    assert_eq!(results[1]["tool_use_id"], calls[0]["id"]);
    assert_eq!(results[1]["is_error"], true);
    assert_eq!(a["tools"].as_array().unwrap().len(), 1);
    assert_eq!(
        a["tools"][0]["input_schema"]["properties"]["key"]["type"],
        "string"
    );
    assert_eq!(a["tool_choice"]["name"], "read");
    assert_eq!(c.reasoning, Some(Effort::High));
    assert_eq!(c.stop, ["end"]);
    assert_eq!(c.max_tokens, Some(150));
    assert_eq!(c.top_p, Some(0.5));
    assert_eq!(c.temperature, Some(0.1));
    for format in [Format::Chat, Format::Responses] {
        let (body, _, _) = request(ClientFormat::Gemini, format, &v).unwrap();
        assert_eq!(body["stream"], true);
        assert!(body.to_string().contains("known"));
        assert!(!body.to_string().contains("private"));
    }
}

#[test]
fn gemini_rejects_unrepresentable_requests() {
    for bad in [
        json!({}),
        json!({"contents":[]}),
        json!({"contents":[{"parts":[{"text":"hi"}]}],"generationConfig":{"candidateCount":2}}),
        json!({"contents":[{"parts":[{"functionResponse":{"name":"lost","response":{}}}]}]}),
        json!({"contents":[{"parts":[{"fileData":{}}]}]}),
        json!({"contents":[{"parts":[{"text":"hi"}]}],"tools":[{"googleSearch":{}}]}),
    ] {
        assert!(request(ClientFormat::Gemini, Format::Chat, &bad).is_err());
    }
}

#[test]
fn gemini_candidate_count_defaults_only_when_absent_or_null() {
    for (config, count) in [
        ("generationConfig", "candidateCount"),
        ("generation_config", "candidate_count"),
    ] {
        let mut v = json!({"contents":[{"parts":[{"text":"hi"}]}]});
        for valid in [json!({}), json!({count: null}), json!({count: 1})] {
            v[config] = valid;
            request(ClientFormat::Gemini, Format::Chat, &v).unwrap();
        }
        for invalid in [
            json!(2.0),
            json!("2"),
            json!(-1),
            json!(0),
            json!(1.0),
            json!("1"),
            json!(true),
            json!([]),
            json!({}),
        ] {
            v[config] = json!({count:invalid});
            let error = request(ClientFormat::Gemini, Format::Chat, &v).unwrap_err();
            assert!(error.to_string().contains("only one candidate"), "{v}");
        }
    }
}

#[test]
fn gemini_checks_both_candidate_count_spellings() {
    for accepted in [json!(null), json!(1)] {
        let mut v = json!({"contents":[{"parts":[{"text":"hi"}]}],
            "generationConfig":{"candidateCount":accepted,"candidate_count":2}});
        assert!(request(ClientFormat::Gemini, Format::Chat, &v).is_err());
        v["generationConfig"]["candidate_count"] = json!(1);
        request(ClientFormat::Gemini, Format::Chat, &v).unwrap();
        v["generation_config"] = json!({"candidateCount":2});
        assert!(request(ClientFormat::Gemini, Format::Chat, &v).is_err());
    }
}

#[test]
fn gemini_answers_keep_complete_calls_and_terminal_usage_without_foreign_signatures() {
    for (from, upstream, id, total) in [
        (Format::Messages, CLAUDE_STREAM, "m1", 22),
        (Format::Responses, CODEX_STREAM, "r1", 29),
    ] {
        let (status, raw) = run(from, ClientFormat::Gemini, false, upstream);
        assert_eq!(status, 200);
        let v: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v["responseId"], id);
        assert_eq!(v["candidates"][0]["finishReason"], "STOP");
        assert_eq!(v["usageMetadata"]["totalTokenCount"], total);
        let parts = v["candidates"][0]["content"]["parts"].as_array().unwrap();
        assert_eq!(parts[0]["thought"], true);
        assert_eq!(parts.last().unwrap()["functionCall"]["args"]["path"], "a");
        let (_, stream) = run(from, ClientFormat::Gemini, true, upstream);
        assert!(!stream.contains("[DONE]") && !stream.contains("ENC") && !stream.contains("sig"));
        let frames = events(&stream);
        assert_eq!(frames.last().unwrap()["usageMetadata"], v["usageMetadata"]);
        let calls: Vec<_> = frames
            .iter()
            .filter_map(|f| f.pointer("/candidates/0/content/parts/0/functionCall"))
            .collect();
        assert_eq!(calls, [&parts.last().unwrap()["functionCall"]]);
    }
    let (_, stream) = run(Format::Messages, ClientFormat::Gemini, true, "");
    assert_eq!(events(&stream)[0]["error"]["status"], "UNAVAILABLE");
}

#[test]
fn gemini_only_includes_thoughts_when_requested() {
    for include in [false, true] {
        let v = json!({"contents":[{"parts":[{"text":"hi"}]}],"generationConfig":{"thinkingConfig":{"includeThoughts":include}}});
        let (_, names, c) = request(ClientFormat::Gemini, Format::Responses, &v).unwrap();
        let mut out = Vec::new();
        respond(
            Format::Responses,
            ClientFormat::Gemini,
            &c,
            &names,
            CODEX_STREAM.as_bytes(),
            &mut out,
            |_, _, _, _| Ok(()),
            &mut Seen::default(),
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.contains("plan"), include);
        assert!(text.contains("Hi"));
    }
}

#[test]
fn gemini_interleaved_chat_calls_are_complete_or_rejected() {
    let chunks = [
        json!({"index":0,"id":"a","function":{"name":"first","arguments":"{\"x\":"}}),
        json!({"index":1,"id":"b","function":{"name":"other","arguments":"{\"y\":"}}),
        json!({"index":0,"function":{"arguments":"1}"}}),
        json!({"index":1,"function":{"arguments":"2}"}}),
    ];
    for stream in [false, true] {
        for count in [2, 3, 4] {
            let mut input = String::new();
            for call in &chunks[..count] {
                let frame = json!({"choices":[{"delta":{"tool_calls":[call]}}]});
                input.push_str(&format!("data: {frame}\n\n"));
            }
            input.push_str(
                "data: {\"choices\":[{\"finish_reason\":\"tool_calls\"}]}\n\ndata: [DONE]\n\n",
            );
            let (status, raw) = run(Format::Chat, ClientFormat::Gemini, stream, &input);
            if count < chunks.len() {
                assert!(!raw.contains("functionCall"), "{raw}");
                assert!(raw.contains("error"));
                assert_eq!(status, if stream { 200 } else { 502 });
                continue;
            }
            let frames = if stream {
                events(&raw)
            } else {
                vec![serde_json::from_str(&raw).unwrap()]
            };
            let calls: Vec<_> = frames
                .iter()
                .flat_map(|v| v["candidates"][0]["content"]["parts"].as_array().unwrap())
                .map(|p| &p["functionCall"])
                .collect();
            assert_eq!(calls.len(), 2);
            assert_eq!(calls[0], &json!({"id":"a","name":"first","args":{"x":1}}));
            assert_eq!(calls[1], &json!({"id":"b","name":"other","args":{"y":2}}));
        }
    }
}

#[test]
fn gemini_generated_ids_do_not_shadow_explicit_calls() {
    let v = json!({"contents":[{"parts":[{"text":"check"}]},
        {"role":"model","parts":[{"functionCall":{"name":"a"}},{"functionCall":{"name":"b","id":"call_1_0"}}]},
        {"parts":[{"functionResponse":{"name":"b","response":{}}},{"functionResponse":{"name":"a","response":{}}}]}]});
    let (b, _, _) = request(ClientFormat::Gemini, Format::Chat, &v).unwrap();
    let m = &b["messages"];
    let calls = &m[1]["tool_calls"];
    assert_ne!(calls[0]["id"], calls[1]["id"]);
    assert_eq!(calls[1]["id"], "call_1_0");
    assert_eq!(m[2]["tool_call_id"], calls[1]["id"]);
    assert_eq!(m[3]["tool_call_id"], calls[0]["id"]);
}

#[test]
fn gemini_any_of_preserves_alternatives_and_property_names() {
    let v = json!({"contents":[{"parts":[{"text":"hi"}]}],"tools":[{"function_declarations":[{"name":"f","parameters":{"type":"OBJECT","properties":{"any_of":{"any_of":[{"type":"STRING"},{"type":"INTEGER"}]}}}}]}]});
    let (b, _, _) = request(ClientFormat::Gemini, Format::Chat, &v).unwrap();
    assert_eq!(
        b["tools"][0]["function"]["parameters"]["properties"]["any_of"],
        json!({"anyOf":[{"type":"string"},{"type":"integer"}]})
    );
}

#[test]
fn gemini_structured_output_is_not_silently_discarded() {
    for cfg in [
        json!({"responseMimeType":"application/json"}),
        json!({"response_schema":{"type":"OBJECT"}}),
        json!({"responseJsonSchema":{}}),
    ] {
        let v = json!({"contents":[{"parts":[{"text":"hi"}]}],"generation_config":cfg});
        assert!(request(ClientFormat::Gemini, Format::Chat, &v).is_err());
    }
}

fn gemini_frames(from: Format, upstream: &str, json_stream: bool) -> Vec<Value> {
    if !json_stream {
        return events(&run(from, ClientFormat::Gemini, true, upstream).1);
    }
    let c = Conversation {
        stream: true,
        json_stream: true,
        include_thoughts: true,
        ..Default::default()
    };
    let mut out = Vec::new();
    respond(
        from,
        ClientFormat::Gemini,
        &c,
        &Names::default(),
        upstream.as_bytes(),
        &mut out,
        |_, status, mime, _| {
            assert_eq!(status, 200);
            assert_eq!(mime, "application/json");
            Ok(())
        },
        &mut Seen::default(),
    )
    .unwrap();
    serde_json::from_slice(&out).unwrap()
}

#[test]
fn gemini_null_chat_fragment_precedes_real_arguments() {
    let upstream = r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"lookup","arguments":null}}]}}]}

data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"x\":1}"}}]},"finish_reason":"tool_calls"}]}

data: [DONE]

"#;
    let (status, body) = run(Format::Chat, ClientFormat::Gemini, false, upstream);
    assert_eq!(status, 200, "{body}");
    let whole: Value = serde_json::from_str(&body).unwrap();
    let expected = json!([{"functionCall":{"id":"a","name":"lookup","args":{"x":1}}}]);
    assert_eq!(whole["candidates"][0]["content"]["parts"], expected);
    for json_stream in [false, true] {
        let frames = gemini_frames(Format::Chat, upstream, json_stream);
        assert_eq!(frames[0]["candidates"][0]["content"]["parts"], expected);
    }
}

#[test]
fn gemini_chat_parts_follow_the_first_fragment_of_each_call() {
    let upstream = r#"data: {"choices":[{"delta":{"content":"First"}}]}

data: {"choices":[{"delta":{"tool_calls":[{"index":1,"id":"a","function":{"name":"lookup","arguments":"{\"x\":"}}]}}]}

data: {"choices":[{"delta":{"content":"Next"}}]}

data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"b","function":{"name":"read","arguments":"{}"}}]}}]}

data: {"choices":[{"delta":{"tool_calls":[{"index":1,"function":{"arguments":"1}"}}]}}]}

data: {"choices":[{"delta":{"content":"Last"},"finish_reason":"tool_calls"}]}

data: [DONE]

"#;
    let (status, body) = run(Format::Chat, ClientFormat::Gemini, false, upstream);
    assert_eq!(status, 200, "{body}");
    let whole: Value = serde_json::from_str(&body).unwrap();
    let expected = json!([
        {"text":"First"},
        {"functionCall":{"id":"a","name":"lookup","args":{"x":1}}},
        {"text":"Next"},
        {"functionCall":{"id":"b","name":"read","args":{}}},
        {"text":"Last"}
    ]);
    assert_eq!(whole["candidates"][0]["content"]["parts"], expected);
    for json_stream in [false, true] {
        let frames = gemini_frames(Format::Chat, upstream, json_stream);
        assert_eq!(
            frames[0]["candidates"][0]["content"]["parts"],
            json!([{"text":"First"}])
        );
        let parts: Vec<_> = frames
            .iter()
            .flat_map(|f| f["candidates"][0]["content"]["parts"].as_array().unwrap())
            .collect();
        assert_eq!(json!(parts), expected);
    }
}

#[test]
fn gemini_mixed_blocks_preserve_order_and_validate_before_delivery() {
    let upstream = r#"data: {"type":"message_start","message":{"id":"m1"}}

data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":"First"}}

data: {"type":"content_block_stop","index":0}

data: {"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"a","name":"lookup","input":{}}}

data: {"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{}"}}

data: {"type":"content_block_stop","index":1}

data: {"type":"content_block_start","index":2,"content_block":{"type":"text","text":""}}

data: {"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":"Next"}}

data: {"type":"content_block_stop","index":2}

data: {"type":"content_block_start","index":3,"content_block":{"type":"tool_use","id":"b","name":"read","input":{}}}

data: {"type":"content_block_delta","index":3,"delta":{"type":"input_json_delta","partial_json":"{\"k\":2}"}}

data: {"type":"content_block_stop","index":3}

data: {"type":"message_delta","delta":{"stop_reason":"tool_use"}}

data: {"type":"message_stop"}

"#;
    let (status, body) = run(Format::Messages, ClientFormat::Gemini, false, upstream);
    assert_eq!(status, 200);
    let whole: Value = serde_json::from_str(&body).unwrap();
    let expected = &whole["candidates"][0]["content"]["parts"];
    assert_eq!(expected[1]["functionCall"]["name"], "lookup");
    assert_eq!(expected[2]["text"], "Next");
    for json_stream in [false, true] {
        let frames = gemini_frames(Format::Messages, upstream, json_stream);
        assert_eq!(
            frames[0]["candidates"][0]["content"]["parts"],
            json!([{"text":"First"}])
        );
        let parts: Vec<_> = frames
            .iter()
            .flat_map(|f| f["candidates"][0]["content"]["parts"].as_array().unwrap())
            .collect();
        assert_eq!(json!(parts), *expected);
        let invalid = upstream.replace(r#"{\"k\":2}"#, "{");
        let frames = gemini_frames(Format::Messages, &invalid, json_stream);
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[1]["error"]["code"], 502);
    }
}

#[test]
fn gemini_json_stream_closes_on_interruption_and_invalid_tool_arguments() {
    for input in [
        "",
        r#"data: {"choices":[{"delta":{"content":"hi"}}]}

"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"f","arguments":"[]"}}]},"finish_reason":"tool_calls"}]}

"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"f","arguments":42}}]},"finish_reason":"tool_calls"}]}

"#,
    ] {
        let frames = gemini_frames(Format::Chat, input, true);
        assert_eq!(frames.last().unwrap()["error"]["code"], 502);
        assert!(!json!(frames).to_string().contains("functionCall"));
    }
}

#[test]
fn gemini_nullable_parameters_allow_null_in_nested_schemas() {
    let v = json!({"contents":[{"parts":[{"text":"check"}]}],
    "tools":[{"functionDeclarations":[{"name":"read","parameters":{"type":"OBJECT","properties":{
        "nullable":{"type":"STRING","nullable":true},
        "list":{"type":"ARRAY","items":{"type":"INTEGER","nullable":true}},
        "option":{"type":"STRING","enum":["a","b"],"nullable":true},
        "other":{"any_of":[{"type":"NUMBER"},{"type":"BOOLEAN"}],"nullable":true},
        "required":{"type":"BOOLEAN","nullable":false}
    }}}]}]});
    let (b, _, _) = request(ClientFormat::Gemini, Format::Chat, &v).unwrap();
    let props = &b["tools"][0]["function"]["parameters"]["properties"];
    assert_eq!(props["nullable"], json!({"type":["string","null"]}));
    assert_eq!(props["list"]["items"], json!({"type":["integer","null"]}));
    assert_eq!(
        props["option"],
        json!({"type":["string","null"],"enum":["a","b",null]})
    );
    assert_eq!(
        props["other"]["anyOf"],
        json!([{"type":"number"},{"type":"boolean"},{"type":"null"}])
    );
    assert_eq!(props["required"], json!({"type":"boolean"}));
}

#[test]
fn gemini_pending_results_match_by_name_in_order_after_explicit_matches() {
    let v = json!({"contents":[
        {"role":"model","parts":[
            {"functionCall":{"name":"f","id":"a"}},
            {"functionCall":{"name":"f","id":"b"}},
            {"functionCall":{"name":"g","id":"c"}},
            {"functionCall":{"name":"f","id":"d"}}
        ]},
        {"parts":[
            {"functionResponse":{"name":"f","id":"b","response":{}}},
            {"functionResponse":{"name":"g","response":{}}},
            {"functionResponse":{"name":"f","response":{}}},
            {"functionResponse":{"name":"f","response":{}}}
        ]}
    ]});
    let c = parse::parse(ClientFormat::Gemini, &v).unwrap();
    let ids: Vec<_> = c.turns[1]
        .parts
        .iter()
        .map(|p| match p {
            Part::ToolResult { id, .. } => id.as_str(),
            _ => panic!(),
        })
        .collect();
    assert_eq!(ids, ["b", "c", "a", "d"]);
    let mut repeated = v;
    repeated["contents"][1]["parts"][3]["functionResponse"]["id"] = json!("a");
    assert!(parse::parse(ClientFormat::Gemini, &repeated).is_err());
}

#[test]
fn gemini_array_bounds_are_integers_in_nested_tool_parameters() {
    let v = json!({"contents":[{"parts":[{"text":"check"}]}],
    "tools":[{"functionDeclarations":[{"name":"read","parameters":{"type":"OBJECT","properties":{
        "items":{"type":"ARRAY","minItems":"1","maxItems":4,"items":{"type":"ARRAY","min_items":0,"max_items":"2"}},
        "choice":{"anyOf":[{"type":"ARRAY","maxItems":"3"}]}
    }}}]}]});
    let (b, _, _) = request(ClientFormat::Gemini, Format::Responses, &v).unwrap();
    let props = &b["tools"][0]["parameters"]["properties"];
    assert_eq!(
        props["items"],
        json!({"type":"array","minItems":1,"maxItems":4,"items":{"type":"array","minItems":0,"maxItems":2}})
    );
    assert_eq!(props["choice"]["anyOf"][0]["maxItems"], 3);
    for bad in [
        json!("-1"),
        json!(-1),
        json!(1.5),
        json!("invalid"),
        json!(2_f64.powi(64)),
    ] {
        let mut bad_request = v.clone();
        bad_request["tools"][0]["functionDeclarations"][0]["parameters"]["properties"]["items"]["minItems"] =
            bad;
        assert!(request(ClientFormat::Gemini, Format::Chat, &bad_request).is_err());
    }
}

#[test]
fn gemini_checks_both_array_bound_spellings() {
    for (name, alias) in [("minItems", "min_items"), ("maxItems", "max_items")] {
        let mut v = json!({"contents":[{"parts":[{"text":"check"}]}],
            "tools":[{"functionDeclarations":[{"name":"read","parameters":{"type":"OBJECT",
                "properties":{"xs":{"type":"ARRAY",name:2,alias:-1}}}}]}]});
        assert!(request(ClientFormat::Gemini, Format::Chat, &v).is_err());
        for valid in [json!("2"), json!(3)] {
            v["tools"][0]["functionDeclarations"][0]["parameters"]["properties"]["xs"][alias] =
                valid;
            let (body, _, _) = request(ClientFormat::Gemini, Format::Chat, &v).unwrap();
            let xs = &body["tools"][0]["function"]["parameters"]["properties"]["xs"];
            assert_eq!(xs, &json!({"type":"array",name:2}));
        }
    }
}

#[test]
fn gemini_json_schema_accepts_integer_valued_floats() {
    let v = json!({"contents":[{"parts":[{"text":"check"}]}],
    "tools":[{"functionDeclarations":[{"name":"read","parametersJsonSchema":{
        "type":"object","properties":{"xs":{"type":"array","minItems":1.0,"maxItems":4.0}}
    }}]}]});
    let (b, _, _) = request(ClientFormat::Gemini, Format::Chat, &v).unwrap();
    let xs = &b["tools"][0]["function"]["parameters"]["properties"]["xs"];
    assert_eq!(xs, &json!({"type":"array","minItems":1,"maxItems":4}));
}

#[test]
fn gemini_bounds_keep_exact_decimal_values_from_the_wire() {
    let parse_bound = |literal: &str| {
        let raw = r#"{"contents":[{"parts":[{"text":"check"}]}],
            "tools":[{"functionDeclarations":[{"name":"read","parametersJsonSchema":{
                "type":"object","properties":{"xs":{"type":"array","maxItems":BOUND}}
            }}]}]}"#
            .replace("BOUND", literal);
        let v = serde_json::from_slice(raw.as_bytes()).unwrap();
        request(ClientFormat::Gemini, Format::Chat, &v).map(|(body, _, _)| {
            body["tools"][0]["function"]["parameters"]["properties"]["xs"]["maxItems"].clone()
        })
    };
    for (literal, expected) in [
        ("9007199254740993.0", 9_007_199_254_740_993_u64),
        ("18446744073709551615.0", u64::MAX),
        ("1.84467440737095516150e19", u64::MAX),
        ("12000.00E-3", 12),
        ("0.012e+3", 12),
        ("1e3", 1000),
        ("-0.0", 0),
        ("0e9999999999999999999999", 0),
    ] {
        assert_eq!(parse_bound(literal).unwrap(), json!(expected), "{literal}");
    }
    for literal in [
        "1.00000000000000001",
        "18446744073709551616.0",
        "1.1e-1",
        "-1.0",
        "-1e-9999",
        "1e999999999999999999999",
        "1e-999999999999999999999",
    ] {
        assert!(parse_bound(literal).is_err(), "{literal}");
    }
}

#[test]
fn gemini_validated_is_never_downgraded_to_auto() {
    let mut v = json!({"contents":[{"parts":[{"text":"check"}]}],
        "tools":[{"functionDeclarations":[{"name":"f","parameters":{"type":"OBJECT","required":["x"],"properties":{"x":{"type":"INTEGER"}}}},{"name":"g"}]}]});
    for target in [Format::Chat, Format::Responses, Format::Messages] {
        for cfg in [
            json!({"mode":"VALIDATED","allowedFunctionNames":["f"]}),
            json!({"mode":"VALIDATED"}),
        ] {
            v["toolConfig"] = json!({"functionCallingConfig":cfg});
            let err = request(ClientFormat::Gemini, target, &v).unwrap_err();
            assert!(err.to_string().contains("VALIDATED"));
        }
        v["toolConfig"] = json!({"functionCallingConfig":{"mode":"AUTO"}});
        let (_, _, c) = request(ClientFormat::Gemini, target, &v).unwrap();
        assert_eq!(c.tool_choice, Some(ToolChoice::Auto));
        assert_eq!(c.tools.len(), 2);
        v["toolConfig"] =
            json!({"functionCallingConfig":{"mode":"ANY","allowedFunctionNames":["f"]}});
        let (_, _, c) = request(ClientFormat::Gemini, target, &v).unwrap();
        assert_eq!(c.tools.len(), 1);
        assert_eq!(c.tool_choice, Some(ToolChoice::Named("f".into())));
    }
}
