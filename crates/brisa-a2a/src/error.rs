//! Tipos de error del protocolo A2A (`ADR-006`, `ADR-007`, `RNF-015`).

use brisa_core::platform::PlatformError;
use std::fmt;

#[derive(Debug)]
pub enum A2aError {
    InvalidRequest(String),
    PayloadTooLarge(String),
    Unauthorized(String),
    ForbiddenSsrf(String),
    DepthOrCycle(String),
    TaskNotFound(String),
    InvalidStateTransition(String),
    StreamLimitExceeded(String),
    Transport(String),
    Serialization(String),
    Io(std::io::Error),
    Internal(String),
}

impl fmt::Display for A2aError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRequest(m) => write!(f, "petición A2A inválida: {m}"),
            Self::PayloadTooLarge(m) => write!(f, "payload A2A excede límite: {m}"),
            Self::Unauthorized(m) => write!(f, "no autorizado en A2A: {m}"),
            Self::ForbiddenSsrf(m) => write!(f, "URL/IP bloqueada por política anti-SSRF: {m}"),
            Self::DepthOrCycle(m) => write!(f, "límite de profundidad o ciclo A2A: {m}"),
            Self::TaskNotFound(m) => write!(f, "tarea A2A no encontrada: {m}"),
            Self::InvalidStateTransition(m) => write!(f, "transición de estado A2A inválida: {m}"),
            Self::StreamLimitExceeded(m) => write!(f, "límite de stream SSE A2A excedido: {m}"),
            Self::Transport(m) => write!(f, "error de transporte A2A: {m}"),
            Self::Serialization(m) => write!(f, "error de serialización A2A: {m}"),
            Self::Io(e) => write!(f, "error de E/S A2A: {e}"),
            Self::Internal(m) => write!(f, "error interno A2A: {m}"),
        }
    }
}

impl std::error::Error for A2aError {}

impl From<std::io::Error> for A2aError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_json::Error> for A2aError {
    fn from(err: serde_json::Error) -> Self {
        Self::Serialization(err.to_string())
    }
}

impl From<PlatformError> for A2aError {
    fn from(err: PlatformError) -> Self {
        Self::Internal(err.to_string())
    }
}
