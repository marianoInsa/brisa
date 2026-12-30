//! Abstracción común `UiSink` para backends TUI, `--plain` y `--json` (`ADR-003`, `RF-023`).

use crate::app::CoreEvent;
use std::io::{self, Write};

pub trait UiSink: Send {
    fn emit(&mut self, event: &CoreEvent) -> io::Result<()>;
}

/// Emite salida de texto limpia para scripts y pipes (`--plain`).
#[derive(Default)]
pub struct PlainSink;

impl UiSink for PlainSink {
    fn emit(&mut self, event: &CoreEvent) -> io::Result<()> {
        let mut out = io::stdout();
        match event {
            CoreEvent::TextDelta { delta } => {
                write!(out, "{delta}")?;
                out.flush()?;
            }
            CoreEvent::TurnSummary(m) => {
                writeln!(
                    out,
                    "\n[resumen] in={} out={} cache_read={} (${:.5})",
                    m.input_tokens, m.output_tokens, m.cache_read_tokens, m.cost_usd
                )?;
            }
            CoreEvent::StatusNotice { message } => {
                writeln!(out, "[aviso] {message}")?;
            }
            CoreEvent::StepsUpdated { progress, .. } => {
                let active = progress.active_title.as_deref().unwrap_or("-");
                writeln!(
                    out,
                    "[progreso {}/{} {}%] ▶ {active}",
                    progress.done, progress.total, progress.progress_pct
                )?;
            }
            _ => {}
        }
        Ok(())
    }
}

/// Emite eventos NDJSON versionados línea a línea (`--json`).
#[derive(Default)]
pub struct JsonSink;

impl UiSink for JsonSink {
    fn emit(&mut self, event: &CoreEvent) -> io::Result<()> {
        let line = serde_json::to_string(event)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        println!("{line}");
        Ok(())
    }
}
