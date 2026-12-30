//! Primitivas de terminal y degradación progresiva (`DP-003`, `ADR-003`).

use crossterm::{
    event::{
        DisableMouseCapture, EnableMouseCapture, KeyboardEnhancementFlags,
        PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use std::io::{self, Write};

pub const DEC_2026_BEGIN: &str = "\x1b[?2026h";
pub const DEC_2026_END: &str = "\x1b[?2026l";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSupport {
    NoColor,
    Basic16,
    Color256,
    TrueColor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalCapabilities {
    pub color: ColorSupport,
    pub dec_2026: bool,
    pub osc_links: bool,
}

impl TerminalCapabilities {
    pub fn detect() -> Self {
        let no_color = std::env::var_os("NO_COLOR").is_some();
        let color = if no_color {
            ColorSupport::NoColor
        } else if let Ok(ct) = std::env::var("COLORTERM") {
            let l = ct.to_ascii_lowercase();
            if l.contains("truecolor") || l.contains("24bit") {
                ColorSupport::TrueColor
            } else {
                ColorSupport::Color256
            }
        } else if let Ok(term) = std::env::var("TERM") {
            if term.contains("256color") {
                ColorSupport::Color256
            } else {
                ColorSupport::Basic16
            }
        } else {
            ColorSupport::Basic16
        };

        let is_dumb = std::env::var("TERM").map(|t| t == "dumb").unwrap_or(false);
        Self {
            color,
            dec_2026: !is_dumb,
            osc_links: !is_dumb && !no_color,
        }
    }
}

/// Formatea un hiperenlace `OSC 8` si la terminal lo soporta, sanitizando secuencias de control.
pub fn format_osc8(url: &str, label: &str, caps: TerminalCapabilities) -> String {
    let clean_url: String = url.chars().filter(|c| !c.is_control()).collect();
    let clean_label: String = label.chars().filter(|c| !c.is_control()).collect();
    if caps.osc_links {
        format!("\x1b]8;;{clean_url}\x1b\\{clean_label}\x1b]8;;\x1b\\")
    } else {
        format!("{clean_label} ({clean_url})")
    }
}

/// Emite una notificación discreta `OSC 9` (`RF-019`) filtrando caracteres de control.
pub fn write_osc9_notice<W: Write>(w: &mut W, message: &str) -> io::Result<()> {
    let clean: String = message.chars().filter(|c| !c.is_control()).collect();
    write!(w, "\x1b]9;{clean}\x07")
}

/// RAII guard para modo raw, pantalla alterna y restauración limpia al salir.
pub struct TerminalGuard {
    kitty_pushed: bool,
}

impl TerminalGuard {
    pub fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        let kitty_pushed = execute!(
            stdout,
            PushKeyboardEnhancementFlags(
                KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                    | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
            )
        )
        .is_ok();
        Ok(Self { kitty_pushed })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut stdout = io::stdout();
        if self.kitty_pushed {
            let _ = execute!(stdout, PopKeyboardEnhancementFlags);
        }
        let _ = execute!(stdout, LeaveAlternateScreen, DisableMouseCapture);
        let _ = disable_raw_mode();
    }
}
