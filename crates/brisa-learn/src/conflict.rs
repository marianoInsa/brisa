//! Detección determinista de conflictos contra habilidades activas (`DP-005`).

use crate::signature::{tokenize_filtered, SignatureKey};
use crate::skill_parser::ActiveSkill;
use crate::SkillScope;
use brisa_core::security::{sanitize_untrusted_text, Redactor};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    TriggerOverlap,
    RuleContradiction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictInfo {
    pub skill_id: String,
    pub skill_name: String,
    pub scope: SkillScope,
    pub kind: ConflictKind,
    pub detail: String,
}

const NEGATIONS: &[&str] = &[
    "no",
    "nunca",
    "jamas",
    "evita",
    "evitar",
    "prohibido",
    "prohibida",
    "sin",
];

/// Compara la firma/regla propuesta contra triggers y reglas vigentes.
pub fn detect_conflicts(
    signature: &SignatureKey,
    proposed_rule: &str,
    skills: &[ActiveSkill],
) -> Vec<ConflictInfo> {
    let mut proposed_tokens: BTreeSet<String> = signature.tokens().into_iter().collect();
    proposed_tokens.extend(tokenize_filtered(proposed_rule));

    let mut conflicts = Vec::new();
    for skill in skills {
        let overlap = skill.triggers.iter().find_map(|trigger| {
            let trigger_tokens: BTreeSet<String> = tokenize_filtered(trigger).into_iter().collect();
            if trigger_tokens.is_empty() {
                return None;
            }
            if trigger_tokens
                .iter()
                .all(|token| proposed_tokens.contains(token))
            {
                Some(trigger.clone())
            } else {
                None
            }
        });

        let contradiction = rules_contradict(proposed_rule, &skill.rule);
        if let Some(trigger) = overlap {
            let kind = if contradiction {
                ConflictKind::RuleContradiction
            } else {
                ConflictKind::TriggerOverlap
            };
            conflicts.push(ConflictInfo {
                skill_id: sanitize_untrusted_text(&skill.id),
                skill_name: sanitize_untrusted_text(&skill.name),
                scope: skill.scope,
                kind,
                detail: sanitize_untrusted_text(&format!(
                    "trigger '{}' solapa con habilidad activa",
                    sanitize_untrusted_text(&trigger)
                )),
            });
        } else if contradiction {
            conflicts.push(ConflictInfo {
                skill_id: sanitize_untrusted_text(&skill.id),
                skill_name: sanitize_untrusted_text(&skill.name),
                scope: skill.scope,
                kind: ConflictKind::RuleContradiction,
                detail: "polaridad opuesta sobre el mismo tema".to_string(),
            });
        }
    }
    conflicts
}

/// Sanea y redacta los campos expuestos de conflictos antes de persistir/mostrar (`DP-013`).
pub(crate) fn sanitize_conflicts(
    conflicts: &[ConflictInfo],
    redactor: &Redactor,
) -> Vec<ConflictInfo> {
    conflicts
        .iter()
        .map(|conflict| ConflictInfo {
            skill_id: clean_conflict_field(redactor, &conflict.skill_id),
            skill_name: clean_conflict_field(redactor, &conflict.skill_name),
            scope: conflict.scope,
            kind: conflict.kind,
            detail: clean_conflict_field(redactor, &conflict.detail),
        })
        .collect()
}

fn clean_conflict_field(redactor: &Redactor, text: &str) -> String {
    let sanitized = sanitize_untrusted_text(text);
    let redacted = redactor.redact(&sanitized);
    let clean = sanitize_untrusted_text(&redacted);
    let collapsed = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(280).collect()
}

fn rules_contradict(proposed: &str, existing: &str) -> bool {
    let proposed_tokens: BTreeSet<String> = tokenize_filtered(proposed).into_iter().collect();
    let existing_tokens: BTreeSet<String> = tokenize_filtered(existing).into_iter().collect();
    if proposed_tokens.is_empty() || existing_tokens.is_empty() {
        return false;
    }
    let shared = proposed_tokens.intersection(&existing_tokens).count();
    if shared == 0 {
        return false;
    }
    has_negation(&proposed_tokens) != has_negation(&existing_tokens)
}

fn has_negation(tokens: &BTreeSet<String>) -> bool {
    tokens
        .iter()
        .any(|token| NEGATIONS.contains(&token.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(triggers: &[&str], rule: &str) -> ActiveSkill {
        ActiveSkill {
            id: "rust-errors".into(),
            scope: SkillScope::Project,
            name: "rust-errors".into(),
            description: String::new(),
            triggers: triggers.iter().map(|t| (*t).to_string()).collect(),
            priority: None,
            rule: rule.to_string(),
        }
    }

    #[test]
    fn detects_trigger_overlap_and_contradiction() {
        let sig = SignatureKey::from_text("No uses unwrap en producción");
        let overlap = [skill(&["unwrap"], "Usa imágenes pequeñas")];
        let conflicts =
            detect_conflicts(&sig, "Evitar el patrón corregido: No uses unwrap", &overlap);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].skill_id, "rust-errors");
        assert_eq!(conflicts[0].kind, ConflictKind::TriggerOverlap);

        let opposite = [skill(&[], "Usa unwrap en producción")];
        let conflicts = detect_conflicts(
            &sig,
            "Evitar el patrón corregido: No uses unwrap",
            &opposite,
        );
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].kind, ConflictKind::RuleContradiction);

        let unrelated = [skill(&["docker"], "Usa imágenes pequeñas")];
        assert!(detect_conflicts(&sig, "No uses unwrap", &unrelated).is_empty());
    }
}
