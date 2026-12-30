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
        ActiveModal::Progress => render_progress_modal(frame, area, state),
        ActiveModal::EvidenceDetail => render_evidence_modal(frame, area, state),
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
    // En >= 120 cols mostramos tokens/cuotas + Progreso Vivo en panel lateral derecho (~25%); en < 120 cols abajo.
    let wide = area.width >= 120;
    let (main_area, telemetry_area) = if wide {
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

    let cop_chunks = if wide {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(5),    // Stream de colaboración en vivo
                Constraint::Length(1), // Habilidades activas en sesión (RF-015)
                Constraint::Length(3), // Composer + cola
            ])
            .split(main_area)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(5),    // Stream de colaboración en vivo
                Constraint::Length(1), // Habilidades activas en sesión (RF-015)
                Constraint::Length(1), // Franja compacta de progreso (80x24)
                Constraint::Length(3), // Composer + cola
            ])
            .split(main_area)
    };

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
    render_active_skills_strip(frame, cop_chunks[1], state);
    let composer_idx = if wide {
        2
    } else {
        render_compact_progress_strip(frame, cop_chunks[2], &state.copilot.progress);
        3
    };
    let composer = Paragraph::new(format!("> {}", state.copilot.composer_draft))
        .block(Block::default().borders(Borders::ALL).title(composer_title));
    frame.render_widget(composer, cop_chunks[composer_idx]);

    if wide {
        let side = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
            .split(telemetry_area);
        render_quota_block(frame, side[0], state, false);
        render_progress_block(frame, side[1], &state.copilot.progress);
    } else {
        render_quota_block(frame, telemetry_area, state, false);
    }
}

fn render_autonomous_view(frame: &mut Frame, area: Rect, state: &AppState) {
    // Jerarquía invertida (DP-021): ~68% dashboard 5 etapas + Tarjeta Evidencia + tokens/cuotas, ~32% feed vivo.
    let has_alert = !state.autonomous.alerts.is_empty() || state.autonomous.circuit_breaker_open;
    let rows = if has_alert {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),      // Tira de alerta crítica prioritaria
                Constraint::Length(3),      // 5 etapas de la fábrica
                Constraint::Length(2),      // Métricas de aprendizaje (KB-029)
                Constraint::Percentage(46), // Flujos + Evidencia + bloque prominente de tokens/cuotas
                Constraint::Min(5),         // Feed vivo secundario (~32%)
            ])
            .split(area)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),      // 5 etapas de la fábrica
                Constraint::Length(2),      // Métricas de aprendizaje (KB-029)
                Constraint::Percentage(48), // Flujos + Evidencia + bloque prominente de tokens/cuotas
                Constraint::Min(6),         // Feed vivo secundario (~32%)
            ])
            .split(area)
    };

    let (stages_rect, learn_rect, mid_rect, feed_rect) = if has_alert {
        render_autonomous_alert_strip(frame, rows[0], state);
        (rows[1], rows[2], rows[3], rows[4])
    } else {
        (rows[0], rows[1], rows[2], rows[3])
    };
    render_learn_metrics_strip(frame, learn_rect, &state.learn_metrics);

    let [s0, s1, s2, s3, s4] = state.autonomous.stage_counts;
    let mode_label = if state.autonomous.circuit_breaker_open {
        "CIRCUIT OPEN"
    } else if state.autonomous.auto_land {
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
    frame.render_widget(stages, stages_rect);

    let wide = area.width >= 120;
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
                let step_info = state
                    .autonomous
                    .flow_progress
                    .get(&f.id)
                    .map(|p| {
                        let act = p.active_title.as_deref().unwrap_or("-");
                        format!(" ({}/{}) ▶ {act}", p.done, p.total)
                    })
                    .unwrap_or_default();
                ListItem::new(format!(
                    "{prefix} {} [{}] {}% Ctx:{}% ({alert}){step_info}",
                    f.id, f.stage, f.progress_pct, f.ctx_pct
                ))
            })
            .collect()
    };

    if wide {
        let mid = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(38),
                Constraint::Percentage(34),
                Constraint::Percentage(28),
            ])
            .split(mid_rect);
        let flows =
            List::new(flow_items).block(Block::default().borders(Borders::ALL).title(" Flujos "));
        frame.render_widget(flows, mid[0]);
        render_evidence_card_block(frame, mid[1], state);
        render_quota_block(frame, mid[2], state, true);
    } else {
        let mid = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(mid_rect);
        let left_rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(3), Constraint::Length(3)])
            .split(mid[0]);
        let flows =
            List::new(flow_items).block(Block::default().borders(Borders::ALL).title(" Flujos "));
        frame.render_widget(flows, left_rows[0]);
        render_evidence_card_block(frame, left_rows[1], state);
        render_quota_block(frame, mid[1], state, true);
    }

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
        .map(|a| {
            ListItem::new(format!(
                "[{}] {}: {}",
                strip_ctrl(&a.worker),
                strip_ctrl(&a.kind),
                strip_ctrl(&a.summary)
            ))
        })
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
    frame.render_widget(feed, feed_rect);
}

fn strip_ctrl(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

fn render_active_skills_strip(frame: &mut Frame, area: Rect, state: &AppState) {
    if state.copilot.active_skills.is_empty() {
        frame.render_widget(
            Paragraph::new(" Skills activas: 0").style(Style::default().fg(Color::DarkGray)),
            area,
        );
    } else {
        let ids: Vec<String> = state
            .copilot
            .active_skills
            .iter()
            .map(|s| strip_ctrl(s))
            .collect();
        frame.render_widget(
            Paragraph::new(format!(" [Skills activas: {}]", ids.join(", ")))
                .style(Style::default().fg(Color::Cyan)),
            area,
        );
    }
}

fn learning_metric_lines(m: &crate::app::LearnMetricsView) -> [String; 2] {
    [
        format!(
            " Aprendizaje: autonomia {:.0}% | correcciones/sesion {:.2}",
            m.autonomy_rate_pct, m.corrections_per_session
        ),
        format!(
            " Efectividad habilidades {:.0}% | activas {} | pendientes {} | needs_review {}",
            m.skill_effectiveness_pct,
            m.active_skills_count,
            m.pending_drafts_count,
            m.needs_review_count
        ),
    ]
}

fn render_learn_metrics_strip(frame: &mut Frame, area: Rect, m: &crate::app::LearnMetricsView) {
    let lines = learning_metric_lines(m)
        .into_iter()
        .map(Line::from)
        .collect::<Vec<_>>();
    frame.render_widget(
        Paragraph::new(lines).style(Style::default().fg(Color::Magenta)),
        area,
    );
}

fn render_autonomous_alert_strip(frame: &mut Frame, area: Rect, state: &AppState) {
    let text = if let Some(alert) = state.autonomous.alerts.first() {
        format!(
            " [ALERTA {}] {}: {} (Ctrl+A / Enter: Copiloto)",
            strip_ctrl(&alert.kind),
            strip_ctrl(&alert.flow_id),
            strip_ctrl(&alert.message)
        )
    } else if let Some(ref reason) = state.autonomous.circuit_breaker_reason {
        format!(" [CIRCUIT BREAKER] {}", strip_ctrl(reason))
    } else {
        " [ALERTA] Intervencion requerida".into()
    };
    frame.render_widget(
        Paragraph::new(text).style(
            Style::default()
                .fg(Color::White)
                .bg(Color::Red)
                .add_modifier(Modifier::BOLD),
        ),
        area,
    );
}

fn render_evidence_card_block(frame: &mut Frame, area: Rect, state: &AppState) {
    let selected_id = state
        .autonomous
        .flows
        .get(state.autonomous.selected_flow)
        .map(|f| f.id.as_str());
    let card = selected_id.and_then(|id| state.autonomous.evidence_cards.get(id));

    let lines = if let Some(c) = card {
        let holdout = match c.holdout_passed {
            Some(true) => "OK",
            Some(false) => "FAIL",
            None => "-",
        };
        let mut_str = c
            .mutation_survived
            .map(|n| format!("Mut:{n}"))
            .unwrap_or_else(|| "Mut:-".into());
        let pz = if c.protected_zones.is_empty() {
            String::new()
        } else {
            format!(" | ZP:{}", c.protected_zones.len())
        };
        vec![
            Line::from(format!(
                "{} @{} (+{}/-{}, {} arch, {})",
                c.order_id,
                c.head_sha_short,
                c.lines_added,
                c.lines_removed,
                c.files_changed,
                c.risk_zone
            )),
            Line::from(format!(
                "E2E:{} Inv:{} Hold:{holdout} {mut_str}{pz} | [d] [a/r]",
                if c.e2e_passed { "OK" } else { "FAIL" },
                if c.invariants_passed { "OK" } else { "FAIL" },
            )),
        ]
    } else {
        vec![Line::from("Sin Tarjeta de Evidencia aun (d: detalle)")]
    };

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Tarjeta de Evidencia "),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn render_evidence_modal(frame: &mut Frame, area: Rect, state: &AppState) {
    let popup = centered_rect(80, 72, area);
    frame.render_widget(Clear, popup);
    let selected_id = state
        .autonomous
        .flows
        .get(state.autonomous.selected_flow)
        .map(|f| f.id.as_str());
    let mut lines = Vec::new();
    if let Some(c) = selected_id.and_then(|id| state.autonomous.evidence_cards.get(id)) {
        lines.push(Line::from(format!(
            "Orden: {} | HEAD: {} | Riesgo: {}",
            c.order_id, c.head_sha_short, c.risk_zone
        )));
        lines.push(Line::from(format!(
            "Impacto: +{} / -{} ({} archivo(s))",
            c.lines_added, c.lines_removed, c.files_changed
        )));
        lines.push(Line::from(format!(
            "Verificacion: E2E={} | Invariantes={} | Holdout={:?} | Mutantes sobrevivientes={:?}",
            c.e2e_passed, c.invariants_passed, c.holdout_passed, c.mutation_survived
        )));
        lines.push(Line::from(format!(
            "Dictamen cross-model: {}",
            strip_ctrl(&c.cross_model_verdict)
        )));
        if !c.protected_zones.is_empty() {
            lines.push(Line::from(format!(
                "Zonas Protegidas: {}",
                c.protected_zones.join(", ")
            )));
        }
        if !c.trace_paths.is_empty() {
            lines.push(Line::from("Trazas locales:"));
            for tp in &c.trace_paths {
                let clean: String = tp.chars().filter(|ch| !ch.is_control()).collect();
                lines.push(Line::from(format!("  - {clean}")));
            }
        }
    } else {
        lines.push(Line::from(
            "Sin Tarjeta de Evidencia para el flujo seleccionado.",
        ));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(
        "[a] Aprobar | [r] Rechazar | [Enter] Copiloto | [Esc] Cerrar",
    ));
    let block = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Detalle de Evidencia (d) "),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(block, popup);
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
        .map(strip_ctrl)
        .unwrap_or_else(|| {
            "Ctrl+P/Alt+1/Alt+2: Cambiar modo | Ctrl+Space: Pausa | Ctrl+C: Salir".into()
        });
    frame.render_widget(
        Paragraph::new(msg).style(Style::default().fg(Color::DarkGray)),
        area,
    );
}

fn render_skills_modal(frame: &mut Frame, area: Rect, state: &AppState) {
    let popup = centered_rect(90, 90, area);
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Gestor de Habilidades (Ctrl+K) ");
    let inner = Rect {
        x: popup.x.saturating_add(1),
        y: popup.y.saturating_add(1),
        width: popup.width.saturating_sub(2),
        height: popup.height.saturating_sub(2),
    };
    frame.render_widget(block, popup);

    let mut lines = vec![
        Line::from(format!(
            "Alcance: [{}] (Tab) | Propuestas pendientes: {}",
            state.skill_scope.label(),
            state.pending_skill_proposals
        )),
        Line::from(format!(
            "Skills activas: {}",
            if state.copilot.active_skills.is_empty() {
                "0".into()
            } else {
                state
                    .copilot
                    .active_skills
                    .iter()
                    .map(|s| strip_ctrl(s))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        )),
        Line::from("Catalogo:"),
    ];
    if state.skills_catalog.is_empty() {
        lines.push(Line::from("  (sin habilidades registradas)"));
    } else {
        for s in state.skills_catalog.iter().take(5) {
            lines.push(Line::from(format!(
                "  {} {} [{} / {}] {} — {}",
                if s.active { "*" } else { "-" },
                strip_ctrl(&s.id),
                strip_ctrl(&s.scope),
                strip_ctrl(&s.status),
                strip_ctrl(&s.name),
                strip_ctrl(&s.description)
            )));
        }
        if state.skills_catalog.len() > 5 {
            lines.push(Line::from(format!(
                "  (+{} habilidades mas)",
                state.skills_catalog.len() - 5
            )));
        }
    }
    lines.push(Line::from("Propuestas:"));
    if state.skill_drafts.is_empty() {
        lines.push(Line::from("  (sin propuestas pendientes)"));
    } else {
        let selected = state.selected_draft.min(state.skill_drafts.len() - 1);
        for (idx, d) in state.skill_drafts.iter().take(5).enumerate() {
            let marker = if idx == selected { ">" } else { " " };
            lines.push(Line::from(format!(
                " {marker} {} — {}",
                strip_ctrl(&d.id),
                strip_ctrl(&d.name)
            )));
        }
        if state.skill_drafts.len() > 5 {
            lines.push(Line::from(format!(
                "   (+{} propuestas mas)",
                state.skill_drafts.len() - 5
            )));
        }
        let d = &state.skill_drafts[selected];
        lines.push(Line::from(""));
        lines.push(Line::from(format!(
            "Detalle [{}]: {}",
            strip_ctrl(&d.id),
            strip_ctrl(&d.name)
        )));
        lines.push(Line::from(format!(
            "  Problema: {}",
            strip_ctrl(&d.problem_summary)
        )));
        lines.push(Line::from(format!(
            "  Regla propuesta: {}",
            strip_ctrl(&d.proposed_rule)
        )));
        let evidence = if d.evidence_sessions.is_empty() {
            "(sin sesiones)".to_string()
        } else {
            d.evidence_sessions
                .iter()
                .map(|s| strip_ctrl(s))
                .collect::<Vec<_>>()
                .join(", ")
        };
        lines.push(Line::from(format!("  Evidencia (session_ids): {evidence}")));
        if !d.triggers.is_empty() {
            let triggers = d
                .triggers
                .iter()
                .map(|t| strip_ctrl(t))
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(Line::from(format!("  Disparadores: {triggers}")));
        }
        if !d.conflicts.is_empty() {
            let conflicts = d
                .conflicts
                .iter()
                .map(|c| strip_ctrl(c))
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(Line::from(format!("  Conflictos: {conflicts}")));
        }
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(1)])
        .split(inner);
    let content = Paragraph::new(lines).wrap(Wrap { trim: true });
    frame.render_widget(content, chunks[0]);
    let legend = Paragraph::new("[a] Aprobar [e] Editar [d] Descartar [Tab] Alcance [Esc] Cerrar")
        .style(Style::default().fg(Color::DarkGray));
    frame.render_widget(legend, chunks[1]);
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
            strip_ctrl(&q.provider_id),
            q.rpm_pct,
            q.tpm_pct,
            q.alert_429,
            strip_ctrl(&q.reset_hint)
        )));
    }
    let m = &state.learn_metrics;
    lines.push(Line::from(format!(
        "Aprendizaje: autonomia {:.0}% | correcciones/sesion {:.2}",
        m.autonomy_rate_pct, m.corrections_per_session
    )));
    lines.push(Line::from(format!(
        "Efectividad habilidades {:.0}% | activas {}",
        m.skill_effectiveness_pct, m.active_skills_count
    )));
    lines.push(Line::from(format!(
        "Pendientes {} | needs_review {}",
        m.pending_drafts_count, m.needs_review_count
    )));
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

fn step_symbol(status: &str) -> &'static str {
    match status {
        "done" => "✓",
        "in_progress" => "▶",
        "blocked" => "!",
        "skipped" => "-",
        _ => "○",
    }
}

fn render_compact_progress_strip(
    frame: &mut Frame,
    area: Rect,
    progress: &crate::app::ProgressView,
) {
    let text = if progress.total == 0 {
        " [Progreso: sin pasos activos] (Alt+T)".to_string()
    } else {
        let active = progress.active_title.as_deref().unwrap_or("-");
        format!(
            " [Progreso {}/{} {}%] ▶ {active} (Alt+T)",
            progress.done, progress.total, progress.progress_pct
        )
    };
    frame.render_widget(
        Paragraph::new(text).style(Style::default().fg(Color::Cyan)),
        area,
    );
}

fn render_progress_block(frame: &mut Frame, area: Rect, progress: &crate::app::ProgressView) {
    let mut lines: Vec<Line> = Vec::new();
    if progress.steps.is_empty() {
        lines.push(Line::from("Sin pasos declarados (Alt+T)"));
    } else {
        for s in &progress.steps {
            let sym = step_symbol(&s.status);
            let style = match s.status.as_str() {
                "done" => Style::default().fg(Color::Green),
                "in_progress" => Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
                "blocked" => Style::default().fg(Color::Red),
                _ => Style::default().fg(Color::Gray),
            };
            lines.push(Line::from(Span::styled(
                format!("{sym} {}", s.title),
                style,
            )));
        }
    }
    let title = format!(
        " Progreso ({}/{} {}%) ",
        progress.done, progress.total, progress.progress_pct
    );
    let widget = Paragraph::new(lines)
        .block(Block::default().borders(Borders::ALL).title(title))
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn render_progress_modal(frame: &mut Frame, area: Rect, state: &AppState) {
    let popup = centered_rect(76, 65, area);
    frame.render_widget(Clear, popup);
    let (title, progress) = match state.tab {
        ActiveTab::Copilot => (
            " Checklist de Progreso — Copiloto (Alt+T) ".to_string(),
            &state.copilot.progress,
        ),
        ActiveTab::Autonomous => {
            if let Some(flow) = state.autonomous.flows.get(state.autonomous.selected_flow) {
                let p = state
                    .autonomous
                    .flow_progress
                    .get(&flow.id)
                    .unwrap_or(&state.copilot.progress);
                (format!(" Checklist de Progreso — {} (Alt+T) ", flow.id), p)
            } else {
                (
                    " Checklist de Progreso — Autonomo (Alt+T) ".to_string(),
                    &state.copilot.progress,
                )
            }
        }
    };
    let mut lines = vec![Line::from(format!(
        "Revision: {} | Avance: {}/{} ({}%)",
        progress.revision, progress.done, progress.total, progress.progress_pct
    ))];
    lines.push(Line::from(""));
    if progress.steps.is_empty() {
        lines.push(Line::from("  (sin pasos declarados aun)"));
    } else {
        for s in &progress.steps {
            let sym = step_symbol(&s.status);
            let note = s
                .note
                .as_deref()
                .map(|n| format!(" — {n}"))
                .unwrap_or_default();
            lines.push(Line::from(format!("  {sym} [{}] {}{note}", s.id, s.title)));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from("[Esc] Cerrar"));
    let block = Paragraph::new(lines)
        .block(Block::default().borders(Borders::ALL).title(title))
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
