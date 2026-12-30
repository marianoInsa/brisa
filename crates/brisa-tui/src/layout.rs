//! Renderizado responsivo `80x24+` con 2 pestañas, jerarquía invertida (`DP-021`) y modales.

use crate::app::{ActiveModal, ActiveTab, AppState};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap},
    Frame,
};

pub fn render_ui(frame: &mut Frame, state: &AppState) {
    let area = frame.area();
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Barra superior 2 pestañas
            Constraint::Min(10),   // Contenido principal + secundario
            Constraint::Length(1), // Barra inferior de atajos / estado
        ])
        .split(area);

    render_top_bar(frame, root[0], state);

    match state.tab {
        ActiveTab::Copilot => render_copilot_view(frame, root[1], state),
        ActiveTab::Autonomous => render_autonomous_view(frame, root[1], state),
    }

    render_footer(frame, root[2], state);

    match state.modal {
        ActiveModal::None => {}
        ActiveModal::Skills => render_skills_modal(frame, area, state),
        ActiveModal::Quotas => render_quotas_modal(frame, area, state),
        ActiveModal::Hdd => render_hdd_modal(frame, area, state),
        ActiveModal::DecisionMatrix => render_decision_matrix_modal(frame, area, state),
    }
}

fn render_top_bar(frame: &mut Frame, area: Rect, state: &AppState) {
    let cop_style = if state.tab == ActiveTab::Copilot {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Gray)
    };
    let aut_style = if state.tab == ActiveTab::Autonomous {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Gray)
    };

    let skills_label = if state.pending_skill_proposals > 0 {
        format!(" [Ctrl+K: Skills(*{})]", state.pending_skill_proposals)
    } else {
        " [Ctrl+K: Skills]".into()
    };

    let mut spans = vec![
        Span::styled(" [1:COPILOTO] ", cop_style),
        Span::raw(" "),
        Span::styled(" [2:AUTONOMO] ", aut_style),
        Span::styled(skills_label, Style::default().fg(Color::DarkGray)),
        Span::styled(" [q: Cuotas]", Style::default().fg(Color::DarkGray)),
    ];
    if let Some(ref badge) = state.copilot.tdd_badge {
        let color = match badge.as_str() {
            "RED" | "CIRCUIT" => Color::Red,
            "STUB" | "AMEND" => Color::Yellow,
            "REFACTOR" => Color::Cyan,
            _ => Color::Green,
        };
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            format!("[TDD: {badge}]"),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_copilot_view(frame: &mut Frame, area: Rect, state: &AppState) {
    // En >= 120 cols mostramos tokens/cuotas en panel lateral derecho (~25%); en < 120 cols abajo (4 líneas).
    let (main_area, telemetry_area) = if area.width >= 120 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(75), Constraint::Percentage(25)])
            .split(area);
        (cols[0], cols[1])
    } else {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(8), Constraint::Length(4)])
            .split(area);
        (rows[0], rows[1])
    };

    let cop_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(5),    // Stream de colaboración en vivo
            Constraint::Length(3), // Composer + cola
        ])
        .split(main_area);

    let mut lines: Vec<Line> = state
        .copilot
        .transcript
        .iter()
        .map(|l| Line::from(l.as_str()))
        .collect();
    if !state.copilot.reasoning_line.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("[razonando] {}", state.copilot.reasoning_line),
            Style::default().fg(Color::DarkGray),
        )));
    }
    if !state.copilot.streaming_line.is_empty() {
        lines.push(Line::from(state.copilot.streaming_line.as_str()));
    }
    if let Some(ref tool) = state.copilot.active_tool {
        lines.push(Line::from(Span::styled(
            format!("[tool] {tool}"),
            Style::default().fg(Color::Yellow),
        )));
    }
    if let Some(ref hint) = state.copilot.hdd.escalation_hint {
        lines.push(Line::from(Span::styled(
            format!("[HDD] {hint}"),
            Style::default().fg(Color::Yellow),
        )));
    }
    if lines.is_empty() {
        lines.push(Line::from(
            "Brisa lista. Escribe una instruccion y presiona Enter.",
        ));
    }

    let pause_tag = if state.copilot.paused {
        " [PAUSADO]"
    } else {
        ""
    };
    let busy_tag = if state.copilot.agent_busy {
        " [TRABAJANDO]"
    } else {
        ""
    };
    let spec_tag = state
        .copilot
        .hdd
        .spec_hash_short
        .as_deref()
        .map(|h| format!(" spec:{h}"))
        .unwrap_or_default();
    let title = format!(
        " Colaboracion en Vivo (HDD: {}/{}{spec_tag}){pause_tag}{busy_tag} ",
        state.copilot.hdd.profile, state.copilot.hdd.phase
    );
    let stream_widget = Paragraph::new(lines)
        .block(Block::default().borders(Borders::ALL).title(title))
        .wrap(Wrap { trim: false });
    frame.render_widget(stream_widget, cop_chunks[0]);

    let queue_tag = if state.copilot.queued_messages.is_empty() {
        String::new()
    } else {
        format!(" [Cola: {}]", state.copilot.queued_messages.len())
    };
    let composer_title =
        format!(" Composer{queue_tag} (Enter=cola, Up=recuperar, Ctrl+G=steer, Alt+H=HDD) ");
    let composer = Paragraph::new(format!("> {}", state.copilot.composer_draft))
        .block(Block::default().borders(Borders::ALL).title(composer_title));
    frame.render_widget(composer, cop_chunks[1]);

    render_quota_block(frame, telemetry_area, state, false);
}

fn render_autonomous_view(frame: &mut Frame, area: Rect, state: &AppState) {
    // Jerarquía invertida (DP-021): ~68% dashboard 5 etapas + tokens/cuotas, ~32% feed vivo.
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),      // 5 etapas de la fábrica
            Constraint::Percentage(48), // Flujos + bloque prominente de tokens/cuotas
            Constraint::Min(6),         // Feed vivo secundario (~32%)
        ])
        .split(area);

    let [s0, s1, s2, s3, s4] = state.autonomous.stage_counts;
    let mode_label = if state.autonomous.auto_land {
        "AUTO-LAND"
    } else {
        "SUPERVISED"
    };
    let stages_text = format!(
        " Plan:{s0} | Dev:{s1} | Verify:{s2} | Decision:{s3} | Merged:{s4}   Modo:[{mode_label}] (Shift+S)"
    );
    let stages = Paragraph::new(stages_text).block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Fabrica Verification-First (5 Etapas) "),
    );
    frame.render_widget(stages, rows[0]);

    let mid = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
        .split(rows[1]);

    let flow_items: Vec<ListItem> = if state.autonomous.flows.is_empty() {
        vec![ListItem::new("Sin flujos autonomos activos.")]
    } else {
        state
            .autonomous
            .flows
            .iter()
            .enumerate()
            .map(|(idx, f)| {
                let prefix = if idx == state.autonomous.selected_flow {
                    ">"
                } else {
                    " "
                };
                let alert = f.alert.as_deref().unwrap_or("ok");
                ListItem::new(format!(
                    "{prefix} {} [{}] {}% Ctx:{}% ({alert})",
                    f.id, f.stage, f.progress_pct, f.ctx_pct
                ))
            })
            .collect()
    };
    let flows =
        List::new(flow_items).block(Block::default().borders(Borders::ALL).title(" Flujos "));
    frame.render_widget(flows, mid[0]);

    render_quota_block(frame, mid[1], state, true);

    let selected_worker = state
        .autonomous
        .flows
        .get(state.autonomous.selected_flow)
        .map(|f| f.worker.as_str());
    let feed_items: Vec<ListItem> = state
        .autonomous
        .activity_feed
        .iter()
        .filter(|a| {
            !state.autonomous.filter_to_selected
                || selected_worker.map(|w| w == a.worker).unwrap_or(true)
        })
        .rev()
        .take(20)
        .map(|a| ListItem::new(format!("[{}] {}: {}", a.worker, a.kind, a.summary)))
        .collect();
    let filter_tag = if state.autonomous.filter_to_selected {
        "filtrado (f)"
    } else {
        "todos (f)"
    };
    let feed = List::new(feed_items).block(
        Block::default()
            .borders(Borders::ALL)
            .title(format!(" Actividad de Agentes [{filter_tag}] ")),
    );
    frame.render_widget(feed, rows[2]);
}

fn render_quota_block(frame: &mut Frame, area: Rect, state: &AppState, prominent: bool) {
    let m = &state.metrics;
    let mut lines = vec![Line::from(format!(
        "Ctx:{}% | Cache:{}% | In:{} Out:{} | ${:.4}",
        m.ctx_pct, m.cache_hit_pct, m.input_tokens, m.output_tokens, m.cost_usd
    ))];
    if state.quotas.is_empty() {
        lines.push(Line::from("Cuotas: sin actividad HTTP aun"));
    } else {
        for q in &state.quotas {
            let max_pct = q.rpm_pct.max(q.tpm_pct);
            let style = if q.alert_429 || max_pct >= 95 {
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
            } else if max_pct >= 80 {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default().fg(Color::Green)
            };
            let tag = if q.alert_429 { " [429]" } else { "" };
            lines.push(Line::from(Span::styled(
                format!(
                    "{}: RPM {}% TPM {}%{tag}",
                    q.provider_id, q.rpm_pct, q.tpm_pct
                ),
                style,
            )));
        }
    }
    let title = if prominent {
        " Tokens y Cuotas (Prominente) "
    } else {
        " Tokens / Cuotas "
    };
    let widget = Paragraph::new(lines)
        .block(Block::default().borders(Borders::ALL).title(title))
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn render_footer(frame: &mut Frame, area: Rect, state: &AppState) {
    let msg = state
        .status_banner
        .as_deref()
        .unwrap_or("Ctrl+P/Alt+1/Alt+2: Cambiar modo | Ctrl+Space: Pausa | Ctrl+C: Salir");
    frame.render_widget(
        Paragraph::new(msg).style(Style::default().fg(Color::DarkGray)),
        area,
    );
}

fn render_skills_modal(frame: &mut Frame, area: Rect, state: &AppState) {
    let popup = centered_rect(70, 60, area);
    frame.render_widget(Clear, popup);
    let mut lines = vec![
        Line::from(format!(
            "Propuestas pendientes: {}",
            state.pending_skill_proposals
        )),
        Line::from("Habilidades activas:"),
    ];
    if state.copilot.active_skills.is_empty() {
        lines.push(Line::from("  (ninguna activa en esta sesion)"));
    } else {
        for s in &state.copilot.active_skills {
            lines.push(Line::from(format!("  - {s}")));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from("[Esc] Cerrar"));
    let block = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Gestor de Habilidades (Ctrl+K) "),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(block, popup);
}

fn render_quotas_modal(frame: &mut Frame, area: Rect, state: &AppState) {
    let popup = centered_rect(70, 60, area);
    frame.render_widget(Clear, popup);
    let mut lines = vec![Line::from(format!(
        "Uso actual: Ctx {}% | In {} | Out {} | CacheRead {} | ${:.5}",
        state.metrics.ctx_pct,
        state.metrics.input_tokens,
        state.metrics.output_tokens,
        state.metrics.cache_read_tokens,
        state.metrics.cost_usd
    ))];
    for q in &state.quotas {
        lines.push(Line::from(format!(
            "- {}: RPM {}% | TPM {}% | 429={} | reset={}",
            q.provider_id, q.rpm_pct, q.tpm_pct, q.alert_429, q.reset_hint
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from("[Esc] Cerrar"));
    let block = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Detalle de Cuotas y Metricas (q) "),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(block, popup);
}

fn render_hdd_modal(frame: &mut Frame, area: Rect, state: &AppState) {
    let popup = centered_rect(76, 65, area);
    frame.render_widget(Clear, popup);
    let h = &state.copilot.hdd;
    let mut lines = vec![
        Line::from(format!("Perfil: {} | Fase: {}", h.profile, h.phase)),
        Line::from(format!(
            "spec_hash: {} | Backtracks: {}",
            h.spec_hash_short.as_deref().unwrap_or("(sin sellar)"),
            h.backtrack_count
        )),
        Line::from(""),
        Line::from("Buzon hammock-inbox:"),
    ];
    if h.inbox_items.is_empty() {
        lines.push(Line::from("  (vacio; usa /inbox <idea> para capturar)"));
    } else {
        for item in h.inbox_items.iter().rev().take(6) {
            lines.push(Line::from(format!("  {item}")));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from("[Tab] Cambiar perfil | [Esc] Cerrar"));
    let block = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Motor HDD y Buzon (Alt+H) "),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(block, popup);
}

fn render_decision_matrix_modal(frame: &mut Frame, area: Rect, state: &AppState) {
    let popup = centered_rect(82, 70, area);
    frame.render_widget(Clear, popup);
    let mut lines = Vec::new();
    if let Some(ref m) = state.copilot.decision_matrix {
        lines.push(Line::from(format!("Pregunta: {}", m.question)));
        lines.push(Line::from(format!(
            "Criterio | {}",
            m.approaches.join(" | ")
        )));
        for (idx, crit) in m.criteria.iter().enumerate() {
            let row_vals = m.rows.get(idx).map(|r| r.join(" | ")).unwrap_or_default();
            lines.push(Line::from(format!("{crit} | {row_vals}")));
        }
    } else {
        lines.push(Line::from(
            "Aun no hay Matriz de Decision (05-decision-matrix.json) en esta sesion.",
        ));
    }
    lines.push(Line::from(""));
    lines.push(Line::from("[Esc] Cerrar"));
    let block = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Matriz de Decision HDD (Alt+M) "),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(block, popup);
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1])[1]
}
