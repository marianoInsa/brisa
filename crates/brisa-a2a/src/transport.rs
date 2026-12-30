//! Transporte dual A2A: IPC local seguro (UDS/Named Pipes) y HTTPS pinned-IP anti-rebinding (`KB-020`, `ADR-006`, `ADR-007`).

use crate::error::A2aError;
use crate::security::{
    parse_and_validate_remote_url, resolve_and_validate_dns, ParsedUrl, SsrfPolicy, MAX_REDIRECTS,
};
use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue, Method, Request, Response, StatusCode};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use rustls::RootCertStore;
use rustls_pki_types::ServerName;
use std::net::SocketAddr;
#[cfg(unix)]
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum A2aEndpoint {
    #[cfg(unix)]
    UnixSocket(PathBuf),
    #[cfg(windows)]
    NamedPipe(String),
    LoopbackHttp(SocketAddr),
    RemoteHttps(String),
}

impl A2aEndpoint {
    pub fn from_interface_url(raw: &str, policy: &SsrfPolicy) -> Result<Self, A2aError> {
        #[cfg(unix)]
        if let Some(path) = raw.strip_prefix("unix://") {
            if !policy.allow_local_ipc {
                return Err(A2aError::ForbiddenSsrf(
                    "unix:// prohibido por política anti-SSRF estricta".into(),
                ));
            }
            if path.trim().is_empty() {
                return Err(A2aError::InvalidRequest("ruta unix:// vacía".into()));
            }
            return Ok(Self::UnixSocket(PathBuf::from(path)));
        }

        #[cfg(windows)]
        if let Some(name) = raw.strip_prefix("pipe://") {
            if !policy.allow_local_ipc {
                return Err(A2aError::ForbiddenSsrf(
                    "pipe:// prohibido por política anti-SSRF estricta".into(),
                ));
            }
            if name.trim().is_empty() {
                return Err(A2aError::InvalidRequest("nombre pipe:// vacío".into()));
            }
            return Ok(Self::NamedPipe(format!(r"\\.\pipe\{name}")));
        }

        let parsed = parse_and_validate_remote_url(raw, policy)?;
        if parsed.scheme == "http" {
            if !policy.allow_loopback_http_for_local {
                return Err(A2aError::ForbiddenSsrf(
                    "HTTP plano prohibido en modo estricto".into(),
                ));
            }
            let ip: std::net::IpAddr = if parsed.host.eq_ignore_ascii_case("localhost") {
                std::net::Ipv4Addr::LOCALHOST.into()
            } else {
                parsed.host.parse().map_err(|_| {
                    A2aError::ForbiddenSsrf("HTTP solo permitido con IP loopback".into())
                })?
            };
            if !ip.is_loopback() {
                return Err(A2aError::ForbiddenSsrf(
                    "HTTP solo permitido en loopback".into(),
                ));
            }
            return Ok(Self::LoopbackHttp(SocketAddr::new(ip, parsed.port)));
        }

        Ok(Self::RemoteHttps(raw.to_string()))
    }
}

#[allow(deprecated)]
pub fn build_tls_client_config() -> Result<Arc<rustls::ClientConfig>, A2aError> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| A2aError::Transport(format!("error TLS versions: {e}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// Conecta a un endpoint remoto HTTPS validando DNS y conectando directamente a la IP validada (`anti-rebinding`).
pub async fn connect_remote_https(
    parsed: &ParsedUrl,
    policy: &SsrfPolicy,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>, A2aError> {
    let addrs = resolve_and_validate_dns(parsed, policy).await?;
    let tls_cfg = build_tls_client_config()?;
    let connector = tokio_rustls::TlsConnector::from(tls_cfg);
    let server_name = ServerName::try_from(parsed.host.clone())
        .map_err(|_| A2aError::ForbiddenSsrf("ServerName TLS inválido".into()))?;

    let mut last_err = None;
    for addr in addrs {
        match TcpStream::connect(addr).await {
            Ok(tcp) => {
                let tls = connector
                    .connect(server_name, tcp)
                    .await
                    .map_err(|e| A2aError::Transport(format!("handshake TLS fallido: {e}")))?;
                return Ok(tls);
            }
            Err(e) => last_err = Some(e),
        }
    }
    Err(A2aError::Transport(format!(
        "no se pudo conectar a {}: {}",
        parsed.host,
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "sin direcciones".into())
    )))
}

async fn send_over_stream<S>(
    stream: S,
    method: Method,
    host_header: &str,
    path_and_query: &str,
    headers: &HeaderMap,
    body: Bytes,
) -> Result<Response<Incoming>, A2aError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|e| A2aError::Transport(format!("handshake HTTP/1 fallido: {e}")))?;

    tokio::spawn(async move {
        let _ = conn.await;
    });

    let mut builder = Request::builder()
        .method(method)
        .uri(path_and_query)
        .header(http::header::HOST, host_header);

    for (k, v) in headers {
        builder = builder.header(k, v);
    }

    let req = builder
        .body(Full::new(body))
        .map_err(|e| A2aError::InvalidRequest(e.to_string()))?;

    sender
        .send_request(req)
        .await
        .map_err(|e| A2aError::Transport(format!("error enviando petición HTTP: {e}")))
}

/// Ejecuta `GET` con validación anti-SSRF en cada salto de redirección (`<= MAX_REDIRECTS`).
pub async fn get_with_ssrf_guard(
    endpoint: &A2aEndpoint,
    default_path: &str,
    headers: &HeaderMap,
    policy: &SsrfPolicy,
) -> Result<Response<Incoming>, A2aError> {
    match endpoint {
        #[cfg(unix)]
        A2aEndpoint::UnixSocket(path) => {
            let stream = tokio::net::UnixStream::connect(path)
                .await
                .map_err(|e| A2aError::Transport(format!("error conectando UDS: {e}")))?;
            send_over_stream(
                stream,
                Method::GET,
                "localhost",
                default_path,
                headers,
                Bytes::new(),
            )
            .await
        }
        #[cfg(windows)]
        A2aEndpoint::NamedPipe(pipe_name) => {
            let client = tokio::net::windows::named_pipe::ClientOptions::new()
                .open(pipe_name)
                .map_err(|e| A2aError::Transport(format!("error conectando Named Pipe: {e}")))?;
            send_over_stream(
                client,
                Method::GET,
                "localhost",
                default_path,
                headers,
                Bytes::new(),
            )
            .await
        }
        A2aEndpoint::LoopbackHttp(addr) => {
            if !policy.allow_loopback_http_for_local || !addr.ip().is_loopback() {
                return Err(A2aError::ForbiddenSsrf(
                    "LoopbackHttp bloqueado por política".into(),
                ));
            }
            let stream = TcpStream::connect(*addr)
                .await
                .map_err(|e| A2aError::Transport(format!("error conectando loopback: {e}")))?;
            send_over_stream(
                stream,
                Method::GET,
                &addr.to_string(),
                default_path,
                headers,
                Bytes::new(),
            )
            .await
        }
        A2aEndpoint::RemoteHttps(initial_url) => {
            // RemoteHttps siempre usa política estricta en todos los saltos para impedir downgrade https->http o pivote a loopback/IPC.
            let remote_policy = SsrfPolicy::strict();
            let mut current = initial_url.clone();
            for hop in 0..=MAX_REDIRECTS {
                let parsed = parse_and_validate_remote_url(&current, &remote_policy)?;
                let path_q = if parsed.path_and_query == "/" {
                    default_path.to_string()
                } else {
                    parsed.path_and_query.clone()
                };
                let host_hdr = format!("{}:{}", parsed.host, parsed.port);
                let tls = connect_remote_https(&parsed, &remote_policy).await?;
                let resp =
                    send_over_stream(tls, Method::GET, &host_hdr, &path_q, headers, Bytes::new())
                        .await?;

                if is_redirect_status(resp.status()) {
                    if hop == MAX_REDIRECTS {
                        return Err(A2aError::ForbiddenSsrf(format!(
                            "excedido límite de {MAX_REDIRECTS} redirecciones"
                        )));
                    }
                    let loc = resp
                        .headers()
                        .get(http::header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                        .ok_or_else(|| {
                            A2aError::ForbiddenSsrf("redirección sin cabecera Location".into())
                        })?;
                    current = loc.to_string();
                    continue;
                }
                return Ok(resp);
            }
            Err(A2aError::ForbiddenSsrf("redirecciones agotadas".into()))
        }
    }
}

/// Ejecuta `POST` sobre un endpoint A2A sin seguir redirecciones (`RNF-015`).
pub async fn post_jsonrpc(
    endpoint: &A2aEndpoint,
    path: &str,
    headers: &HeaderMap,
    body: Bytes,
    policy: &SsrfPolicy,
) -> Result<Response<Incoming>, A2aError> {
    let mut hdrs = headers.clone();
    hdrs.insert(
        http::header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );

    match endpoint {
        #[cfg(unix)]
        A2aEndpoint::UnixSocket(sock_path) => {
            let stream = tokio::net::UnixStream::connect(sock_path)
                .await
                .map_err(|e| A2aError::Transport(format!("error conectando UDS: {e}")))?;
            send_over_stream(stream, Method::POST, "localhost", path, &hdrs, body).await
        }
        #[cfg(windows)]
        A2aEndpoint::NamedPipe(pipe_name) => {
            let client = tokio::net::windows::named_pipe::ClientOptions::new()
                .open(pipe_name)
                .map_err(|e| A2aError::Transport(format!("error conectando Named Pipe: {e}")))?;
            send_over_stream(client, Method::POST, "localhost", path, &hdrs, body).await
        }
        A2aEndpoint::LoopbackHttp(addr) => {
            if !policy.allow_loopback_http_for_local || !addr.ip().is_loopback() {
                return Err(A2aError::ForbiddenSsrf(
                    "LoopbackHttp bloqueado por política".into(),
                ));
            }
            let stream = TcpStream::connect(*addr)
                .await
                .map_err(|e| A2aError::Transport(format!("error conectando loopback: {e}")))?;
            send_over_stream(stream, Method::POST, &addr.to_string(), path, &hdrs, body).await
        }
        A2aEndpoint::RemoteHttps(url) => {
            let parsed = parse_and_validate_remote_url(url, policy)?;
            let host_hdr = format!("{}:{}", parsed.host, parsed.port);
            if parsed.scheme == "http" {
                let addrs = resolve_and_validate_dns(&parsed, policy).await?;
                let stream = TcpStream::connect(addrs[0])
                    .await
                    .map_err(|e| A2aError::Transport(e.to_string()))?;
                send_over_stream(stream, Method::POST, &host_hdr, path, &hdrs, body).await
            } else {
                let tls = connect_remote_https(&parsed, policy).await?;
                send_over_stream(tls, Method::POST, &host_hdr, path, &hdrs, body).await
            }
        }
    }
}

fn is_redirect_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::MOVED_PERMANENTLY
            | StatusCode::FOUND
            | StatusCode::SEE_OTHER
            | StatusCode::TEMPORARY_REDIRECT
            | StatusCode::PERMANENT_REDIRECT
    )
}

/// Crea un `UnixListener` privado (`0600`) sin seguir symlinks y devuelve el UID propietario (`unsafe_code = "forbid"`).
#[cfg(unix)]
pub fn bind_private_unix_listener(
    path: &Path,
) -> Result<(tokio::net::UnixListener, u32), A2aError> {
    use brisa_core::platform::{ensure_private_dir, ensure_private_file};
    use std::os::unix::fs::MetadataExt;

    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(A2aError::Unauthorized(
                "rechazado bind sobre symlink en socket UDS".into(),
            ));
        }
        let _ = std::fs::remove_file(path);
    }
    let listener = tokio::net::UnixListener::bind(path).map_err(|e| {
        A2aError::Transport(format!("no se pudo enlazar UDS {}: {e}", path.display()))
    })?;
    ensure_private_file(path)?;
    let uid = std::fs::metadata(path)?.uid();
    Ok((listener, uid))
}

#[cfg(unix)]
pub fn verify_unix_peer_uid(
    stream: &tokio::net::UnixStream,
    expected_uid: u32,
) -> Result<(), A2aError> {
    let cred = stream
        .peer_cred()
        .map_err(|e| A2aError::Unauthorized(format!("no se pudo leer peer_cred UDS: {e}")))?;
    if cred.uid() != expected_uid {
        return Err(A2aError::Unauthorized(format!(
            "UID remoto ({}) no coincide con propietario ({expected_uid})",
            cred.uid()
        )));
    }
    Ok(())
}

pub fn insert_header(map: &mut HeaderMap, name: &'static str, val: &str) -> Result<(), A2aError> {
    let hn = HeaderName::from_static(name);
    let hv = HeaderValue::from_str(val)
        .map_err(|e| A2aError::InvalidRequest(format!("valor de header inválido: {e}")))?;
    map.insert(hn, hv);
    Ok(())
}
