//! Transporte HTTP/TLS persistente (`hyper` + `rustls`), cancelación SSE y reintentos (`OPT-014`).

use crate::quota::{extract_quota_snapshot, parse_retry_after_secs};
use crate::sse::{SseEvent, SseParser};
use crate::{LlmError, ProviderFamily, ProviderQuotaSnapshot};
use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue, Request};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Once;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;

static RUSTLS_INIT: Once = Once::new();

#[allow(deprecated)]
fn ensure_rustls_provider() {
    RUSTLS_INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// Clave API encapsulada cuyo `Debug` nunca expone el secreto (`RNF-008`, `DP-013`).
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(secret: impl Into<String>) -> Self {
        Self(secret.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey([REDACTED])")
    }
}

/// Política de reintentos con *backoff* exponencial acotado (`OPT-014`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_retries: u32,
    pub base_delay_ms: u64,
    pub max_delay_ms: u64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 2,
            base_delay_ms: 250,
            max_delay_ms: 10_000,
        }
    }
}

impl RetryPolicy {
    pub fn is_retryable_status(status: u16) -> bool {
        matches!(status, 429 | 500 | 502 | 503 | 504 | 529)
    }

    pub fn delay_for_attempt(&self, attempt: u32, retry_after_secs: Option<u64>) -> Duration {
        if let Some(secs) = retry_after_secs {
            let ms = secs.saturating_mul(1000).min(self.max_delay_ms);
            return Duration::from_millis(ms);
        }
        let exp = self
            .base_delay_ms
            .saturating_mul(1u64 << attempt.min(10))
            .min(self.max_delay_ms);
        Duration::from_millis(exp)
    }
}

/// Controlador de cancelación inmediata de streams SSE para *steering* (`DP-010`).
#[derive(Debug, Clone)]
pub struct CancellationController {
    tx: watch::Sender<bool>,
}

impl CancellationController {
    pub fn new() -> (Self, CancellationSignal) {
        let (tx, rx) = watch::channel(false);
        (Self { tx }, CancellationSignal { rx })
    }

    pub fn cancel(&self) {
        let _ = self.tx.send(true);
    }
}

/// Señal observable para interrumpir lecturas SSE sin esperar al servidor.
#[derive(Debug, Clone)]
pub struct CancellationSignal {
    rx: watch::Receiver<bool>,
}

impl CancellationSignal {
    pub fn is_cancelled(&self) -> bool {
        *self.rx.borrow()
    }

    pub async fn cancelled(&mut self) {
        if *self.rx.borrow() {
            return;
        }
        while self.rx.changed().await.is_ok() {
            if *self.rx.borrow() {
                return;
            }
        }
    }
}

/// Pool persistente HTTP/1 + `rustls` reutilizado entre turnos y proveedores (`OPT-014`).
#[derive(Clone)]
pub struct HttpPool {
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    retry: RetryPolicy,
}

impl Default for HttpPool {
    fn default() -> Self {
        Self::new(RetryPolicy::default())
    }
}

impl HttpPool {
    #[allow(deprecated)]
    pub fn new(retry: RetryPolicy) -> Self {
        ensure_rustls_provider();
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_provider_and_webpki_roots(rustls::crypto::ring::default_provider())
            .expect("configuración TLS rustls/webpki válida")
            .https_or_http()
            .enable_http1()
            .build();
        let client = Client::builder(TokioExecutor::new()).build(connector);
        Self { client, retry }
    }

    /// Ejecuta un POST SSE con reintentos antes de consumir el stream y extrae cuotas pasivas.
    #[allow(clippy::too_many_arguments)]
    pub async fn stream_sse_post<F>(
        &self,
        url: &str,
        headers: &BTreeMap<String, String>,
        body_json: String,
        family: ProviderFamily,
        provider_id: &str,
        mut cancel: CancellationSignal,
        mut on_event: F,
    ) -> Result<(u16, Option<ProviderQuotaSnapshot>, u32, bool), LlmError>
    where
        F: FnMut(SseEvent) -> Result<(), LlmError>,
    {
        let mut attempt = 0u32;
        let max_attempts = self.retry.max_retries.saturating_add(1);
        let body_bytes = Bytes::from(body_json);

        let (resp, attempts) = loop {
            attempt += 1;
            if cancel.is_cancelled() {
                return Ok((0, None, attempt - 1, true));
            }

            let req = build_post_request(url, headers, body_bytes.clone())?;
            let resp_res = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Ok((0, None, attempt - 1, true)),
                res = self.client.request(req) => res,
            };

            match resp_res {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        break (resp, attempt);
                    }

                    let retry_after = parse_retry_after_secs(resp.headers(), 60);
                    let code = status.as_u16();
                    if attempt < max_attempts && RetryPolicy::is_retryable_status(code) {
                        let delay = self.retry.delay_for_attempt(attempt - 1, retry_after);
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => return Ok((code, None, attempt, true)),
                            _ = tokio::time::sleep(delay) => continue,
                        }
                    }

                    let quota =
                        extract_quota_snapshot(family, provider_id, resp.headers(), now_unix());
                    let err_snippet = read_error_snippet(resp.into_body()).await;
                    return Err(LlmError::HttpStatus {
                        status: code,
                        quota,
                        message: err_snippet,
                    });
                }
                Err(err) => {
                    if attempt < max_attempts {
                        let delay = self.retry.delay_for_attempt(attempt - 1, None);
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => return Ok((0, None, attempt, true)),
                            _ = tokio::time::sleep(delay) => continue,
                        }
                    }
                    return Err(LlmError::Transport(err.to_string()));
                }
            }
        };

        let status = resp.status().as_u16();
        let quota = extract_quota_snapshot(family, provider_id, resp.headers(), now_unix());
        let mut body = resp.into_body();
        let mut parser = SseParser::new();

        loop {
            let next_frame = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Ok((status, quota, attempts, true)),
                frame = body.frame() => frame,
            };

            match next_frame {
                Some(Ok(frame)) => {
                    if let Some(chunk) = frame.data_ref() {
                        for ev in parser.feed(chunk)? {
                            on_event(ev)?;
                        }
                    }
                }
                Some(Err(err)) => return Err(LlmError::Transport(err.to_string())),
                None => break,
            }
        }

        if let Some(ev) = parser.finish()? {
            on_event(ev)?;
        }

        Ok((status, quota, attempts, false))
    }
}

fn build_post_request(
    url: &str,
    headers: &BTreeMap<String, String>,
    body: Bytes,
) -> Result<Request<Full<Bytes>>, LlmError> {
    let mut builder = Request::post(url)
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(http::header::ACCEPT, "text/event-stream");

    for (k, v) in headers {
        let name = HeaderName::from_bytes(k.as_bytes())
            .map_err(|err| LlmError::InvalidConfig(format!("header inválido {k}: {err}")))?;
        let val = HeaderValue::from_str(v).map_err(|err| {
            LlmError::InvalidConfig(format!("valor de header inválido {k}: {err}"))
        })?;
        builder = builder.header(name, val);
    }

    builder
        .body(Full::new(body))
        .map_err(|err| LlmError::InvalidConfig(err.to_string()))
}

async fn read_error_snippet(mut body: Incoming) -> String {
    let mut collected = Vec::new();
    while let Some(frame) = body.frame().await {
        if let Ok(frame) = frame {
            if let Some(data) = frame.data_ref() {
                let take = (4096usize.saturating_sub(collected.len())).min(data.len());
                collected.extend_from_slice(&data[..take]);
                if collected.len() >= 4096 {
                    break;
                }
            }
        } else {
            break;
        }
    }
    String::from_utf8_lossy(&collected).into_owned()
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Construye un `HeaderMap` desde pares clave/valor para pruebas unitarias.
pub fn headers_from_pairs(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (k, v) in pairs {
        if let (Ok(name), Ok(val)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            map.insert(name, val);
        }
    }
    map
}
