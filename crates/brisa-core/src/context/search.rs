//! Búsqueda nativa rápida en workspace usando `GitignoreFilter` + `memchr` (`OPT-009`).

use crate::platform::{open_file_nofollow, validate_relative_path};
use crate::security::{is_sensitive_path, sanitize_untrusted_text, Redactor};
use crate::tdd::glob::{glob_match, normalize_rel_path, GitignoreFilter};
use memchr::{memchr, memmem};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_SEARCH_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    pub needle: String,
    pub path_glob: Option<String>,
    pub max_hits: usize,
}

impl SearchQuery {
    pub fn new(needle: impl Into<String>) -> Self {
        Self {
            needle: needle.into(),
            path_glob: None,
            max_hits: 50,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub path: String,
    pub line: usize,
    pub snippet: String,
}

/// Busca `query.needle` en el workspace respetando `.gitignore`, omitiendo binarios, symlinks y rutas sensibles.
pub fn search_workspace(
    workspace_root: &Path,
    brisa_data_dir: Option<&Path>,
    query: &SearchQuery,
    redactor: &Redactor,
) -> Result<Vec<SearchHit>, std::io::Error> {
    if query.needle.is_empty() || query.max_hits == 0 {
        return Ok(Vec::new());
    }
    let gi_content = fs::read_to_string(workspace_root.join(".gitignore")).unwrap_or_default();
    let filter = GitignoreFilter::from_gitignore_str(&gi_content, Vec::new());
    let finder = memmem::Finder::new(query.needle.as_bytes());
    let mut hits = Vec::new();

    visit_dir(
        workspace_root,
        Path::new(""),
        brisa_data_dir,
        &filter,
        query,
        &finder,
        redactor,
        &mut hits,
    )?;

    Ok(hits)
}

#[allow(clippy::too_many_arguments)]
fn visit_dir(
    root: &Path,
    rel_dir: &Path,
    brisa_data_dir: Option<&Path>,
    filter: &GitignoreFilter,
    query: &SearchQuery,
    finder: &memmem::Finder<'_>,
    redactor: &Redactor,
    hits: &mut Vec<SearchHit>,
) -> Result<(), std::io::Error> {
    if hits.len() >= query.max_hits {
        return Ok(());
    }
    let abs_dir = if rel_dir.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel_dir)
    };
    let mut entries: Vec<_> = fs::read_dir(&abs_dir)?.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        if hits.len() >= query.max_hits {
            break;
        }
        let name = entry.file_name();
        let rel = if rel_dir.as_os_str().is_empty() {
            PathBuf::from(name)
        } else {
            rel_dir.join(name)
        };
        if validate_relative_path(&rel).is_err() {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if filter.is_ignored(&rel, true) {
                continue;
            }
            visit_dir(
                root,
                &rel,
                brisa_data_dir,
                filter,
                query,
                finder,
                redactor,
                hits,
            )?;
            continue;
        }
        if !meta.is_file() || meta.len() > MAX_SEARCH_FILE_BYTES {
            continue;
        }
        if filter.is_ignored(&rel, false)
            || is_sensitive_path(&rel, brisa_data_dir)
            || is_sensitive_path(&entry.path(), brisa_data_dir)
        {
            continue;
        }
        let norm = normalize_rel_path(&rel);
        if let Some(ref pat) = query.path_glob {
            if !glob_match(pat, &norm) {
                continue;
            }
        }
        let Ok(mut file) = open_file_nofollow(&entry.path()) else {
            continue;
        };
        let mut buf = Vec::new();
        if file.read_to_end(&mut buf).is_err() {
            continue;
        }
        // Omitir archivos binarios mediante detección rápida de byte NUL con `memchr`.
        if memchr(0, &buf).is_some() {
            continue;
        }
        if finder.find(&buf).is_none() {
            continue;
        }
        let text = String::from_utf8_lossy(&buf);
        for (idx, line) in text.lines().enumerate() {
            if finder.find(line.as_bytes()).is_some() {
                let clean = sanitize_untrusted_text(&redactor.redact(line.trim()));
                let snippet: String = clean.chars().take(200).collect();
                hits.push(SearchHit {
                    path: norm.clone(),
                    line: idx + 1,
                    snippet,
                });
                if hits.len() >= query.max_hits {
                    break;
                }
            }
        }
    }
    Ok(())
}
