//! Adaptador nativo para Anthropic Messages API (`/v1/messages` + `cache_control`, `DP-015`).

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

const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Adaptador nativo Anthropic sobre `HttpPool`.
#[derive(Clone)]
pub struct AnthropicProvider {
    config: ProviderConfig,
    pool: HttpPool,
}

impl AnthropicProvider {
    pub fn new(config: ProviderConfig, pool: HttpPool) -> Self {
        Self { config, pool }
    }

    fn build_headers(&self) -> Result<BTreeMap<String, String>, LlmError> {
        let mut headers = self.config.extra_headers.clone();
        headers.insert(
            "x-api-key".to_string(),
            require_api_key(&self.config)?.to_string(),
        );
        headers.insert(
            "anthropic-version".to_string(),
            ANTHROPIC_VERSION.to_string(),
        );
        Ok(headers)
    }

    fn encode_messages(req: &CanonicalRequest) -> Vec<Value> {
        let stable_len = req.stable_messages.len();
        req.all_messages()
            .enumerate()
            .filter_map(|(idx, msg)| {
                if msg.role == Role::System {
                    return None;
                }
                let is_cache_breakpoint = stable_len > 0 && idx + 1 == stable_len;
                Some(encode_message(msg, is_cache_breakpoint))
            })
            .collect()
    }
}

fn encode_message(msg: &CanonicalMessage, cache_breakpoint: bool) -> Value {
    let role = match msg.role {
        Role::Assistant => "assistant",
        Role::User | Role::Tool | Role::System => "user",
    };

    let total_blocks = msg.blocks.len();
    let mut blocks = Vec::with_capacity(total_blocks);

    for (idx, block) in msg.blocks.iter().enumerate() {
        let mut obj = match block {
            ContentBlock::Text { text } => json!({ "type": "text", "text": text }),
            ContentBlock::Thinking {
                text,
                signature,
                family,
            } => {
                if *family == ProviderFamily::Anthropic {
                    let mut map = serde_json::Map::new();
                    map.insert("type".to_string(), json!("thinking"));
                    map.insert("thinking".to_string(), json!(text));
                    if let Some(sig) = signature {
                        map.insert("signature".to_string(), json!(sig));
                    }
                    Value::Object(map)
                } else {
                    json!({ "type": "text", "text": text })
                }
            }
            ContentBlock::ToolUse { id, name, input } => json!({
                "type": "tool_use",
                "id": id,
                "name": name,
                "input": canonicalize_json(&Value::Object(
                    input.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
                )),
            }),
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            } => json!({
                "type": "tool_result",
                "tool_use_id": tool_use_id,
                "content": content,
                "is_error": is_error,
            }),
        };

        if cache_breakpoint && idx + 1 == total_blocks {
            if let Value::Object(ref mut map) = obj {
                map.insert("cache_control".to_string(), json!({ "type": "ephemeral" }));
            }
        }
        blocks.push(obj);
    }

    json!({
        "role": role,
        "content": blocks,
    })
}

impl LlmProvider for AnthropicProvider {
    fn provider_id(&self) -> &str {
        &self.config.provider_id
    }

    fn family(&self) -> ProviderFamily {
        ProviderFamily::Anthropic
    }

    fn build_request_body(&self, req: &CanonicalRequest) -> Result<String, LlmError> {
        let model = if req.model.is_empty() {
            &self.config.default_model
        } else {
            &req.model
        };

        let mut root = serde_json::Map::new();
        root.insert("model".to_string(), json!(model));
        root.insert("max_tokens".to_string(), json!(req.max_tokens));
        root.insert("stream".to_string(), json!(true));

        if let Some(temp) = req.temperature {
            root.insert("temperature".to_string(), json!(temp));
        }

        if !req.system_prompt.is_empty() {
            root.insert(
                "system".to_string(),
                json!([{
                    "type": "text",
                    "text": req.system_prompt,
                    "cache_control": { "type": "ephemeral" }
                }]),
            );
        }

        if !req.tools.is_empty() {
            let mut tools = req.tools.clone();
            tools.sort_by(|a, b| a.name.cmp(&b.name));
            let encoded_tools: Vec<Value> = tools
                .into_iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": canonicalize_json(&t.input_schema),
                    })
                })
                .collect();
            root.insert("tools".to_string(), Value::Array(encoded_tools));
        }

        match req.reasoning {
            ReasoningEffort::Fast => {}
            ReasoningEffort::Medium => {
                root.insert(
                    "thinking".to_string(),
                    json!({ "type": "enabled", "budget_tokens": 2048 }),
                );
            }
            ReasoningEffort::High => {
                root.insert(
                    "thinking".to_string(),
                    json!({ "type": "enabled", "budget_tokens": 8192 }),
                );
            }
        }

        root.insert(
            "messages".to_string(),
            Value::Array(Self::encode_messages(req)),
        );

        to_deterministic_json(&Value::Object(root))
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
            let url = format!("{}/v1/messages", self.config.trimmed_base_url());

            let mut active_tools: BTreeMap<usize, String> = BTreeMap::new();
            let mut usage = TokenUsage::default();

            let (status, quota, attempts, cancelled) = self
                .pool
                .stream_sse_post(
                    &url,
                    &headers,
                    body_json,
                    ProviderFamily::Anthropic,
                    &self.config.provider_id,
                    cancel,
                    |ev| {
                        let parsed: Value = match serde_json::from_str(&ev.data) {
                            Ok(v) => v,
                            Err(_) => return Ok(()),
                        };
                        let ev_type = ev
                            .event
                            .as_deref()
                            .or_else(|| parsed.get("type").and_then(Value::as_str))
                            .unwrap_or("");

                        match ev_type {
                            "message_start" => {
                                if let Some(u) = parsed.pointer("/message/usage") {
                                    apply_anthropic_usage(u, &mut usage);
                                }
                            }
                            "content_block_start" => {
                                let idx = parsed.get("index").and_then(Value::as_u64).unwrap_or(0)
                                    as usize;
                                if let Some(cb) = parsed.get("content_block") {
                                    if cb.get("type").and_then(Value::as_str) == Some("tool_use") {
                                        let id = cb
                                            .get("id")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_string();
                                        let name = cb
                                            .get("name")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_string();
                                        active_tools.insert(idx, id.clone());
                                        send_stream_event(
                                            &tx,
                                            StreamEvent::ToolUseStart { id, name },
                                        );
                                    }
                                }
                            }
                            "content_block_delta" => {
                                let idx = parsed.get("index").and_then(Value::as_u64).unwrap_or(0)
                                    as usize;
                                if let Some(delta) = parsed.get("delta") {
                                    match delta.get("type").and_then(Value::as_str).unwrap_or("") {
                                        "text_delta" => {
                                            if let Some(t) =
                                                delta.get("text").and_then(Value::as_str)
                                            {
                                                send_stream_event(
                                                    &tx,
                                                    StreamEvent::TextDelta(t.to_string()),
                                                );
                                            }
                                        }
                                        "thinking_delta" => {
                                            if let Some(t) =
                                                delta.get("thinking").and_then(Value::as_str)
                                            {
                                                send_stream_event(
                                                    &tx,
                                                    StreamEvent::ThinkingDelta {
                                                        text: t.to_string(),
                                                        signature: None,
                                                    },
                                                );
                                            }
                                        }
                                        "signature_delta" => {
                                            if let Some(sig) =
                                                delta.get("signature").and_then(Value::as_str)
                                            {
                                                send_stream_event(
                                                    &tx,
                                                    StreamEvent::ThinkingDelta {
                                                        text: String::new(),
                                                        signature: Some(sig.to_string()),
                                                    },
                                                );
                                            }
                                        }
                                        "input_json_delta" => {
                                            if let (Some(id), Some(partial)) = (
                                                active_tools.get(&idx),
                                                delta.get("partial_json").and_then(Value::as_str),
                                            ) {
                                                send_stream_event(
                                                    &tx,
                                                    StreamEvent::ToolUseInputDelta {
                                                        id: id.clone(),
                                                        partial_json: partial.to_string(),
                                                    },
                                                );
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            "content_block_stop" => {
                                let idx = parsed.get("index").and_then(Value::as_u64).unwrap_or(0)
                                    as usize;
                                if let Some(id) = active_tools.remove(&idx) {
                                    send_stream_event(&tx, StreamEvent::ToolUseDone { id });
                                }
                            }
                            "message_delta" => {
                                if let Some(u) = parsed.get("usage") {
                                    apply_anthropic_usage(u, &mut usage);
                                }
                                if let Some(reason) =
                                    parsed.pointer("/delta/stop_reason").and_then(Value::as_str)
                                {
                                    send_stream_event(&tx, StreamEvent::Usage(usage));
                                    send_stream_event(
                                        &tx,
                                        StreamEvent::Done(map_anthropic_stop(reason)),
                                    );
                                }
                            }
                            "message_stop" => {
                                send_stream_event(&tx, StreamEvent::Usage(usage));
                            }
                            _ => {}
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

fn apply_anthropic_usage(u: &Value, usage: &mut TokenUsage) {
    if let Some(v) = u.get("input_tokens").and_then(Value::as_u64) {
        usage.input_tokens = v;
    }
    if let Some(v) = u.get("output_tokens").and_then(Value::as_u64) {
        usage.output_tokens = v;
    }
    if let Some(v) = u.get("cache_read_input_tokens").and_then(Value::as_u64) {
        usage.cache_read_tokens = v;
    }
    if let Some(v) = u.get("cache_creation_input_tokens").and_then(Value::as_u64) {
        usage.cache_write_tokens = v;
    }
}

fn map_anthropic_stop(reason: &str) -> StopReason {
    match reason {
        "end_turn" => StopReason::EndTurn,
        "tool_use" => StopReason::ToolUse,
        "max_tokens" => StopReason::MaxTokens,
        other => StopReason::Other(other.to_string()),
    }
}
