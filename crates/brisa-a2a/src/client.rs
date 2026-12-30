//! Cliente A2A v1.0+ con descubrimiento anti-SSRF, streaming SSE y aislamiento de credenciales (`KB-021`, `RNF-008`, `RNF-015`).

use crate::card::AgentCard;
use crate::error::A2aError;
use crate::jsonrpc::{
    JsonRpcRequest, JsonRpcResponse, SendMessageParams, TaskIdParams, TaskStatusView,
    TaskStreamEvent, MAX_A2A_PAYLOAD_BYTES, METHOD_MESSAGE_SEND, METHOD_MESSAGE_STREAM,
    METHOD_TASKS_CANCEL, METHOD_TASKS_GET, METHOD_TASKS_RESUBSCRIBE,
};
use crate::security::{validate_card_interfaces, A2aAuthToken, CallChain, SsrfPolicy};
use crate::sse::{A2aSseParser, SseLimits};
use crate::transport::{get_with_ssrf_guard, insert_header, post_jsonrpc, A2aEndpoint};
use bytes::Bytes;
use http::HeaderMap;
use http_body_util::BodyExt;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone)]
pub struct A2aClient {
    auth_token: A2aAuthToken,
    ssrf_policy: SsrfPolicy,
    sse_limits: SseLimits,
    next_id: std::sync::Arc<AtomicU64>,
}

impl A2aClient {
    pub fn new(auth_token: A2aAuthToken, ssrf_policy: SsrfPolicy) -> Self {
        Self {
            auth_token,
            ssrf_policy,
            sse_limits: SseLimits::default(),
            next_id: std::sync::Arc::new(AtomicU64::new(1)),
        }
    }

    pub fn with_sse_limits(mut self, limits: SseLimits) -> Self {
        self.sse_limits = limits;
        self
    }

    /// Descubre una `AgentCard` remota o local aplicando validación anti-SSRF y validando `supportedInterfaces`.
    pub async fn fetch_agent_card(&self, endpoint: &A2aEndpoint) -> Result<AgentCard, A2aError> {
        let headers = HeaderMap::new();
        let resp = get_with_ssrf_guard(
            endpoint,
            "/.well-known/agent-card.json",
            &headers,
            &self.ssrf_policy,
        )
        .await?;

        if !resp.status().is_success() {
            return Err(A2aError::Transport(format!(
                "HTTP {} al consultar Agent Card",
                resp.status()
            )));
        }

        let body = read_incoming_bounded(resp.into_body(), MAX_A2A_PAYLOAD_BYTES).await?;
        let card: AgentCard = serde_json::from_slice(&body)?;
        let effective_policy = match endpoint {
            A2aEndpoint::RemoteHttps(_) => SsrfPolicy::strict(),
            _ => self.ssrf_policy,
        };
        validate_card_interfaces(&card, &effective_policy)?;
        Ok(card)
    }

    /// Resuelve un endpoint ejecutable desde una `AgentCard` ya validada contra anti-SSRF.
    pub fn resolve_card_endpoint(&self, card: &AgentCard) -> Result<A2aEndpoint, A2aError> {
        validate_card_interfaces(card, &self.ssrf_policy)?;
        let first = card
            .supported_interfaces
            .first()
            .ok_or_else(|| A2aError::InvalidRequest("AgentCard sin interfaces".into()))?;
        A2aEndpoint::from_interface_url(&first.url, &self.ssrf_policy)
    }

    pub async fn send_message(
        &self,
        endpoint: &A2aEndpoint,
        params: SendMessageParams,
        call_chain: Option<&CallChain>,
    ) -> Result<TaskStatusView, A2aError> {
        self.rpc_call_status(
            endpoint,
            METHOD_MESSAGE_SEND,
            serde_json::to_value(params)?,
            call_chain,
        )
        .await
    }

    pub async fn get_task(
        &self,
        endpoint: &A2aEndpoint,
        task_id: impl Into<String>,
        call_chain: Option<&CallChain>,
    ) -> Result<TaskStatusView, A2aError> {
        let params = TaskIdParams {
            id: task_id.into(),
            last_event_id: None,
        };
        self.rpc_call_status(
            endpoint,
            METHOD_TASKS_GET,
            serde_json::to_value(params)?,
            call_chain,
        )
        .await
    }

    pub async fn cancel_task(
        &self,
        endpoint: &A2aEndpoint,
        task_id: impl Into<String>,
        call_chain: Option<&CallChain>,
    ) -> Result<TaskStatusView, A2aError> {
        let params = TaskIdParams {
            id: task_id.into(),
            last_event_id: None,
        };
        self.rpc_call_status(
            endpoint,
            METHOD_TASKS_CANCEL,
            serde_json::to_value(params)?,
            call_chain,
        )
        .await
    }

    pub async fn stream_message<F>(
        &self,
        endpoint: &A2aEndpoint,
        params: SendMessageParams,
        call_chain: Option<&CallChain>,
        on_event: F,
    ) -> Result<(), A2aError>
    where
        F: FnMut(Option<u64>, TaskStreamEvent) -> Result<(), A2aError>,
    {
        self.rpc_call_stream(
            endpoint,
            METHOD_MESSAGE_STREAM,
            serde_json::to_value(params)?,
            call_chain,
            on_event,
        )
        .await
    }

    pub async fn resubscribe_task<F>(
        &self,
        endpoint: &A2aEndpoint,
        task_id: impl Into<String>,
        last_event_id: Option<u64>,
        call_chain: Option<&CallChain>,
        on_event: F,
    ) -> Result<(), A2aError>
    where
        F: FnMut(Option<u64>, TaskStreamEvent) -> Result<(), A2aError>,
    {
        let params = TaskIdParams {
            id: task_id.into(),
            last_event_id,
        };
        self.rpc_call_stream(
            endpoint,
            METHOD_TASKS_RESUBSCRIBE,
            serde_json::to_value(params)?,
            call_chain,
            on_event,
        )
        .await
    }

    fn build_auth_headers(&self, call_chain: Option<&CallChain>) -> Result<HeaderMap, A2aError> {
        // RNF-008: Solo cabeceras explícitas A2A; nunca API keys LLM del entorno.
        let mut headers = HeaderMap::new();
        insert_header(
            &mut headers,
            "authorization",
            &format!("Bearer {}", self.auth_token.expose()),
        )?;
        if let Some(cc) = call_chain {
            insert_header(&mut headers, "x-brisa-call-chain", &cc.to_header_value()?)?;
        }
        Ok(headers)
    }

    async fn rpc_call_status(
        &self,
        endpoint: &A2aEndpoint,
        method: &str,
        params: Value,
        call_chain: Option<&CallChain>,
    ) -> Result<TaskStatusView, A2aError> {
        let req_id = Value::from(self.next_id.fetch_add(1, Ordering::Relaxed));
        let rpc_req = JsonRpcRequest::new(req_id, method, params);
        let body = Bytes::from(serde_json::to_vec(&rpc_req)?);
        let headers = self.build_auth_headers(call_chain)?;
        let resp = post_jsonrpc(endpoint, "/a2a", &headers, body, &self.ssrf_policy).await?;

        let status = resp.status();
        let raw = read_incoming_bounded(resp.into_body(), MAX_A2A_PAYLOAD_BYTES).await?;
        let rpc_resp: JsonRpcResponse = serde_json::from_slice(&raw)?;

        if let Some(err) = rpc_resp.error {
            return Err(match err.code {
                crate::jsonrpc::JsonRpcError::UNAUTHORIZED => A2aError::Unauthorized(err.message),
                crate::jsonrpc::JsonRpcError::TASK_NOT_FOUND => A2aError::TaskNotFound(err.message),
                crate::jsonrpc::JsonRpcError::DEPTH_OR_CYCLE => A2aError::DepthOrCycle(err.message),
                crate::jsonrpc::JsonRpcError::PAYLOAD_TOO_LARGE => {
                    A2aError::PayloadTooLarge(err.message)
                }
                _ => A2aError::InvalidRequest(err.message),
            });
        }
        if !status.is_success() {
            return Err(A2aError::Transport(format!("HTTP {status}")));
        }
        let result = rpc_resp
            .result
            .ok_or_else(|| A2aError::InvalidRequest("respuesta JSON-RPC sin result".into()))?;
        Ok(serde_json::from_value(result)?)
    }

    async fn rpc_call_stream<F>(
        &self,
        endpoint: &A2aEndpoint,
        method: &str,
        params: Value,
        call_chain: Option<&CallChain>,
        mut on_event: F,
    ) -> Result<(), A2aError>
    where
        F: FnMut(Option<u64>, TaskStreamEvent) -> Result<(), A2aError>,
    {
        let req_id = Value::from(self.next_id.fetch_add(1, Ordering::Relaxed));
        let rpc_req = JsonRpcRequest::new(req_id, method, params);
        let body = Bytes::from(serde_json::to_vec(&rpc_req)?);
        let headers = self.build_auth_headers(call_chain)?;
        let resp = post_jsonrpc(endpoint, "/a2a", &headers, body, &self.ssrf_policy).await?;

        let status = resp.status();
        if !status.is_success() {
            let raw = read_incoming_bounded(resp.into_body(), MAX_A2A_PAYLOAD_BYTES).await?;
            if let Ok(rpc_resp) = serde_json::from_slice::<JsonRpcResponse>(&raw) {
                if let Some(err) = rpc_resp.error {
                    return Err(match err.code {
                        crate::jsonrpc::JsonRpcError::UNAUTHORIZED => {
                            A2aError::Unauthorized(err.message)
                        }
                        crate::jsonrpc::JsonRpcError::DEPTH_OR_CYCLE => {
                            A2aError::DepthOrCycle(err.message)
                        }
                        crate::jsonrpc::JsonRpcError::TASK_NOT_FOUND => {
                            A2aError::TaskNotFound(err.message)
                        }
                        _ => A2aError::InvalidRequest(err.message),
                    });
                }
            }
            return Err(A2aError::Transport(format!("HTTP {status} en stream SSE")));
        }

        let mut incoming = resp.into_body();
        let mut parser = A2aSseParser::new(self.sse_limits);
        let deadline = tokio::time::Instant::now() + self.sse_limits.max_task_duration;

        loop {
            let frame_opt = tokio::select! {
                biased;
                _ = tokio::time::sleep_until(deadline) => {
                    return Err(A2aError::StreamLimitExceeded("timeout máximo de tarea SSE excedido".into()));
                }
                res = tokio::time::timeout(self.sse_limits.idle_timeout, incoming.frame()) => {
                    match res {
                        Ok(opt) => opt,
                        Err(_) => return Err(A2aError::StreamLimitExceeded("idle timeout en stream SSE".into())),
                    }
                }
            };

            let Some(frame_res) = frame_opt else {
                break;
            };
            let frame = frame_res.map_err(|e| A2aError::Transport(e.to_string()))?;
            if let Some(chunk) = frame.data_ref() {
                for sse_ev in parser.feed(chunk)? {
                    let ev_id = sse_ev.id.as_deref().and_then(|s| s.parse::<u64>().ok());
                    let parsed: TaskStreamEvent = serde_json::from_str(&sse_ev.data)?;
                    on_event(ev_id, parsed)?;
                }
            }
        }

        if let Some(sse_ev) = parser.finish()? {
            let ev_id = sse_ev.id.as_deref().and_then(|s| s.parse::<u64>().ok());
            let parsed: TaskStreamEvent = serde_json::from_str(&sse_ev.data)?;
            on_event(ev_id, parsed)?;
        }

        Ok(())
    }
}

async fn read_incoming_bounded(
    mut body: hyper::body::Incoming,
    max_bytes: usize,
) -> Result<Bytes, A2aError> {
    let mut buf = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| A2aError::Transport(e.to_string()))?;
        if let Some(chunk) = frame.data_ref() {
            if buf.len().saturating_add(chunk.len()) > max_bytes {
                return Err(A2aError::PayloadTooLarge(format!(
                    "respuesta excede {max_bytes} bytes"
                )));
            }
            buf.extend_from_slice(chunk);
        }
    }
    Ok(Bytes::from(buf))
}
