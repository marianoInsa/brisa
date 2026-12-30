//! Servidor A2A embebido sobre `hyper` 1.x con auth Bearer, streaming SSE y transporte IPC/loopback (`KB-021`, `ADR-006`, `ADR-007`).

use crate::card::AgentCard;
use crate::error::A2aError;
use crate::jsonrpc::{
    parse_jsonrpc_request, A2aArtifact, A2aMethod, JsonRpcError, JsonRpcRequest, JsonRpcResponse,
    SendMessageParams, TaskIdParams, TaskStreamEvent, MAX_A2A_PAYLOAD_BYTES,
};
use crate::security::{A2aAuthToken, CallChain, CallChainKey};
use crate::sse::format_sse_frame;
use crate::task::{SequencedTaskEvent, TaskStore};
use crate::TaskState;
use bytes::Bytes;
use http::{Request, Response, StatusCode};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde_json::Value;
use std::convert::Infallible;
use std::future::Future;
use std::net::SocketAddr;
#[cfg(unix)]
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::{mpsc, watch};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone)]
pub enum A2aBindTarget {
    #[cfg(unix)]
    UnixSocket(PathBuf),
    #[cfg(windows)]
    NamedPipe(String),
    LoopbackTcp(SocketAddr),
}

#[derive(Clone)]
pub struct TaskContext {
    pub task_id: String,
    pub context_id: String,
    pub store: TaskStore,
    pub cancel_rx: watch::Receiver<bool>,
}

impl TaskContext {
    pub async fn set_state(
        &self,
        state: TaskState,
        message: Option<String>,
    ) -> Result<(), A2aError> {
        self.store
            .transition_state(&self.task_id, state, message)
            .await
            .map(|_| ())
    }

    pub async fn add_artifact(&self, artifact: A2aArtifact) -> Result<(), A2aError> {
        self.store.add_artifact(&self.task_id, artifact).await
    }

    pub async fn set_evidence(
        &self,
        evidence: crate::card::EvidenceArtifact,
    ) -> Result<(), A2aError> {
        self.store.set_evidence(&self.task_id, evidence).await
    }

    pub fn is_canceled(&self) -> bool {
        *self.cancel_rx.borrow()
    }
}

pub trait TaskHandler: Send + Sync + 'static {
    fn handle<'a>(
        &'a self,
        ctx: TaskContext,
        params: SendMessageParams,
    ) -> BoxFuture<'a, Result<(), A2aError>>;
}

pub struct A2aServerConfig {
    pub card: AgentCard,
    pub auth_token: A2aAuthToken,
    pub call_chain_key: CallChainKey,
    pub bind: A2aBindTarget,
}

pub struct A2aServerHandle {
    pub endpoint_url: String,
    pub store: TaskStore,
    shutdown_tx: watch::Sender<bool>,
    #[cfg(unix)]
    uds_path: Option<PathBuf>,
    join_handle: Option<tokio::task::JoinHandle<()>>,
}

impl A2aServerHandle {
    pub async fn shutdown(mut self) {
        let _ = self.shutdown_tx.send(true);
        if let Some(jh) = self.join_handle.take() {
            let _ = jh.await;
        }
        #[cfg(unix)]
        if let Some(ref p) = self.uds_path {
            let _ = std::fs::remove_file(p);
        }
    }
}

impl Drop for A2aServerHandle {
    fn drop(&mut self) {
        let _ = self.shutdown_tx.send(true);
        #[cfg(unix)]
        if let Some(ref p) = self.uds_path {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[derive(Clone)]
struct ServerState {
    card_json: Bytes,
    auth_token: A2aAuthToken,
    call_chain_key: CallChainKey,
    store: TaskStore,
    handler: Arc<dyn TaskHandler>,
}

pub async fn start_a2a_server(
    cfg: A2aServerConfig,
    handler: Arc<dyn TaskHandler>,
) -> Result<A2aServerHandle, A2aError> {
    cfg.card.validate()?;
    let card_json = Bytes::from(serde_json::to_vec(&cfg.card)?);
    let store = TaskStore::new();
    let state = ServerState {
        card_json,
        auth_token: cfg.auth_token,
        call_chain_key: cfg.call_chain_key,
        store: store.clone(),
        handler,
    };

    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

    match cfg.bind {
        A2aBindTarget::LoopbackTcp(addr) => {
            if !addr.ip().is_loopback() {
                return Err(A2aError::ForbiddenSsrf(
                    "servidor A2A embebido solo permite loopback en TCP".into(),
                ));
            }
            let listener = tokio::net::TcpListener::bind(addr).await?;
            let bound = listener.local_addr()?;
            let endpoint_url = format!("http://{bound}");
            let jh = tokio::spawn(async move {
                loop {
                    tokio::select! {
                        biased;
                        _ = shutdown_rx.changed() => break,
                        res = listener.accept() => {
                            if let Ok((stream, _)) = res {
                                let st = state.clone();
                                tokio::spawn(async move {
                                    let svc = service_fn(move |req| handle_http(req, st.clone()));
                                    let _ = hyper::server::conn::http1::Builder::new()
                                        .serve_connection(TokioIo::new(stream), svc)
                                        .await;
                                });
                            }
                        }
                    }
                }
            });
            Ok(A2aServerHandle {
                endpoint_url,
                store,
                shutdown_tx,
                #[cfg(unix)]
                uds_path: None,
                join_handle: Some(jh),
            })
        }
        #[cfg(unix)]
        A2aBindTarget::UnixSocket(path) => {
            let (listener, expected_uid) = crate::transport::bind_private_unix_listener(&path)?;
            let endpoint_url = format!("unix://{}", path.display());
            let uds_path = Some(path);
            let jh = tokio::spawn(async move {
                loop {
                    tokio::select! {
                        biased;
                        _ = shutdown_rx.changed() => break,
                        res = listener.accept() => {
                            if let Ok((stream, _)) = res {
                                if crate::transport::verify_unix_peer_uid(&stream, expected_uid).is_err() {
                                    continue;
                                }
                                let st = state.clone();
                                tokio::spawn(async move {
                                    let svc = service_fn(move |req| handle_http(req, st.clone()));
                                    let _ = hyper::server::conn::http1::Builder::new()
                                        .serve_connection(TokioIo::new(stream), svc)
                                        .await;
                                });
                            }
                        }
                    }
                }
            });
            Ok(A2aServerHandle {
                endpoint_url,
                store,
                shutdown_tx,
                uds_path,
                join_handle: Some(jh),
            })
        }
        #[cfg(windows)]
        A2aBindTarget::NamedPipe(name) => {
            use tokio::net::windows::named_pipe::ServerOptions;
            let pipe_path = if name.starts_with(r"\\.\pipe\") {
                name.clone()
            } else {
                format!(r"\\.\pipe\{name}")
            };
            let first = ServerOptions::new()
                .first_pipe_instance(true)
                .create(&pipe_path)
                .map_err(|e| A2aError::Transport(format!("error creando Named Pipe: {e}")))?;
            let endpoint_url = format!("pipe://{}", pipe_path.trim_start_matches(r"\\.\pipe\"));
            let jh = tokio::spawn(async move {
                let mut current_server = first;
                loop {
                    tokio::select! {
                        biased;
                        _ = shutdown_rx.changed() => break,
                        res = current_server.connect() => {
                            if res.is_ok() {
                                let connected = current_server;
                                let st = state.clone();
                                tokio::spawn(async move {
                                    let svc = service_fn(move |req| handle_http(req, st.clone()));
                                    let _ = hyper::server::conn::http1::Builder::new()
                                        .serve_connection(TokioIo::new(connected), svc)
                                        .await;
                                });
                                match ServerOptions::new().create(&pipe_path) {
                                    Ok(next) => current_server = next,
                                    Err(_) => break,
                                }
                            } else {
                                break;
                            }
                        }
                    }
                }
            });
            Ok(A2aServerHandle {
                endpoint_url,
                store,
                shutdown_tx,
                join_handle: Some(jh),
            })
        }
    }
}

async fn handle_http(
    req: Request<Incoming>,
    state: ServerState,
) -> Result<Response<BoxBody<Bytes, Infallible>>, Infallible> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();

    if method == http::Method::GET && path == "/.well-known/agent-card.json" {
        return Ok(json_response(StatusCode::OK, state.card_json.clone()));
    }

    if method != http::Method::POST || path != "/a2a" {
        return Ok(json_response(
            StatusCode::NOT_FOUND,
            Bytes::from_static(br#"{"error":"not_found"}"#),
        ));
    }

    let auth_ok = req
        .headers()
        .get(http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(|h| state.auth_token.verify_bearer_header(h))
        .unwrap_or(false);
    if !auth_ok {
        let resp = JsonRpcResponse::err(
            Value::Null,
            JsonRpcError::new(JsonRpcError::UNAUTHORIZED, "autenticación Bearer requerida"),
        );
        return Ok(rpc_json_response(StatusCode::UNAUTHORIZED, &resp));
    }

    if let Some(cc_hdr) = req.headers().get("x-brisa-call-chain") {
        let valid_chain = cc_hdr
            .to_str()
            .ok()
            .and_then(|s| CallChain::from_header_value(s).ok())
            .and_then(|cc| cc.verify(&state.call_chain_key).ok());
        if valid_chain.is_none() {
            let resp = JsonRpcResponse::err(
                Value::Null,
                JsonRpcError::new(
                    JsonRpcError::DEPTH_OR_CYCLE,
                    "call_chain A2A inválida, manipulada o con ciclo",
                ),
            );
            return Ok(rpc_json_response(StatusCode::FORBIDDEN, &resp));
        }
    }

    let body_bytes = match read_bounded_body(req.into_body(), MAX_A2A_PAYLOAD_BYTES).await {
        Ok(b) => b,
        Err(A2aError::PayloadTooLarge(msg)) => {
            let resp = JsonRpcResponse::err(
                Value::Null,
                JsonRpcError::new(JsonRpcError::PAYLOAD_TOO_LARGE, msg),
            );
            return Ok(rpc_json_response(StatusCode::PAYLOAD_TOO_LARGE, &resp));
        }
        Err(err) => {
            let resp = JsonRpcResponse::err(
                Value::Null,
                JsonRpcError::new(JsonRpcError::INVALID_REQUEST, err.to_string()),
            );
            return Ok(rpc_json_response(StatusCode::BAD_REQUEST, &resp));
        }
    };

    let rpc_req = match parse_jsonrpc_request(&body_bytes) {
        Ok(r) => r,
        Err(err) => {
            let resp = JsonRpcResponse::err(
                Value::Null,
                JsonRpcError::new(JsonRpcError::INVALID_REQUEST, err.to_string()),
            );
            return Ok(rpc_json_response(StatusCode::BAD_REQUEST, &resp));
        }
    };

    Ok(dispatch_rpc(rpc_req, state).await)
}

async fn dispatch_rpc(
    rpc_req: JsonRpcRequest,
    state: ServerState,
) -> Response<BoxBody<Bytes, Infallible>> {
    let req_id = rpc_req.id.clone();
    let method = match A2aMethod::parse(&rpc_req.method) {
        Ok(m) => m,
        Err(e) => {
            return rpc_json_response(
                StatusCode::BAD_REQUEST,
                &JsonRpcResponse::err(
                    req_id,
                    JsonRpcError::new(JsonRpcError::METHOD_NOT_FOUND, e.to_string()),
                ),
            );
        }
    };

    match method {
        A2aMethod::MessageSend => {
            let params: SendMessageParams = match serde_json::from_value(rpc_req.params) {
                Ok(p) => p,
                Err(e) => return invalid_params_resp(req_id, e),
            };
            let (rec, cancel_rx) = match state
                .store
                .create_or_append_message(
                    params.task_id.clone(),
                    params.context_id.clone(),
                    params.message.clone(),
                )
                .await
            {
                Ok(v) => v,
                Err(e) => return domain_error_resp(req_id, e),
            };
            let ctx = TaskContext {
                task_id: rec.id.clone(),
                context_id: rec.context_id.clone(),
                store: state.store.clone(),
                cancel_rx,
            };
            if let Err(e) = state.handler.handle(ctx, params).await {
                let _ = state
                    .store
                    .transition_state(&rec.id, TaskState::Failed, Some(e.to_string()))
                    .await;
            }
            match state.store.get(&rec.id).await {
                Ok(updated) => {
                    let val = serde_json::to_value(updated.to_status_view()).unwrap_or(Value::Null);
                    rpc_json_response(StatusCode::OK, &JsonRpcResponse::ok(req_id, val))
                }
                Err(e) => domain_error_resp(req_id, e),
            }
        }
        A2aMethod::MessageStream => {
            let params: SendMessageParams = match serde_json::from_value(rpc_req.params) {
                Ok(p) => p,
                Err(e) => return invalid_params_resp(req_id, e),
            };
            let (rec, cancel_rx) = match state
                .store
                .create_or_append_message(
                    params.task_id.clone(),
                    params.context_id.clone(),
                    params.message.clone(),
                )
                .await
            {
                Ok(v) => v,
                Err(e) => return domain_error_resp(req_id, e),
            };
            let (replay, rx, already_terminal) = match state.store.subscribe(&rec.id, None).await {
                Ok(v) => v,
                Err(e) => return domain_error_resp(req_id, e),
            };

            let handler = state.handler.clone();
            let store = state.store.clone();
            let tid = rec.id.clone();
            let ctx_id = rec.context_id.clone();
            tokio::spawn(async move {
                let ctx = TaskContext {
                    task_id: tid.clone(),
                    context_id: ctx_id,
                    store: store.clone(),
                    cancel_rx,
                };
                if let Err(e) = handler.handle(ctx, params).await {
                    let _ = store
                        .transition_state(&tid, TaskState::Failed, Some(e.to_string()))
                        .await;
                }
            });

            sse_stream_response(replay, rx, already_terminal)
        }
        A2aMethod::TasksGet => {
            let params: TaskIdParams = match serde_json::from_value(rpc_req.params) {
                Ok(p) => p,
                Err(e) => return invalid_params_resp(req_id, e),
            };
            match state.store.get(&params.id).await {
                Ok(rec) => {
                    let val = serde_json::to_value(rec.to_status_view()).unwrap_or(Value::Null);
                    rpc_json_response(StatusCode::OK, &JsonRpcResponse::ok(req_id, val))
                }
                Err(e) => domain_error_resp(req_id, e),
            }
        }
        A2aMethod::TasksCancel => {
            let params: TaskIdParams = match serde_json::from_value(rpc_req.params) {
                Ok(p) => p,
                Err(e) => return invalid_params_resp(req_id, e),
            };
            match state
                .store
                .transition_state(
                    &params.id,
                    TaskState::Canceled,
                    Some("cancelada por cliente".into()),
                )
                .await
            {
                Ok(rec) => {
                    let val = serde_json::to_value(rec.to_status_view()).unwrap_or(Value::Null);
                    rpc_json_response(StatusCode::OK, &JsonRpcResponse::ok(req_id, val))
                }
                Err(e) => domain_error_resp(req_id, e),
            }
        }
        A2aMethod::TasksResubscribe => {
            let params: TaskIdParams = match serde_json::from_value(rpc_req.params) {
                Ok(p) => p,
                Err(e) => return invalid_params_resp(req_id, e),
            };
            match state
                .store
                .subscribe(&params.id, params.last_event_id)
                .await
            {
                Ok((replay, rx, already_terminal)) => {
                    sse_stream_response(replay, rx, already_terminal)
                }
                Err(e) => domain_error_resp(req_id, e),
            }
        }
    }
}

fn sse_stream_response(
    replay: Vec<SequencedTaskEvent>,
    mut rx: tokio::sync::broadcast::Receiver<SequencedTaskEvent>,
    already_terminal: bool,
) -> Response<BoxBody<Bytes, Infallible>> {
    let (tx, mpsc_rx) = mpsc::channel::<Result<Frame<Bytes>, Infallible>>(64);
    tokio::spawn(async move {
        let mut finished = false;
        for ev in replay {
            let is_final = matches!(
                ev.event,
                TaskStreamEvent::StatusUpdate { r#final: true, .. }
            );
            if let Ok(json) = serde_json::to_string(&ev.event) {
                let frame =
                    format_sse_frame(Some(&ev.event_id.to_string()), Some("task_event"), &json);
                if tx.send(Ok(Frame::data(frame))).await.is_err() {
                    return;
                }
            }
            if is_final {
                finished = true;
                break;
            }
        }

        if finished || already_terminal {
            return;
        }

        while let Ok(ev) = rx.recv().await {
            let is_final = matches!(
                ev.event,
                TaskStreamEvent::StatusUpdate { r#final: true, .. }
            );
            if let Ok(json) = serde_json::to_string(&ev.event) {
                let frame =
                    format_sse_frame(Some(&ev.event_id.to_string()), Some("task_event"), &json);
                if tx.send(Ok(Frame::data(frame))).await.is_err() {
                    return;
                }
            }
            if is_final {
                break;
            }
        }
    });

    let stream = futures_util::stream::unfold(mpsc_rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    let body = StreamBody::new(stream).boxed();
    Response::builder()
        .status(StatusCode::OK)
        .header(http::header::CONTENT_TYPE, "text/event-stream")
        .header(http::header::CACHE_CONTROL, "no-cache")
        .body(body)
        .unwrap_or_else(|_| json_response(StatusCode::INTERNAL_SERVER_ERROR, Bytes::new()))
}

async fn read_bounded_body(mut body: Incoming, max_bytes: usize) -> Result<Bytes, A2aError> {
    let mut buf = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| A2aError::Transport(e.to_string()))?;
        if let Some(chunk) = frame.data_ref() {
            if buf.len().saturating_add(chunk.len()) > max_bytes {
                return Err(A2aError::PayloadTooLarge(format!(
                    "cuerpo HTTP excede {max_bytes} bytes"
                )));
            }
            buf.extend_from_slice(chunk);
        }
    }
    Ok(Bytes::from(buf))
}

fn json_response(status: StatusCode, body: Bytes) -> Response<BoxBody<Bytes, Infallible>> {
    Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, "application/json")
        .body(Full::new(body).boxed())
        .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()).boxed()))
}

fn rpc_json_response(
    status: StatusCode,
    resp: &JsonRpcResponse,
) -> Response<BoxBody<Bytes, Infallible>> {
    let bytes = serde_json::to_vec(resp).unwrap_or_default();
    json_response(status, Bytes::from(bytes))
}

fn invalid_params_resp(
    req_id: Value,
    err: serde_json::Error,
) -> Response<BoxBody<Bytes, Infallible>> {
    rpc_json_response(
        StatusCode::BAD_REQUEST,
        &JsonRpcResponse::err(
            req_id,
            JsonRpcError::new(JsonRpcError::INVALID_PARAMS, err.to_string()),
        ),
    )
}

fn domain_error_resp(req_id: Value, err: A2aError) -> Response<BoxBody<Bytes, Infallible>> {
    let (status, code) = match err {
        A2aError::TaskNotFound(_) => (StatusCode::NOT_FOUND, JsonRpcError::TASK_NOT_FOUND),
        A2aError::Unauthorized(_) => (StatusCode::UNAUTHORIZED, JsonRpcError::UNAUTHORIZED),
        A2aError::DepthOrCycle(_) => (StatusCode::FORBIDDEN, JsonRpcError::DEPTH_OR_CYCLE),
        A2aError::PayloadTooLarge(_) => (
            StatusCode::PAYLOAD_TOO_LARGE,
            JsonRpcError::PAYLOAD_TOO_LARGE,
        ),
        _ => (StatusCode::BAD_REQUEST, JsonRpcError::INVALID_REQUEST),
    };
    rpc_json_response(
        status,
        &JsonRpcResponse::err(req_id, JsonRpcError::new(code, err.to_string())),
    )
}
