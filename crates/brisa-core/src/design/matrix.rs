//! Validador de Matriz de Decisión (`05-decision-matrix.json`) con reglas anti-sicofancia (`ADR-009`).

use super::HddError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JudgmentTag {
    Neutral,
    Challenge,
    Blocking,
    Desirable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateApproach {
    pub id: String,
    pub title: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatrixCell {
    pub criterion: String,
    pub approach_id: String,
    pub objective_aspect_text: String,
    pub judgment_tag: JudgmentTag,
    pub inline_questions: Vec<String>,
}

/// 6. `05-decision-matrix.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionMatrixArtifact {
    pub decision_question: String,
    pub salient_criteria: Vec<String>,
    pub candidate_approaches: Vec<CandidateApproach>,
    pub matrix_cells: Vec<MatrixCell>,
    pub document_of_despair: String,
}

pub fn validate_decision_matrix(
    matrix: &DecisionMatrixArtifact,
    modifies_existing_code: bool,
) -> Result<(), HddError> {
    if matrix.decision_question.trim().is_empty() || matrix.salient_criteria.is_empty() {
        return Err(HddError::MatrixInvalid(
            "la matriz requiere decision_question y salient_criteria".into(),
        ));
    }

    let unique_ids: BTreeSet<&str> = matrix
        .candidate_approaches
        .iter()
        .map(|a| a.id.as_str())
        .collect();
    if unique_ids.len() < 2 {
        return Err(HddError::MatrixInvalid(
            "05-decision-matrix.json exige >= 2 alternativas estructuralmente distintas".into(),
        ));
    }

    if modifies_existing_code && !unique_ids.contains("status_quo") {
        return Err(HddError::MatrixInvalid(
            "modificar código existente exige incluir alternativa 'status_quo'".into(),
        ));
    }

    if matrix.document_of_despair.trim().is_empty() {
        return Err(HddError::MatrixInvalid(
            "document_of_despair es obligatorio".into(),
        ));
    }

    let mut has_question_marker = false;
    for approach in &matrix.candidate_approaches {
        let cells: Vec<&MatrixCell> = matrix
            .matrix_cells
            .iter()
            .filter(|c| c.approach_id == approach.id)
            .collect();
        if cells.is_empty() {
            return Err(HddError::MatrixInvalid(format!(
                "enfoque '{}' no tiene celdas evaluadas",
                approach.id
            )));
        }
        let has_tradeoff = cells.iter().any(|c| {
            matches!(
                c.judgment_tag,
                JudgmentTag::Challenge | JudgmentTag::Blocking
            )
        });
        if !has_tradeoff {
            return Err(HddError::MatrixInvalid(format!(
                "columna '{}' es 'totalmente verde' sin ningún challenge/blocking (sesgo anti-sicofancia)",
                approach.id
            )));
        }
        for c in cells {
            if c.objective_aspect_text.contains('?')
                || c.inline_questions.iter().any(|q| q.contains('?'))
            {
                has_question_marker = true;
            }
        }
    }

    if !has_question_marker {
        return Err(HddError::MatrixInvalid(
            "la matriz exige al menos un marcador '?' en preguntas o aspectos".into(),
        ));
    }

    Ok(())
}
