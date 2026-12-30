//! Parser YAML-subset mínimo de `SKILL.md` (`DP-006`, `DP-014`).

use crate::error::LearnError;
use crate::SkillScope;
use brisa_core::platform::open_file_nofollow;
use brisa_core::security::sanitize_untrusted_text;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_SKILL_BYTES: usize = 64 * 1024;
const MAX_SKILL_ID_LEN: usize = 64;

/// Metadatos inspeccionados de un `SKILL.md` para validación y pinning (`DP-014`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SkillInspection {
    pub has_frontmatter: bool,
    pub name: Option<String>,
    pub description: Option<String>,
    pub schema: Option<String>,
    pub approved_at: Option<String>,
    pub priority: Option<String>,
    pub triggers: Vec<String>,
    pub evidence: Vec<String>,
    pub doctor: Option<String>,
    pub rule: String,
}

/// Habilidad activa parseada desde `SKILL.md` (nunca se modifica desde este módulo).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveSkill {
    pub id: String,
    pub scope: SkillScope,
    pub name: String,
    pub description: String,
    pub triggers: Vec<String>,
    pub priority: Option<String>,
    pub rule: String,
}

/// Carga habilidades activas de `global` (opcional), proyecto y `repo-private`.
pub fn load_active_skills(
    workspace_root: &Path,
    brisa_data_dir: &Path,
    repo_hash: &str,
    global_skills_dir: Option<&Path>,
) -> Result<Vec<ActiveSkill>, LearnError> {
    let mut skills = Vec::new();
    let roots: [(SkillScope, Option<PathBuf>); 3] = [
        (SkillScope::Global, global_skills_dir.map(Path::to_path_buf)),
        (
            SkillScope::Project,
            Some(workspace_root.join(".agents").join("skills")),
        ),
        (
            SkillScope::RepoPrivate,
            Some(
                brisa_data_dir
                    .join("projects")
                    .join(repo_hash)
                    .join("skills"),
            ),
        ),
    ];

    for (scope, root) in roots {
        let Some(root) = root else {
            continue;
        };
        if scope == SkillScope::Project
            && (!is_safe_directory(&workspace_root.join(".agents"))
                || !is_safe_directory(&workspace_root.join(".agents").join("skills")))
        {
            continue;
        }
        load_skills_from_root(&root, scope, &mut skills)?;
    }

    skills.sort_by(|a, b| (a.scope, &a.id).cmp(&(b.scope, &b.id)));
    Ok(skills)
}

fn load_skills_from_root(
    root: &Path,
    scope: SkillScope,
    out: &mut Vec<ActiveSkill>,
) -> Result<(), LearnError> {
    if !is_safe_directory(root) {
        return Ok(());
    }
    let Ok(canon_root) = fs::canonicalize(root) else {
        return Ok(());
    };
    let mut dirs: Vec<PathBuf> = fs::read_dir(root)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    dirs.sort();

    for dir in dirs {
        if !is_safe_directory(&dir) {
            continue;
        }
        let Some(id) = dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !is_safe_skill_id(id) {
            continue;
        }
        let skill_file = dir.join("SKILL.md");
        let Ok(canon_file) = fs::canonicalize(&skill_file) else {
            continue;
        };
        if !canon_file.starts_with(&canon_root) {
            continue;
        }
        let Some(bytes) = read_skill_file_bounded(&skill_file) else {
            continue;
        };
        let Ok(raw) = String::from_utf8(bytes) else {
            continue;
        };
        if let Some(skill) = parse_skill_md(id, scope, &raw) {
            if crate::skill_store::contains_policy_override(&raw)
                || crate::skill_store::contains_policy_override(&skill.id)
                || crate::skill_store::contains_policy_override(&skill.name)
                || crate::skill_store::contains_policy_override(&skill.description)
                || crate::skill_store::contains_policy_override(&skill.rule)
                || skill
                    .triggers
                    .iter()
                    .any(|trigger| crate::skill_store::contains_policy_override(trigger))
            {
                continue;
            }
            out.push(skill);
        }
    }
    Ok(())
}

pub(crate) fn is_safe_directory(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Ok(meta) if meta.file_type().is_dir() && !meta.file_type().is_symlink())
}

pub(crate) fn is_safe_skill_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_SKILL_ID_LEN
        && !id.starts_with('-')
        && !id.ends_with('-')
        && id
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
}

/// Lee `SKILL.md` con `O_NOFOLLOW` y tope estricto de bytes.
pub(crate) fn read_skill_file_bounded(path: &Path) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink()
        || !meta.file_type().is_file()
        || meta.len() > MAX_SKILL_BYTES as u64
    {
        return None;
    }
    let mut file = open_file_nofollow(path).ok()?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.by_ref()
        .take((MAX_SKILL_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_SKILL_BYTES {
        return None;
    }
    Some(bytes)
}

/// Parsea una skill individual aplicando tope de tamaño y saneado ANSI/bidi.
pub fn parse_skill_md(id: &str, scope: SkillScope, raw: &str) -> Option<ActiveSkill> {
    if raw.len() > MAX_SKILL_BYTES {
        return None;
    }
    let clean = sanitize_untrusted_text(raw);
    if clean.len() > MAX_SKILL_BYTES {
        return None;
    }

    let (frontmatter, body) = split_frontmatter(&clean);
    let (scalars, lists) = parse_yaml_subset(frontmatter);

    let name = scalars
        .get("name")
        .cloned()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| id.to_string());
    let description = scalars.get("description").cloned().unwrap_or_default();
    let priority = scalars.get("metadata.brisa.priority").cloned();

    let mut triggers = lists
        .get("metadata.brisa.triggers")
        .cloned()
        .unwrap_or_default();
    if triggers.is_empty() {
        if let Some(raw_triggers) = scalars.get("metadata.brisa.triggers") {
            triggers = raw_triggers
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
        }
    }
    triggers.retain(|t| !t.is_empty());
    triggers.sort();
    triggers.dedup();

    let rule = extract_rule(body);

    Some(ActiveSkill {
        id: id.to_string(),
        scope,
        name,
        description,
        triggers,
        priority,
        rule,
    })
}

/// Inspecciona frontmatter y cuerpo sin rechazar skills externas sin `metadata.brisa`.
pub(crate) fn inspect_skill_md(raw: &str) -> Option<SkillInspection> {
    if raw.len() > MAX_SKILL_BYTES {
        return None;
    }
    let clean = sanitize_untrusted_text(raw);
    if clean.len() > MAX_SKILL_BYTES {
        return None;
    }
    let has_frontmatter = clean
        .split_inclusive('\n')
        .next()
        .map(|line| line.trim() == "---")
        .unwrap_or(false);
    let (frontmatter, body) = split_frontmatter(&clean);
    let (scalars, lists) = if has_frontmatter {
        parse_yaml_subset(frontmatter)
    } else {
        (BTreeMap::new(), BTreeMap::new())
    };

    let collect_list = |key: &str| -> Vec<String> {
        let mut values = lists.get(key).cloned().unwrap_or_default();
        if values.is_empty() {
            if let Some(raw_list) = scalars.get(key) {
                values = raw_list
                    .split(',')
                    .map(|item| item.trim().to_string())
                    .filter(|item| !item.is_empty())
                    .collect();
            }
        }
        values.retain(|item| !item.is_empty());
        values
    };

    let mut triggers = collect_list("metadata.brisa.triggers");
    triggers.sort();
    triggers.dedup();

    Some(SkillInspection {
        has_frontmatter,
        name: scalars.get("name").cloned(),
        description: scalars.get("description").cloned(),
        schema: scalars.get("metadata.brisa.schema").cloned(),
        approved_at: scalars.get("metadata.brisa.approved_at").cloned(),
        priority: scalars.get("metadata.brisa.priority").cloned(),
        triggers,
        evidence: collect_list("metadata.brisa.evidence"),
        doctor: scalars.get("metadata.brisa.doctor").cloned(),
        rule: extract_rule(body),
    })
}

fn split_frontmatter(clean: &str) -> (&str, &str) {
    let mut lines = clean.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return ("", clean);
    };
    if first.trim() != "---" {
        return ("", clean);
    }
    let front_start = first.len();
    let mut offset = front_start;
    for line in lines {
        if line.trim() == "---" {
            let front = &clean[front_start..offset];
            let body_start = offset + line.len();
            let body = clean.get(body_start..).unwrap_or("");
            return (front, body);
        }
        offset += line.len();
    }
    ("", clean)
}

fn parse_yaml_subset(front: &str) -> (BTreeMap<String, String>, BTreeMap<String, Vec<String>>) {
    let mut scalars = BTreeMap::new();
    let mut lists: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut stack: Vec<(usize, String)> = Vec::new();

    for line in front.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if let Some(item) = trimmed.strip_prefix("- ") {
            let path = stack
                .iter()
                .map(|(_, key)| key.as_str())
                .collect::<Vec<_>>()
                .join(".");
            if !path.is_empty() {
                lists.entry(path).or_default().push(unquote(item.trim()));
            }
            continue;
        }

        while let Some((top_indent, _)) = stack.last() {
            if indent <= *top_indent {
                stack.pop();
            } else {
                break;
            }
        }

        let Some((raw_key, raw_value)) = trimmed.split_once(':') else {
            continue;
        };
        let key = raw_key.trim();
        if key.is_empty() {
            continue;
        }
        let path = if stack.is_empty() {
            key.to_string()
        } else {
            format!(
                "{}.{key}",
                stack
                    .iter()
                    .map(|(_, k)| k.as_str())
                    .collect::<Vec<_>>()
                    .join(".")
            )
        };
        let value = raw_value.trim();
        if value.is_empty() {
            stack.push((indent, key.to_string()));
        } else if value.starts_with('[') && value.ends_with(']') {
            let inner = &value[1..value.len() - 1];
            let items: Vec<String> = inner
                .split(',')
                .map(|v| unquote(v.trim()))
                .filter(|v| !v.is_empty())
                .collect();
            lists.insert(path, items);
        } else {
            scalars.insert(path, unquote(value));
        }
    }

    (scalars, lists)
}

fn unquote(value: &str) -> String {
    let trimmed = value.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

fn extract_rule(body: &str) -> String {
    let mut lines = body.lines();
    let mut in_rule = false;
    let mut out = Vec::new();
    for line in &mut lines {
        let trimmed = line.trim();
        if in_rule {
            if trimmed.starts_with("## ") {
                break;
            }
            out.push(line);
        } else if let Some(heading) = trimmed.strip_prefix("## ") {
            if heading.trim().eq_ignore_ascii_case("regla") {
                in_rule = true;
            }
        }
    }
    out.join("\n").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frontmatter_triggers_priority_and_rule() {
        let raw = r#"---
name: rust-errors
description: Manejo de errores
metadata:
  brisa:
    schema: 1
    triggers:
      - unwrap
      - panics
    priority: high
---
# Skill
## Regla
No uses unwrap en producción.
## Otra
Ignorar.
"#;
        let skill = parse_skill_md("rust-errors", SkillScope::Project, raw).expect("skill");
        assert_eq!(skill.name, "rust-errors");
        assert_eq!(skill.triggers, vec!["panics", "unwrap"]);
        assert_eq!(skill.priority.as_deref(), Some("high"));
        assert_eq!(skill.rule, "No uses unwrap en producción.");
    }

    #[test]
    fn parses_same_indent_yaml_list() {
        let raw = "---\nname: compact\ndescription: x\nmetadata:\n  brisa:\n    triggers:\n    - unwrap\n    - panics\n    priority: low\n---\n## Regla\nUsa Result.\n";
        let skill = parse_skill_md("compact", SkillScope::RepoPrivate, raw).expect("skill");
        assert_eq!(skill.triggers, vec!["panics", "unwrap"]);
        assert_eq!(skill.priority.as_deref(), Some("low"));
    }

    #[test]
    fn rejects_oversized_and_sanitizes_ansi_bidi() {
        let big = format!(
            "---\nname: big\n---\n## Regla\n{}",
            "x".repeat(MAX_SKILL_BYTES)
        );
        assert!(parse_skill_md("big", SkillScope::Project, &big).is_none());

        let dirty = "---\nname: dirty\ndescription: ok \u{202E}evil \x1b[31mred\x1b[0m\n---\n## Regla\nUsa \u{202E}esto\x1b]0;t\x07\n";
        let skill = parse_skill_md("dirty", SkillScope::Global, dirty).expect("skill");
        assert!(!skill.description.contains('\u{202E}'));
        assert!(!skill.description.contains('\x1b'));
        assert!(!skill.rule.contains('\u{202E}'));
        assert!(!skill.rule.contains('\x1b'));
    }
}
