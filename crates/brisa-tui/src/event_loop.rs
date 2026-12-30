//! Loop reactivo único `tokio::select!` con `0%` CPU en reposo (`OPT-004`, `ADR-003`).

use crate::app::{ActiveModal, ActiveTab, AppState, CoreEvent, UiAction};
use crate::layout::render_ui;
use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyModifiers};
use futures_util::StreamExt;
use ratatui::backend::Backend;
use ratatui::Terminal;
use std::time::Duration;
use tokio::sync::mpsc;

const COALESCE_MS: u64 = 16;

/// Ejecuta el loop reactivo TUI sin timers activos en reposo (`OPT-004`).
pub async fn run_reactive_loop<B: Backend>(
    terminal: &mut Terminal<B>,
    state: &mut AppState,
    core_rx: &mut mpsc::Receiver<CoreEvent>,
    action_tx: &mpsc::Sender<UiAction>,
) -> std::io::Result<()> {
    let mut events = EventStream::new();
    terminal.draw(|f| render_ui(f, state))?;
    state.dirty = false;

    loop {
        let is_dirty = state.dirty;
        let coalesce_fut = async move {
            if is_dirty {
                tokio::time::sleep(Duration::from_millis(COALESCE_MS)).await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        tokio::pin!(coalesce_fut);

        tokio::select! {
            biased;
            maybe_ev = events.next() => {
                match maybe_ev {
                    Some(Ok(Event::Key(key))) => {
                        if let Some(action) = handle_key_event(state, key) {
                            let is_quit = matches!(action, UiAction::Quit);
                            let _ = action_tx.try_send(action);
                            if is_quit {
                                break;
                            }
                        }
                        terminal.draw(|f| render_ui(f, state))?;
                        state.dirty = false;
                    }
                    Some(Ok(Event::Resize(_, _))) => {
                        terminal.draw(|f| render_ui(f, state))?;
                        state.dirty = false;
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) | None => break,
                }
            }
            maybe_core = core_rx.recv() => {
                match maybe_core {
                    Some(ev) => {
                        state.apply_core_event(ev);
                    }
                    None => break,
                }
            }
            _ = &mut coalesce_fut => {
                terminal.draw(|f| render_ui(f, state))?;
                state.dirty = false;
            }
        }
    }
    Ok(())
}

/// Procesa una tecla respetando atajos sin colisiones POSIX/ConPTY (`ADR-008`).
pub fn handle_key_event(state: &mut AppState, key: KeyEvent) -> Option<UiAction> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c')) {
        return Some(UiAction::Quit);
    }

    if state.modal != ActiveModal::None {
        if key.code == KeyCode::Esc {
            state.modal = ActiveModal::None;
            state.dirty = true;
            return Some(UiAction::CloseModal);
        }
        if state.modal == ActiveModal::Hdd && key.code == KeyCode::Tab {
            state.dirty = true;
            return Some(UiAction::CycleHddProfile);
        }
        if state.modal == ActiveModal::Skills {
            match key.code {
                KeyCode::Tab => {
                    state.skill_scope = state.skill_scope.cycle();
                    state.dirty = true;
                    return None;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if !state.skill_drafts.is_empty()
                        && state.selected_draft < state.skill_drafts.len() - 1
                    {
                        state.selected_draft += 1;
                        state.dirty = true;
                    }
                    return None;
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    if !state.skill_drafts.is_empty() && state.selected_draft > 0 {
                        state.selected_draft = state
                            .selected_draft
                            .min(state.skill_drafts.len() - 1)
                            .saturating_sub(1);
                        state.dirty = true;
                    }
                    return None;
                }
                KeyCode::Char('a') => {
                    if let Some(draft) = state.skill_drafts.get(state.selected_draft) {
                        return Some(UiAction::ApproveSkillDraft {
                            id: draft.id.clone(),
                            scope: state.skill_scope,
                        });
                    }
                    return None;
                }
                KeyCode::Char('d') => {
                    if let Some(draft) = state.skill_drafts.get(state.selected_draft) {
                        return Some(UiAction::DiscardSkillDraft {
                            id: draft.id.clone(),
                        });
                    }
                    return None;
                }
                KeyCode::Char('e') => {
                    if let Some(draft) = state.skill_drafts.get(state.selected_draft) {
                        return Some(UiAction::EditSkillDraft {
                            id: draft.id.clone(),
                        });
                    }
                    return None;
                }
                _ => {}
            }
        }
        return None;
    }

    if key.modifiers.contains(KeyModifiers::CONTROL) {
        match key.code {
            KeyCode::Char('p') => {
                state.toggle_tab();
                return Some(UiAction::SwitchTab(state.tab));
            }
            KeyCode::Char('k') => {
                state.modal = ActiveModal::Skills;
                state.dirty = true;
                return Some(UiAction::OpenModal(ActiveModal::Skills));
            }
            KeyCode::Char('g') => {
                let text = std::mem::take(&mut state.copilot.composer_draft);
                state.copilot.composer_cursor = 0;
                state.dirty = true;
                if !text.trim().is_empty() {
                    return Some(UiAction::SteerImmediate(text));
                }
                return None;
            }
            KeyCode::Char('u') if state.tab == ActiveTab::Copilot => {
                state.copilot.composer_draft.clear();
                state.copilot.composer_cursor = 0;
                state.dirty = true;
                return None;
            }
            KeyCode::Char(' ') => {
                state.copilot.paused = !state.copilot.paused;
                state.dirty = true;
                return Some(UiAction::TogglePause);
            }
            KeyCode::Char('a') => {
                if let Some(flow_id) = state
                    .autonomous
                    .alerts
                    .first()
                    .map(|a| a.flow_id.clone())
                    .or_else(|| {
                        state
                            .autonomous
                            .flows
                            .get(state.autonomous.selected_flow)
                            .map(|f| f.id.clone())
                    })
                {
                    state.switch_tab(ActiveTab::Copilot);
                    return Some(UiAction::DrillDownFlow(flow_id));
                }
                return None;
            }
            _ => {}
        }
    }

    if key.modifiers.contains(KeyModifiers::ALT) {
        match key.code {
            KeyCode::Char('1') => {
                state.switch_tab(ActiveTab::Copilot);
                return Some(UiAction::SwitchTab(ActiveTab::Copilot));
            }
            KeyCode::Char('2') => {
                state.switch_tab(ActiveTab::Autonomous);
                return Some(UiAction::SwitchTab(ActiveTab::Autonomous));
            }
            KeyCode::Char('h') if state.tab == ActiveTab::Copilot => {
                state.modal = ActiveModal::Hdd;
                state.dirty = true;
                return Some(UiAction::OpenModal(ActiveModal::Hdd));
            }
            KeyCode::Char('m') if state.tab == ActiveTab::Copilot => {
                state.modal = ActiveModal::DecisionMatrix;
                state.dirty = true;
                return Some(UiAction::OpenModal(ActiveModal::DecisionMatrix));
            }
            KeyCode::Char('t') => {
                state.modal = ActiveModal::Progress;
                state.dirty = true;
                return Some(UiAction::OpenModal(ActiveModal::Progress));
            }
            KeyCode::Enter => {
                let text = std::mem::take(&mut state.copilot.composer_draft);
                state.copilot.composer_cursor = 0;
                state.dirty = true;
                if !text.trim().is_empty() {
                    return Some(UiAction::SteerImmediate(text));
                }
                return None;
            }
            _ => {}
        }
    }

    match state.tab {
        ActiveTab::Copilot => match key.code {
            KeyCode::Char('q') if state.copilot.composer_draft.is_empty() => {
                state.modal = ActiveModal::Quotas;
                state.dirty = true;
                Some(UiAction::OpenModal(ActiveModal::Quotas))
            }
            KeyCode::Enter => {
                let msg = std::mem::take(&mut state.copilot.composer_draft);
                state.copilot.composer_cursor = 0;
                if !msg.trim().is_empty() {
                    state.copilot.queued_messages.push(msg.clone());
                    state.dirty = true;
                    Some(UiAction::SubmitOrQueue(msg))
                } else {
                    None
                }
            }
            KeyCode::Up if state.copilot.composer_draft.is_empty() => {
                if let Some(last) = state.copilot.queued_messages.pop() {
                    state.copilot.composer_cursor = last.chars().count();
                    state.copilot.composer_draft = last.clone();
                    state.dirty = true;
                    return Some(UiAction::QueueRecovered(last));
                }
                None
            }
            KeyCode::Esc => {
                if !state.copilot.composer_draft.is_empty() {
                    state.copilot.composer_draft.clear();
                    state.copilot.composer_cursor = 0;
                    state.dirty = true;
                    None
                } else if let Some(last) = state.copilot.queued_messages.pop() {
                    state.copilot.composer_cursor = last.chars().count();
                    state.copilot.composer_draft = last.clone();
                    state.dirty = true;
                    Some(UiAction::QueueRecovered(last))
                } else {
                    None
                }
            }
            KeyCode::Left => {
                state.copilot.composer_cursor = state.copilot.composer_cursor.saturating_sub(1);
                state.dirty = true;
                None
            }
            KeyCode::Right => {
                let max = state.copilot.composer_draft.chars().count();
                if state.copilot.composer_cursor < max {
                    state.copilot.composer_cursor += 1;
                }
                state.dirty = true;
                None
            }
            KeyCode::Home => {
                state.copilot.composer_cursor = 0;
                state.dirty = true;
                None
            }
            KeyCode::End => {
                state.copilot.composer_cursor = state.copilot.composer_draft.chars().count();
                state.dirty = true;
                None
            }
            KeyCode::Backspace => {
                if state.copilot.composer_cursor > 0 {
                    let target = state.copilot.composer_cursor - 1;
                    if let Some((byte_idx, _)) =
                        state.copilot.composer_draft.char_indices().nth(target)
                    {
                        state.copilot.composer_draft.remove(byte_idx);
                        state.copilot.composer_cursor = target;
                    }
                }
                state.dirty = true;
                None
            }
            KeyCode::Delete => {
                let target = state.copilot.composer_cursor;
                if let Some((byte_idx, _)) = state.copilot.composer_draft.char_indices().nth(target)
                {
                    state.copilot.composer_draft.remove(byte_idx);
                }
                state.dirty = true;
                None
            }
            KeyCode::Char(c) => {
                let byte_idx = state
                    .copilot
                    .composer_draft
                    .char_indices()
                    .nth(state.copilot.composer_cursor)
                    .map(|(i, _)| i)
                    .unwrap_or(state.copilot.composer_draft.len());
                state.copilot.composer_draft.insert(byte_idx, c);
                state.copilot.composer_cursor += 1;
                state.dirty = true;
                None
            }
            _ => None,
        },
        ActiveTab::Autonomous => match key.code {
            KeyCode::Char('q') => {
                state.modal = ActiveModal::Quotas;
                state.dirty = true;
                Some(UiAction::OpenModal(ActiveModal::Quotas))
            }
            KeyCode::Char('f') => {
                state.autonomous.filter_to_selected = !state.autonomous.filter_to_selected;
                state.dirty = true;
                Some(UiAction::ToggleActivityFilter)
            }
            KeyCode::Char('S') => Some(UiAction::ToggleAutoLand),
            KeyCode::Char(' ') => {
                state.copilot.paused = !state.copilot.paused;
                state.dirty = true;
                Some(UiAction::TogglePause)
            }
            KeyCode::Up | KeyCode::Char('k') => {
                state.autonomous.selected_flow = state.autonomous.selected_flow.saturating_sub(1);
                state.dirty = true;
                Some(UiAction::SelectFlow(state.autonomous.selected_flow))
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let max = state.autonomous.flows.len().saturating_sub(1);
                if state.autonomous.selected_flow < max {
                    state.autonomous.selected_flow += 1;
                }
                state.dirty = true;
                Some(UiAction::SelectFlow(state.autonomous.selected_flow))
            }
            KeyCode::Enter => {
                if let Some(flow_id) = state
                    .autonomous
                    .flows
                    .get(state.autonomous.selected_flow)
                    .map(|f| f.id.clone())
                {
                    state.switch_tab(ActiveTab::Copilot);
                    Some(UiAction::DrillDownFlow(flow_id))
                } else {
                    None
                }
            }
            KeyCode::Char('d') => {
                state.modal = ActiveModal::EvidenceDetail;
                state.dirty = true;
                Some(UiAction::OpenModal(ActiveModal::EvidenceDetail))
            }
            KeyCode::Char(c @ ('a' | 'r')) => state
                .autonomous
                .flows
                .get(state.autonomous.selected_flow)
                .map(|f| UiAction::DecideFlow {
                    flow_id: f.id.clone(),
                    approve: c == 'a',
                }),
            _ => None,
        },
    }
}
