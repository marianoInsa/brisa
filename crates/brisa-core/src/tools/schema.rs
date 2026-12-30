//! Catálogo fijo y determinista de las 5 herramientas núcleo (`OPT-005`, `OPT-006`).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// Devuelve la lista fija de 7 herramientas núcleo en orden estable (`OPT-005`, `OPT-006`).
pub fn core_tool_specs() -> Vec<CoreToolSpec> {
    vec![
        CoreToolSpec {
            name: "read_file".into(),
            description: "Lee un archivo dentro del workspace con rangos de líneas opcionales (1-indexado).".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Ruta relativa o dentro del workspace." },
                    "start_line": { "type": "integer", "minimum": 1 },
                    "end_line": { "type": "integer", "minimum": 1 }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        },
        CoreToolSpec {
            name: "edit_file".into(),
            description: "Edita un archivo reemplazando un bloque exacto único (old_text/new_text) o aplicando un patch unificado.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "old_text": { "type": "string" },
                    "new_text": { "type": "string" },
                    "patch": { "type": "string" }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        },
        CoreToolSpec {
            name: "write_file".into(),
            description: "Crea o sobrescribe atómicamente un archivo dentro del workspace.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["path", "content"],
                "additionalProperties": false
            }),
        },
        CoreToolSpec {
            name: "bash".into(),
            description: "Ejecuta un comando shell acotado en el workspace con aislamiento de credenciales y timeout.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string" },
                    "timeout_ms": { "type": "integer", "minimum": 100, "maximum": 300000 },
                    "cwd": { "type": "string" }
                },
                "required": ["command"],
                "additionalProperties": false
            }),
        },
        CoreToolSpec {
            name: "process".into(),
            description: "Gestiona procesos en segundo plano (start, status, logs, kill).".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["start", "status", "logs", "kill"] },
                    "job_id": { "type": "string" },
                    "command": { "type": "string" },
                    "cwd": { "type": "string" }
                },
                "required": ["action"],
                "additionalProperties": false
            }),
        },
        CoreToolSpec {
            name: "run_tests".into(),
            description: "Ejecuta la suite de tests del proyecto con runner estructurado anti-spoofing y veredicto determinista.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "runner": { "type": "string", "enum": ["auto", "cargo", "js", "pytest", "go", "generic"] },
                    "args": { "type": "array", "items": { "type": "string" } },
                    "cwd": { "type": "string" }
                },
                "additionalProperties": false
            }),
        },
        CoreToolSpec {
            name: "update_steps".into(),
            description: "Actualiza la lista viva de pasos del plan de trabajo para transparencia continua en terminal (`RF-041`).".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "steps": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": { "type": "string" },
                                "title": { "type": "string" },
                                "status": { "type": "string", "enum": ["pending", "in_progress", "done", "blocked", "skipped"] },
                                "note": { "type": "string" }
                            },
                            "required": ["title", "status"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["steps"],
                "additionalProperties": false
            }),
        },
    ]
}
