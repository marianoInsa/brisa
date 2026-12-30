//! Parser y formateador SSE para A2A con límites estrictos de memoria y tiempo (`KB-020`, `ADR-007`).

use crate::error::A2aError;
use bytes::Bytes;
use std::time::Duration;

/// Límites estrictos para streams SSE A2A (`ADR-007`, `OPT-003`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SseLimits {
    pub max_event_bytes: usize,
    pub max_total_bytes: usize,
    pub idle_timeout: Duration,
    pub max_task_duration: Duration,
}

impl Default for SseLimits {
    fn default() -> Self {
        Self {
            max_event_bytes: 1024 * 1024,      // 1 MiB por evento
            max_total_bytes: 16 * 1024 * 1024, // 16 MiB acumulados
            idle_timeout: Duration::from_secs(30),
            max_task_duration: Duration::from_secs(600),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A2aSseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
}

/// Parser incremental SSE UTF-8 seguro con topes por evento y acumulados.
#[derive(Debug)]
pub struct A2aSseParser {
    limits: SseLimits,
    byte_buf: Vec<u8>,
    event_type: Option<String>,
    data_lines: Vec<String>,
    last_id: Option<String>,
    current_event_bytes: usize,
    total_bytes: usize,
}

impl Default for A2aSseParser {
    fn default() -> Self {
        Self::new(SseLimits::default())
    }
}

impl A2aSseParser {
    pub fn new(limits: SseLimits) -> Self {
        Self {
            limits,
            byte_buf: Vec::new(),
            event_type: None,
            data_lines: Vec::new(),
            last_id: None,
            current_event_bytes: 0,
            total_bytes: 0,
        }
    }

    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<A2aSseEvent>, A2aError> {
        self.total_bytes = self.total_bytes.saturating_add(chunk.len());
        if self.total_bytes > self.limits.max_total_bytes {
            return Err(A2aError::StreamLimitExceeded(format!(
                "stream SSE excede cuota acumulada de {} bytes",
                self.limits.max_total_bytes
            )));
        }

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
                .map_err(|_| A2aError::StreamLimitExceeded("UTF-8 inválido en SSE".into()))?;
            if let Some(ev) = self.process_line(&line)? {
                events.push(ev);
            }
        }

        if self.byte_buf.len() > self.limits.max_event_bytes {
            return Err(A2aError::StreamLimitExceeded(
                "línea SSE excede límite máximo por evento".into(),
            ));
        }

        Ok(events)
    }

    pub fn finish(&mut self) -> Result<Option<A2aSseEvent>, A2aError> {
        if !self.byte_buf.is_empty() {
            let mut tail = std::mem::take(&mut self.byte_buf);
            if tail.ends_with(b"\r") {
                tail.pop();
            }
            let line = String::from_utf8(tail)
                .map_err(|_| A2aError::StreamLimitExceeded("UTF-8 inválido en cola SSE".into()))?;
            if let Some(ev) = self.process_line(&line)? {
                return Ok(Some(ev));
            }
        }
        Ok(self.flush_event())
    }

    fn process_line(&mut self, line: &str) -> Result<Option<A2aSseEvent>, A2aError> {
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
        if self.current_event_bytes > self.limits.max_event_bytes {
            return Err(A2aError::StreamLimitExceeded(format!(
                "evento SSE excede {} bytes",
                self.limits.max_event_bytes
            )));
        }

        match field {
            "event" => self.event_type = Some(value.to_string()),
            "data" => self.data_lines.push(value.to_string()),
            "id" if !value.contains('\0') => self.last_id = Some(value.to_string()),
            _ => {}
        }

        Ok(None)
    }

    fn flush_event(&mut self) -> Option<A2aSseEvent> {
        if self.data_lines.is_empty() && self.event_type.is_none() {
            self.current_event_bytes = 0;
            return None;
        }
        let event = self.event_type.take();
        let data = self.data_lines.join("\n");
        self.data_lines.clear();
        self.current_event_bytes = 0;
        Some(A2aSseEvent {
            event,
            data,
            id: self.last_id.clone(),
        })
    }
}

pub fn format_sse_frame(id: Option<&str>, event: Option<&str>, data: &str) -> Bytes {
    let mut out = String::new();
    if let Some(id_val) = id {
        out.push_str("id: ");
        out.push_str(id_val);
        out.push('\n');
    }
    if let Some(ev_val) = event {
        out.push_str("event: ");
        out.push_str(ev_val);
        out.push('\n');
    }
    for line in data.lines() {
        out.push_str("data: ");
        out.push_str(line);
        out.push('\n');
    }
    if data.is_empty() {
        out.push_str("data: \n");
    }
    out.push('\n');
    Bytes::from(out)
}
