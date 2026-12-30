//! Firma canónica normalizada y similitud Jaccard (`DP-011`, `ADR-005`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Umbral de similitud para agrupar variantes de una misma corrección (`ADR-005`).
pub const JACCARD_THRESHOLD: f32 = 0.70;

/// Firma canónica normalizada: tokens en minúsculas, sin acentos, ordenados y deduplicados.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignatureKey(pub String);

impl SignatureKey {
    /// Construye una firma canónica determinista a partir de texto libre.
    pub fn from_text(text: &str) -> Self {
        let mut tokens = tokenize_filtered(text);
        if tokens.is_empty() {
            tokens = tokenize_all(text);
        }
        tokens.sort();
        tokens.dedup();
        Self(tokens.join(" "))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Tokens normalizados que componen la firma.
    pub fn tokens(&self) -> Vec<String> {
        self.0.split_whitespace().map(str::to_string).collect()
    }

    /// Similitud Jaccard entre conjuntos de tokens (`0.0..=1.0`).
    pub fn jaccard(&self, other: &Self) -> f32 {
        let a: BTreeSet<&str> = self.0.split_whitespace().collect();
        let b: BTreeSet<&str> = other.0.split_whitespace().collect();
        if a.is_empty() && b.is_empty() {
            return 1.0;
        }
        let inter = a.intersection(&b).count();
        let union = a.union(&b).count();
        if union == 0 {
            0.0
        } else {
            inter as f32 / union as f32
        }
    }

    pub fn is_similar(&self, other: &Self) -> bool {
        self.jaccard(other) >= JACCARD_THRESHOLD
    }
}

/// Minúsculas + plegado de acentos usado por firma y heurísticas de corrección.
pub(crate) fn normalize_match_text(input: &str) -> String {
    input
        .chars()
        .flat_map(char::to_lowercase)
        .map(fold_accent)
        .collect()
}

fn fold_accent(c: char) -> char {
    match c {
        'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        _ => c,
    }
}

fn tokenize_all(input: &str) -> Vec<String> {
    normalize_match_text(input)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

pub(crate) fn tokenize_filtered(input: &str) -> Vec<String> {
    normalize_match_text(input)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty() && !is_stopword(t))
        .map(str::to_string)
        .collect()
}

fn is_stopword(token: &str) -> bool {
    const STOPWORDS: &[&str] = &[
        "a",
        "al",
        "an",
        "and",
        "are",
        "as",
        "con",
        "corrige",
        "corregir",
        "corrije",
        "de",
        "del",
        "dije",
        "el",
        "en",
        "entendiste",
        "equivocaste",
        "equivocado",
        "es",
        "esa",
        "ese",
        "eso",
        "esta",
        "este",
        "esto",
        "estas",
        "estos",
        "favor",
        "for",
        "in",
        "is",
        "it",
        "la",
        "las",
        "le",
        "les",
        "lo",
        "los",
        "mas",
        "me",
        "mi",
        "mis",
        "muy",
        "o",
        "of",
        "or",
        "para",
        "please",
        "por",
        "porfa",
        "que",
        "realidad",
        "se",
        "son",
        "su",
        "sus",
        "te",
        "that",
        "the",
        "this",
        "to",
        "tu",
        "tus",
        "un",
        "una",
        "unas",
        "unos",
        "vuelve",
        "ya",
    ];
    STOPWORDS.contains(&token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_accents_and_groups_similar_variants() {
        let a = SignatureKey::from_text("No uses unwrap en producción, por favor");
        let b = SignatureKey::from_text("En realidad no uses unwrap producción");
        assert_eq!(a.as_str(), "no produccion unwrap uses");
        assert!(a.is_similar(&b), "jaccard={}", a.jaccard(&b));
        assert!(a.jaccard(&b) >= JACCARD_THRESHOLD);
    }

    #[test]
    fn separates_unrelated_topics() {
        let a = SignatureKey::from_text("Corrige el puerto a 9090");
        let b = SignatureKey::from_text("Falta la sección de instalación");
        assert!(!a.is_similar(&b));
    }

    #[test]
    fn empty_signatures_are_stable() {
        let empty = SignatureKey::from_text("   ...   ");
        assert!(empty.is_empty());
        assert_eq!(empty.jaccard(&empty), 1.0);
    }
}
