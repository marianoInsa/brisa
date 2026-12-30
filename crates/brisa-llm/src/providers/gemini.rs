//! Adaptador nativo para Google Gemini (`streamGenerateContent?alt=sse`, `DP-015`).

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

/// Adaptador nativo Google Gemini sobre `HttpPool`.
#[derive(Clone)]
pub struct GeminiProvider {
    config: ProviderConfig,
    pool: HttpPool,
}

impl GeminiProvider {
    pub fn new(config: ProviderConfig, pool: HttpPool) -> Self {
        Self { config, pool }
    }

    fn build_headers(&self) -> Result<BTreeMap<String, String>, LlmError> {
        let mut headers = self.config.extra_headers.clone();
        // La API key se envía únicamente por header HTTP, nunca en la URL (`RNF-008`).
        headers.insert(
            "x-goog-api-key".to_string(),
            require_api_key(&self.config)?.to_string(),
        );
        Ok(headers)
    }

    fn model_name<'a>(&'a self, req: &'a CanonicalRequest) -> &'a str {
        if req.model.is_empty() {
            &self.config.default_model
        } else {
            &req.model
        }
    }
}

fn encode_gemini_message(msg: &CanonicalMessage) -> Option<Value> {
    if msg.role == Role::System {
        return None;
    }
    let role = match msg.role {
        Role::Assistant => "model",
        Role::User | Role::Tool | Role::System => "user",
    };

    let mut parts = Vec::new();
    for block in &msg.blocks {
        match block {
            ContentBlock::Text { text } => parts.push(json!({ "text": text })),
            ContentBlock::ToolUse { name, input, .. } => {
                let args = canonicalize_json(&Value::Object(
                    input.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                ));
                parts.push(json!({
                    "functionCall": { "name": name, "args": args }
                }));
            }
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                ..
            } => {
                parts.push(json!({
                    "functionResponse": {
                        "name": tool_use_id,
                        "response": { "content": content }
                    }
                }));
            }
            ContentBlock::Thinking { .. } => {}
        }
    }

    if parts.is_empty() {
        None
    } else {
        Some(json!({ "role": role, "parts": parts }))
    }
}

impl LlmProvider for GeminiProvider {
    fn provider_id(&self) -> &str {
        &self.config.provider_id
    }

    fn family(&self) -> ProviderFamily {
        ProviderFamily::Gemini
    }

    fn build_request_body(&self, req: &CanonicalRequest) -> Result<String, LlmError> {
        let mut root = serde_json::Map::new();

        if !req.system_prompt.is_empty() {
            root.insert(
                "systemInstruction".to_string(),
                json!({ "parts": [{ "text": req.system_prompt }] }),
            );
        }

        let contents: Vec<Value> = req
            .all_messages()
            .filter_map(encode_gemini_message)
            .collect();
        root.insert("contents".to_string(), Value::Array(contents));

        if !req.tools.is_empty() {
            let mut tools = req.tools.clone();
            tools.sort_by(|a, b| a.name.cmp(&b.name));
            let declarations: Vec<Value> = tools
                .into_iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "parameters": canonicalize_json(&t.input_schema),
                    })
                })
                .collect();
            root.insert(
                "tools".to_string(),
                json!([{ "functionDeclarations": declarations }]),
            );
        }

        let thinking_budget = match req.reasoning {
            ReasoningEffort::Fast => 0,
            ReasoningEffort::Medium => 2048,
            ReasoningEffort::High => 8192,
        };

        let mut gen_cfg = serde_json::Map::new();
        gen_cfg.insert("maxOutputTokens".to_string(), json!(req.max_tokens));
        if let Some(temp) = req.temperature {
            gen_cfg.insert("temperature".to_string(), json!(temp));
        }
        gen_cfg.insert(
            "thinkingConfig".to_string(),
            json!({ "thinkingBudget": thinking_budget }),
        );
        root.insert("generationConfig".to_string(), Value::Object(gen_cfg));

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
            let model = self.model_name(req);
            let url = format!(
                "{}/v1beta/models/{model}:streamGenerateContent?alt=sse",
                self.config.trimmed_base_url()
            );

            let mut call_seq = 0usize;
            let mut emitted_done = false;

            let (status, quota, attempts, cancelled) = self
                .pool
                .stream_sse_post(
                    &url,
                    &headers,
                    body_json,
                    ProviderFamily::Gemini,
                    &self.config.provider_id,
                    cancel,
                    |ev| {
                        let parsed: Value = match serde_json::from_str(&ev.data) {
                            Ok(v) => v,
                            Err(_) => return Ok(()),
                        };

                        if let Some(parts) = parsed
                            .pointer("/candidates/0/content/parts")
                            .and_then(Value::as_array)
                        {
                            for part in parts {
                                let is_thought = part
                                    .get("thought")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false);
                                if let Some(text) = part.get("text").and_then(Value::as_str) {
                                    if is_thought {
                                        send_stream_event(
                                            &tx,
                                            StreamEvent::ThinkingDelta {
                                                text: text.to_string(),
                                                signature: None,
                                            },
                                        );
                                    } else {
                                        send_stream_event(
                                            &tx,
                                            StreamEvent::TextDelta(text.to_string()),
                                        );
                                    }
                                }
                                if let Some(fc) = part.get("functionCall") {
                                    call_seq += 1;
                                    let id = format!("gem-call-{call_seq}");
                                    let name = fc
                                        .get("name")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string();
                                    let args = fc
                                        .get("args")
                                        .map(canonicalize_json)
                                        .unwrap_or_else(|| json!({}));
                                    let partial_json = to_deterministic_json(&args)
                                        .unwrap_or_else(|_| "{}".into());
                                    send_stream_event(
                                        &tx,
                                        StreamEvent::ToolUseStart {
                                            id: id.clone(),
                                            name,
                                        },
                                    );
                                    send_stream_event(
                                        &tx,
                                        StreamEvent::ToolUseInputDelta {
                                            id: id.clone(),
                                            partial_json,
                                        },
                                    );
                                    send_stream_event(&tx, StreamEvent::ToolUseDone { id });
                                }
                            }
                        }

                        if let Some(u) = parsed.get("usageMetadata") {
                            let usage = TokenUsage {
                                input_tokens: u
                                    .get("promptTokenCount")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(0),
                                output_tokens: u
                                    .get("candidatesTokenCount")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(0),
                                cache_read_tokens: u
                                    .get("cachedContentTokenCount")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(0),
                                cache_write_tokens: 0,
                            };
                            send_stream_event(&tx, StreamEvent::Usage(usage));
                        }

                        if let Some(reason) = parsed
                            .pointer("/candidates/0/finishReason")
                            .and_then(Value::as_str)
                        {
                            let stop = match reason {
                                "STOP" => StopReason::EndTurn,
                                "MAX_TOKENS" => StopReason::MaxTokens,
                                other => StopReason::Other(other.to_string()),
                            };
                            send_stream_event(&tx, StreamEvent::Done(stop));
                            emitted_done = true;
                        }

                        Ok(())
                    },
                )
                .await?;

            if let Some(ref q) = quota {
                send_stream_event(&tx, StreamEvent::Quota(q.clone()));
            }
            if cancelled && !emitted_done {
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
