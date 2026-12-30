//! Parser incremental de Server-Sent Events (SSE) con límite de memoria acotado (`OPT-003`).

use crate::LlmError;

/// Límite máximo por evento SSE (1 MiB) para proteger el presupuesto de RSS (`OPT-003`).
pub const MAX_SSE_EVENT_BYTES: usize = 1024 * 1024;

/// Evento SSE decodificado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
}

/// Parser incremental de SSE tolerante a cortes en mitad de línea o secuencia UTF-8.
#[derive(Debug, Default)]
pub struct SseParser {
    byte_buf: Vec<u8>,
    event_type: Option<String>,
    data_lines: Vec<String>,
    last_id: Option<String>,
    current_event_bytes: usize,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Alimenta un fragmento de bytes recibido del socket y devuelve los eventos completos.
    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, LlmError> {
        self.byte_buf.extend_from_slice(chunk);
        let mut events = Vec::new();

        while let Some(nl_pos) = self.byte_buf.iter().position(|&b| b == b'\n') {
            let mut line_bytes = self.byte_buf.drain(..=nl_pos).collect::<Vec<u8>>();
            if line_bytes.ends_with(b"\n") {
                line_bytes.pop();
            }
            if line_bytes.ends_with(b"\r") {
                line_bytes.pop();
            }

            let line = String::from_utf8(line_bytes)
                .map_err(|_| LlmError::Stream("flujo SSE con UTF-8 inválido".to_string()))?;

            if let Some(ev) = self.process_line(&line)? {
                events.push(ev);
            }
        }

        if self.byte_buf.len() > MAX_SSE_EVENT_BYTES {
            return Err(LlmError::Stream(
                "línea SSE excede el límite máximo de 1 MiB".to_string(),
            ));
        }

        Ok(events)
    }

    /// Vacía el último evento pendiente al cerrarse el stream.
    pub fn finish(&mut self) -> Result<Option<SseEvent>, LlmError> {
        if !self.byte_buf.is_empty() {
            let mut tail = std::mem::take(&mut self.byte_buf);
            if tail.ends_with(b"\r") {
                tail.pop();
            }
            let line = String::from_utf8(tail)
                .map_err(|_| LlmError::Stream("cola SSE con UTF-8 inválido".to_string()))?;
            if let Some(ev) = self.process_line(&line)? {
                return Ok(Some(ev));
            }
        }
        Ok(self.flush_event())
    }

    fn process_line(&mut self, line: &str) -> Result<Option<SseEvent>, LlmError> {
        if line.is_empty() {
            return Ok(self.flush_event());
        }
        if line.starts_with(':') {
            return Ok(None);
        }

        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };

        self.current_event_bytes = self.current_event_bytes.saturating_add(value.len());
        if self.current_event_bytes > MAX_SSE_EVENT_BYTES {
            return Err(LlmError::Stream(
                "evento SSE excede el límite máximo de 1 MiB".to_string(),
            ));
        }

        match field {
            "event" => self.event_type = Some(value.to_string()),
            "data" => self.data_lines.push(value.to_string()),
            "id" if !value.contains('\0') => self.last_id = Some(value.to_string()),
            _ => {}
        }

        Ok(None)
    }

    fn flush_event(&mut self) -> Option<SseEvent> {
        if self.data_lines.is_empty() && self.event_type.is_none() {
            self.current_event_bytes = 0;
            return None;
        }
        let event = self.event_type.take();
        let data = self.data_lines.join("\n");
        self.data_lines.clear();
        self.current_event_bytes = 0;
        Some(SseEvent {
            event,
            data,
            id: self.last_id.clone(),
        })
    }
}
