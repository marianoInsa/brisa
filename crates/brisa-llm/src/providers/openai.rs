//! Adaptador nativo para OpenAI Responses API y Chat Completions API (`DP-015`).

use crate::canonical::{
    CanonicalMessage, CanonicalRequest, ContentBlock, ReasoningEffort, Role, StopReason,
    StreamEvent, TokenUsage,
};
use crate::deterministic::{canonicalize_json, prefix_sha256_hex, to_deterministic_json};
use crate::providers::{
    require_api_key, send_stream_event, BoxFuture, LlmProvider, ProviderConfig, ProviderTurnMeta,
};
use crate::transport::{CancellationSignal, HttpPool};
use crate::{LlmError, ProviderFamily};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use tokio::sync::mpsc;

/// Adaptador nativo OpenAI (Responses + Chat Completions) sobre `HttpPool`.
#[derive(Clone)]
pub struct OpenAiProvider {
    config: ProviderConfig,
    pool: HttpPool,
    require_auth: bool,
}

impl OpenAiProvider {
    pub fn new(config: ProviderConfig, pool: HttpPool) -> Self {
        Self {
            config,
            pool,
            require_auth: true,
        }
    }

    pub(crate) fn new_with_optional_auth(
        config: ProviderConfig,
        pool: HttpPool,
        require_auth: bool,
    ) -> Self {
        Self {
            config,
            pool,
            require_auth,
        }
    }

    fn build_headers(&self) -> Result<BTreeMap<String, String>, LlmError> {
        let mut headers = self.config.extra_headers.clone();
        if self.require_auth {
            let key = require_api_key(&self.config)?;
            headers.insert("authorization".to_string(), format!("Bearer {key}"));
        } else if let Some(key) = self.config.api_key.as_ref().filter(|k| !k.is_empty()) {
            headers.insert(
                "authorization".to_string(),
                format!("Bearer {}", key.expose()),
            );
        }
        Ok(headers)
    }

    pub(crate) fn build_chat_completions_body(
        &self,
        req: &CanonicalRequest,
    ) -> Result<String, LlmError> {
        let model = if req.model.is_empty() {
            &self.config.default_model
        } else {
            &req.model
        };

        let mut root = serde_json::Map::new();
        root.insert("model".to_string(), json!(model));
        root.insert("max_tokens".to_string(), json!(req.max_tokens));
        root.insert("stream".to_string(), json!(true));
        root.insert(
            "stream_options".to_string(),
            json!({ "include_usage": true }),
        );

        if let Some(temp) = req.temperature {
            root.insert("temperature".to_string(), json!(temp));
        }
        if let Some(ref cache_key) = req.prompt_cache_key {
            root.insert("prompt_cache_key".to_string(), json!(cache_key));
        }

        let effort = match req.reasoning {
            ReasoningEffort::Fast => "low",
            ReasoningEffort::Medium => "medium",
            ReasoningEffort::High => "high",
        };
        root.insert("reasoning_effort".to_string(), json!(effort));

        if !req.tools.is_empty() {
            let mut tools = req.tools.clone();
            tools.sort_by(|a, b| a.name.cmp(&b.name));
            let encoded: Vec<Value> = tools
                .into_iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t.name,
                            "description": t.description,
                            "parameters": canonicalize_json(&t.input_schema),
                        }
                    })
                })
                .collect();
            root.insert("tools".to_string(), Value::Array(encoded));
        }

        let mut messages = Vec::new();
        if !req.system_prompt.is_empty() {
            messages.push(json!({ "role": "system", "content": req.system_prompt }));
        }
        for msg in req.all_messages() {
            encode_chat_message(msg, &mut messages);
        }
        root.insert("messages".to_string(), Value::Array(messages));

        to_deterministic_json(&Value::Object(root))
    }

    fn build_responses_body(&self, req: &CanonicalRequest) -> Result<String, LlmError> {
        let model = if req.model.is_empty() {
            &self.config.default_model
        } else {
            &req.model
        };

        let mut root = serde_json::Map::new();
        root.insert("model".to_string(), json!(model));
        root.insert("max_output_tokens".to_string(), json!(req.max_tokens));
        root.insert("stream".to_string(), json!(true));

        if !req.system_prompt.is_empty() {
            root.insert("instructions".to_string(), json!(req.system_prompt));
        }
        if let Some(ref cache_key) = req.prompt_cache_key {
            root.insert("prompt_cache_key".to_string(), json!(cache_key));
        }
        let effort = match req.reasoning {
            ReasoningEffort::Fast => "low",
            ReasoningEffort::Medium => "medium",
            ReasoningEffort::High => "high",
        };
        root.insert("reasoning".to_string(), json!({ "effort": effort }));

        if !req.tools.is_empty() {
            let mut tools = req.tools.clone();
            tools.sort_by(|a, b| a.name.cmp(&b.name));
            let encoded: Vec<Value> = tools
                .into_iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "name": t.name,
                        "description": t.description,
                        "parameters": canonicalize_json(&t.input_schema),
                    })
                })
                .collect();
            root.insert("tools".to_string(), Value::Array(encoded));
        }

        let mut input = Vec::new();
        for msg in req.all_messages() {
            encode_responses_items(msg, &mut input);
        }
        root.insert("input".to_string(), Value::Array(input));

        to_deterministic_json(&Value::Object(root))
    }
}

fn encode_chat_message(msg: &CanonicalMessage, out: &mut Vec<Value>) {
    match msg.role {
        Role::System => {
            let text = collect_text(msg);
            if !text.is_empty() {
                out.push(json!({ "role": "system", "content": text }));
            }
        }
        Role::User => {
            let text = collect_text(msg);
            if !text.is_empty() {
                out.push(json!({ "role": "user", "content": text }));
            }
        }
        Role::Assistant => {
            let text = collect_text(msg);
            let tool_calls: Vec<Value> = msg
                .blocks
                .iter()
                .filter_map(|b| match b {
                    ContentBlock::ToolUse { id, name, input } => {
                        let args = to_deterministic_json(&Value::Object(
                            input.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                        ))
                        .unwrap_or_else(|_| "{}".to_string());
                        Some(json!({
                            "id": id,
                            "type": "function",
                            "function": { "name": name, "arguments": args }
                        }))
                    }
                    _ => None,
                })
                .collect();

            let mut obj = serde_json::Map::new();
            obj.insert("role".to_string(), json!("assistant"));
            if !text.is_empty() {
                obj.insert("content".to_string(), json!(text));
            }
            if !tool_calls.is_empty() {
                obj.insert("tool_calls".to_string(), Value::Array(tool_calls));
            }
            out.push(Value::Object(obj));
        }
        Role::Tool => {
            for block in &msg.blocks {
                if let ContentBlock::ToolResult {
                    tool_use_id,
                    content,
                    ..
                } = block
                {
                    out.push(json!({
                        "role": "tool",
                        "tool_call_id": tool_use_id,
                        "content": content,
                    }));
                }
            }
        }
    }
}

fn encode_responses_items(msg: &CanonicalMessage, out: &mut Vec<Value>) {
    for block in &msg.blocks {
        match block {
            ContentBlock::Text { text } => {
                let role = match msg.role {
                    Role::Assistant => "assistant",
                    Role::System => "system",
                    Role::User | Role::Tool => "user",
                };
                out.push(json!({ "role": role, "content": text }));
            }
            ContentBlock::ToolUse { id, name, input } => {
                let args = to_deterministic_json(&Value::Object(
                    input.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                ))
                .unwrap_or_else(|_| "{}".to_string());
                out.push(json!({
                    "type": "function_call",
                    "call_id": id,
                    "name": name,
                    "arguments": args,
                }));
            }
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                ..
            } => {
                out.push(json!({
                    "type": "function_call_output",
                    "call_id": tool_use_id,
                    "output": content,
                }));
            }
            ContentBlock::Thinking { .. } => {}
        }
    }
}

fn collect_text(msg: &CanonicalMessage) -> String {
    msg.blocks
        .iter()
        .filter_map(|b| match b {
            ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl LlmProvider for OpenAiProvider {
    fn provider_id(&self) -> &str {
        &self.config.provider_id
    }

    fn family(&self) -> ProviderFamily {
        self.config.family
    }

    fn build_request_body(&self, req: &CanonicalRequest) -> Result<String, LlmError> {
        if self.config.openai_use_responses_api {
            self.build_responses_body(req)
        } else {
            self.build_chat_completions_body(req)
        }
    }

    fn stream<'a>(
        &'a self,
        req: &'a CanonicalRequest,
        tx: mpsc::Sender<Result<StreamEvent, LlmError>>,
        cancel: CancellationSignal,
    ) -> BoxFuture<'a, Result<ProviderTurnMeta, LlmError>> {
        Box::pin(async move {
            let headers = self.build_headers()?;
            let body_json = self.build_request_body(req)?;
            let prefix_hash = prefix_sha256_hex(req)?;
            let endpoint = if self.config.openai_use_responses_api {
                "v1/responses"
            } else {
                "v1/chat/completions"
            };
            let url = format!("{}/{endpoint}", self.config.trimmed_base_url());
            let use_responses = self.config.openai_use_responses_api;

            let mut chat_tool_ids: BTreeMap<usize, String> = BTreeMap::new();
            let mut resp_tool_ids: BTreeMap<String, String> = BTreeMap::new();
            let mut emitted_done = false;

            let (status, quota, attempts, cancelled) = self
                .pool
                .stream_sse_post(
                    &url,
                    &headers,
                    body_json,
                    self.config.family,
                    &self.config.provider_id,
                    cancel,
                    |ev| {
                        if ev.data.trim() == "[DONE]" {
                            if !emitted_done {
                                send_stream_event(&tx, StreamEvent::Done(StopReason::EndTurn));
                                emitted_done = true;
                            }
                            return Ok(());
                        }
                        let parsed: Value = match serde_json::from_str(&ev.data) {
                            Ok(v) => v,
                            Err(_) => return Ok(()),
                        };

                        if use_responses {
                            handle_responses_event(
                                ev.event.as_deref(),
                                &parsed,
                                &mut resp_tool_ids,
                                &mut emitted_done,
                                &tx,
                            );
                        } else {
                            handle_chat_event(&parsed, &mut chat_tool_ids, &mut emitted_done, &tx);
                        }
                        Ok(())
                    },
                )
                .await?;

            if let Some(ref q) = quota {
                send_stream_event(&tx, StreamEvent::Quota(q.clone()));
            }
            if cancelled {
                send_stream_event(&tx, StreamEvent::Done(StopReason::Cancelled));
            }

            Ok(ProviderTurnMeta {
                status,
                quota,
                prefix_hash,
                attempts,
                cancelled,
            })
        })
    }
}

fn handle_chat_event(
    parsed: &Value,
    tool_ids: &mut BTreeMap<usize, String>,
    emitted_done: &mut bool,
    tx: &mpsc::Sender<Result<StreamEvent, LlmError>>,
) {
    if let Some(u) = parsed.get("usage") {
        let usage = TokenUsage {
            input_tokens: u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0),
            output_tokens: u
                .get("completion_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            cache_read_tokens: u
                .pointer("/prompt_tokens_details/cached_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            cache_write_tokens: 0,
        };
        send_stream_event(tx, StreamEvent::Usage(usage));
    }

    let Some(choice) = parsed.pointer("/choices/0") else {
        return;
    };

    if let Some(delta) = choice.get("delta") {
        if let Some(text) = delta.get("content").and_then(Value::as_str) {
            send_stream_event(tx, StreamEvent::TextDelta(text.to_string()));
        }
        if let Some(reasoning) = delta.get("reasoning_content").and_then(Value::as_str) {
            send_stream_event(
                tx,
                StreamEvent::ThinkingDelta {
                    text: reasoning.to_string(),
                    signature: None,
                },
            );
        }
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for tc in calls {
                let idx = tc.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                if let Some(id) = tc.get("id").and_then(Value::as_str) {
                    let name = tc
                        .pointer("/function/name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    tool_ids.insert(idx, id.to_string());
                    send_stream_event(
                        tx,
                        StreamEvent::ToolUseStart {
                            id: id.to_string(),
                            name,
                        },
                    );
                }
                if let (Some(id), Some(args)) = (
                    tool_ids.get(&idx),
                    tc.pointer("/function/arguments").and_then(Value::as_str),
                ) {
                    if !args.is_empty() {
                        send_stream_event(
                            tx,
                            StreamEvent::ToolUseInputDelta {
                                id: id.clone(),
                                partial_json: args.to_string(),
                            },
                        );
                    }
                }
            }
        }
    }

    if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
        for id in std::mem::take(tool_ids).into_values() {
            send_stream_event(tx, StreamEvent::ToolUseDone { id });
        }
        let stop = match reason {
            "stop" => StopReason::EndTurn,
            "tool_calls" => StopReason::ToolUse,
            "length" => StopReason::MaxTokens,
            other => StopReason::Other(other.to_string()),
        };
        send_stream_event(tx, StreamEvent::Done(stop));
        *emitted_done = true;
    }
}

fn handle_responses_event(
    event_name: Option<&str>,
    parsed: &Value,
    tool_ids: &mut BTreeMap<String, String>,
    emitted_done: &mut bool,
    tx: &mpsc::Sender<Result<StreamEvent, LlmError>>,
) {
    let ev_type = event_name
        .or_else(|| parsed.get("type").and_then(Value::as_str))
        .unwrap_or("");

    match ev_type {
        "response.output_text.delta" => {
            if let Some(delta) = parsed.get("delta").and_then(Value::as_str) {
                send_stream_event(tx, StreamEvent::TextDelta(delta.to_string()));
            }
        }
        "response.reasoning_summary_text.delta" => {
            if let Some(delta) = parsed.get("delta").and_then(Value::as_str) {
                send_stream_event(
                    tx,
                    StreamEvent::ThinkingDelta {
                        text: delta.to_string(),
                        signature: None,
                    },
                );
            }
        }
        "response.output_item.added" => {
            if let Some(item) = parsed.get("item") {
                if item.get("type").and_then(Value::as_str) == Some("function_call") {
                    let item_id = item
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let call_id = item
                        .get("call_id")
                        .and_then(Value::as_str)
                        .unwrap_or(&item_id)
                        .to_string();
                    let name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    tool_ids.insert(item_id, call_id.clone());
                    send_stream_event(tx, StreamEvent::ToolUseStart { id: call_id, name });
                }
            }
        }
        "response.function_call_arguments.delta" => {
            let item_id = parsed.get("item_id").and_then(Value::as_str).unwrap_or("");
            if let (Some(call_id), Some(delta)) = (
                tool_ids.get(item_id),
                parsed.get("delta").and_then(Value::as_str),
            ) {
                send_stream_event(
                    tx,
                    StreamEvent::ToolUseInputDelta {
                        id: call_id.clone(),
                        partial_json: delta.to_string(),
                    },
                );
            }
        }
        "response.function_call_arguments.done" => {
            let item_id = parsed.get("item_id").and_then(Value::as_str).unwrap_or("");
            if let Some(call_id) = tool_ids.remove(item_id) {
                send_stream_event(tx, StreamEvent::ToolUseDone { id: call_id });
            }
        }
        "response.completed" => {
            if let Some(u) = parsed.pointer("/response/usage") {
                let usage = TokenUsage {
                    input_tokens: u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
                    output_tokens: u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
                    cache_read_tokens: u
                        .pointer("/input_tokens_details/cached_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    cache_write_tokens: 0,
                };
                send_stream_event(tx, StreamEvent::Usage(usage));
            }
            if !*emitted_done {
                send_stream_event(tx, StreamEvent::Done(StopReason::EndTurn));
                *emitted_done = true;
            }
        }
        _ => {}
    }
}
