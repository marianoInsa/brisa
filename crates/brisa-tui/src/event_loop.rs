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
                state.dirty = true;
                return Some(UiAction::SteerImmediate(text));
            }
            KeyCode::Char(' ') => {
                state.copilot.paused = !state.copilot.paused;
                state.dirty = true;
                return Some(UiAction::TogglePause);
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
            KeyCode::Enter => {
                let text = std::mem::take(&mut state.copilot.composer_draft);
                state.dirty = true;
                return Some(UiAction::SteerImmediate(text));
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
                    state.copilot.composer_draft = last;
                    state.dirty = true;
                }
                None
            }
            KeyCode::Backspace => {
                state.copilot.composer_draft.pop();
                state.dirty = true;
                None
            }
            KeyCode::Char(c) => {
                state.copilot.composer_draft.push(c);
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
            KeyCode::Char('S') => {
                state.autonomous.auto_land = !state.autonomous.auto_land;
                state.dirty = true;
                Some(UiAction::ToggleAutoLand)
            }
            KeyCode::Char(' ') => {
                state.copilot.paused = !state.copilot.paused;
                state.dirty = true;
                Some(UiAction::TogglePause)
            }
            _ => None,
        },
    }
}
