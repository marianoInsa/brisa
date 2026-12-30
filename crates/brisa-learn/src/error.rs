//! Errores del motor de aprendizaje (`KB-025`, `KB-026`).

use brisa_core::platform::PlatformError;
use std::fmt;

#[derive(Debug)]
pub enum LearnError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Platform(PlatformError),
    Validation(String),
    NotFound(String),
    ExternalSkill(String),
}

impl fmt::Display for LearnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "error de E/S en aprendizaje: {err}"),
            Self::Json(err) => write!(f, "error JSON en aprendizaje: {err}"),
            Self::Platform(err) => write!(f, "error de plataforma en aprendizaje: {err}"),
            Self::Validation(msg) => write!(f, "validación de habilidad fallida: {msg}"),
            Self::NotFound(msg) => write!(f, "recurso de aprendizaje no encontrado: {msg}"),
            Self::ExternalSkill(msg) => {
                write!(
                    f,
                    "habilidad externa requiere confirmación explícita: {msg}"
                )
            }
        }
    }
}

impl std::error::Error for LearnError {}

impl From<std::io::Error> for LearnError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_json::Error> for LearnError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

impl From<PlatformError> for LearnError {
    fn from(err: PlatformError) -> Self {
        Self::Platform(err)
    }
}
