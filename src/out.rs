//! Terminal output shaped like Laravel's console components (info/warn/error
//! lines, tasks) and Symfony's table, so `filament-plugin` prints what the PHP
//! version printed. Colours only on a terminal, and never with NO_COLOR.

use std::io::IsTerminal;

pub struct Out {
    pub color: bool,
    pub width: usize,
}

const RESET: &str = "\x1b[0m";

impl Out {
    pub fn new() -> Self {
        let color = std::io::stdout().is_terminal()
            && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
            && enable_ansi();
        let width = std::env::var("COLUMNS")
            .ok()
            .and_then(|c| c.parse().ok())
            .or_else(|| terminal_size::terminal_size().map(|(w, _)| w.0 as usize))
            .unwrap_or(80);
        Self { color, width }
    }

    pub fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}{RESET}")
        } else {
            s.to_string()
        }
    }

    /// Render `<comment>...</comment>` highlights (yellow).
    fn markup(&self, s: &str) -> String {
        let (open, close) = if self.color {
            ("\x1b[33m", RESET)
        } else {
            ("", "")
        };
        s.replace("<comment>", open).replace("</comment>", close)
    }

    fn line(&self, label: &str, code: &str, message: &str) {
        let mut message = message.to_string();
        if !message.ends_with(['.', '?', '!', ':']) {
            message.push('.');
        }
        println!(
            "\n  {} {}  \n",
            self.paint(code, &format!(" {label} ")),
            self.markup(&message)
        );
    }

    pub fn info(&self, message: &str) {
        self.line("INFO", "44;37", message);
    }

    pub fn warn(&self, message: &str) {
        self.line("WARN", "43;30", message);
    }

    pub fn error(&self, message: &str) {
        self.line("ERROR", "41;37", message);
    }

    /// Run a step, then print `  description ...... 12ms DONE` (or FAIL).
    pub fn task<T, E>(&self, description: &str, f: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let start = std::time::Instant::now();
        let result = f();
        let ms = start.elapsed().as_millis();
        let status = if result.is_ok() {
            self.paint("1;32", "DONE")
        } else {
            self.paint("1;31", "FAIL")
        };
        let time = format!("{ms}ms");
        let room = self.width.min(150).saturating_sub(4);
        let dots = room.saturating_sub(description.chars().count() + time.len() + 4 + 3);
        println!(
            "  {description} {} {} {status}",
            self.paint("90", &".".repeat(dots.max(1))),
            self.paint("90", &time)
        );
        result
    }

    /// Symfony console table, default style. Cells may already be painted.
    pub fn table(&self, headers: &[&str], rows: &[Vec<String>]) {
        let widths: Vec<usize> = (0..headers.len())
            .map(|i| {
                rows.iter()
                    .map(|r| len(&r[i]))
                    .chain([len(headers[i])])
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let border = widths.iter().fold("+".to_string(), |acc, w| {
            format!("{acc}{}+", "-".repeat(w + 2))
        });
        let row = |cells: &[String], header: bool| {
            cells
                .iter()
                .zip(&widths)
                .fold("|".to_string(), |acc, (cell, w)| {
                    let padded = format!("{cell}{}", " ".repeat(w - len(cell)));
                    let padded = if header {
                        self.paint("32", &padded)
                    } else {
                        padded
                    };
                    format!("{acc} {padded} |")
                })
        };
        println!("{border}");
        let headers: Vec<String> = headers.iter().map(|h| h.to_string()).collect();
        println!("{}", row(&headers, true));
        println!("{border}");
        for r in rows {
            println!("{}", row(r, false));
        }
        println!("{border}");
    }
}

/// Visible width: characters outside `ESC[...m` sequences.
fn len(s: &str) -> usize {
    let mut n = 0;
    let mut in_escape = false;
    for c in s.chars() {
        match (in_escape, c) {
            (false, '\x1b') => in_escape = true,
            (true, 'm') => in_escape = false,
            (true, _) => {}
            (false, _) => n += 1,
        }
    }
    n
}

/// Colours need virtual-terminal processing on the Windows console.
#[cfg(windows)]
fn enable_ansi() -> bool {
    use windows_sys::Win32::System::Console::{
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle, STD_OUTPUT_HANDLE,
        SetConsoleMode,
    };
    // SAFETY: plain console API calls on this process's own stdout handle.
    unsafe {
        let handle = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0;
        GetConsoleMode(handle, &mut mode) != 0
            && SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

#[cfg(not(windows))]
fn enable_ansi() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_width_ignores_colour_codes() {
        assert_eq!(len("\x1b[32mok\x1b[0m"), 2);
        assert_eq!(len("ünï"), 3);
    }
}
