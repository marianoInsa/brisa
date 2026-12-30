//! Serialización JSON determinista y cálculo de huella de prefijo cacheable (`OPT-005`).

use crate::canonical::{CanonicalRequest, ToolSpec};
use crate::LlmError;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Reconstruye recursivamente un `serde_json::Value` ordenando todas las claves de objeto (`BTreeMap`).
pub fn canonicalize_json(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut sorted = serde_json::Map::new();
            let ordered: BTreeMap<&String, &serde_json::Value> = map.iter().collect();
            for (k, v) in ordered {
                sorted.insert(k.clone(), canonicalize_json(v));
            }
            serde_json::Value::Object(sorted)
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(canonicalize_json).collect())
        }
        other => other.clone(),
    }
}

/// Serializa un `serde_json::Value` garantizando orden lexicográfico en todos los niveles.
pub fn to_deterministic_json(value: &serde_json::Value) -> Result<String, LlmError> {
    let canonical = canonicalize_json(value);
    serde_json::to_string(&canonical).map_err(|err| LlmError::Serialization(err.to_string()))
}

#[derive(Serialize)]
struct StablePrefixView<'a> {
    model: &'a str,
    system_prompt: &'a str,
    tools: Vec<ToolSpec>,
    stable_messages: &'a [crate::canonical::CanonicalMessage],
}

/// Calcula el SHA-256 hexadecimal del prefijo estable (`system_prompt`, `tools` ordenadas, `stable_messages`).
///
/// Ignora `ephemeral_tail` para verificar que el prefijo cacheable permanece idéntico byte a byte (`OPT-005`).
pub fn prefix_sha256_hex(req: &CanonicalRequest) -> Result<String, LlmError> {
    let mut sorted_tools: Vec<ToolSpec> = req
        .tools
        .iter()
        .map(|tool| ToolSpec {
            name: tool.name.clone(),
            description: tool.description.clone(),
            input_schema: canonicalize_json(&tool.input_schema),
        })
        .collect();
    sorted_tools.sort_by(|a, b| a.name.cmp(&b.name));

    let view = StablePrefixView {
        model: &req.model,
        system_prompt: &req.system_prompt,
        tools: sorted_tools,
        stable_messages: &req.stable_messages,
    };

    let raw_value =
        serde_json::to_value(view).map_err(|err| LlmError::Serialization(err.to_string()))?;
    let json = to_deterministic_json(&raw_value)?;

    let digest = Sha256::digest(json.as_bytes());
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok(hex)
}
