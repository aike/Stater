use std::io::{stdout, Write};
use std::sync::Mutex;

use crossterm::{cursor, terminal, ExecutableCommand};

use stater_core::runtime::Status;

/// Prints ordinary log lines interleaved with a single, continuously updated
/// status line (current state / loop_count / bar / beat), keeping the status
/// line pinned as the last line of terminal output instead of letting it
/// scroll away. Disabled entirely via `--no-status`, in which case it just
/// behaves like plain `println!`.
pub struct StatusBar {
    enabled: bool,
    drawn: Mutex<bool>,
}

impl StatusBar {
    pub fn new(enabled: bool) -> Self {
        StatusBar { enabled, drawn: Mutex::new(false) }
    }

    /// Prints a normal message on its own line. If a status line is
    /// currently drawn, it is cleared first so the message doesn't get
    /// appended after it, and the caller is expected to call `update` again
    /// afterwards to redraw the status line below the new message.
    pub fn log(&self, msg: &str) {
        if !self.enabled {
            println!("{}", msg);
            return;
        }
        let mut drawn = self.drawn.lock().unwrap();
        let mut out = stdout();
        if *drawn {
            let _ = out.execute(cursor::MoveToColumn(0));
            let _ = out.execute(terminal::Clear(terminal::ClearType::CurrentLine));
        }
        let _ = writeln!(out, "{}", msg);
        *drawn = false;
    }

    /// Redraws the single status line in place (no newline emitted), so
    /// repeated calls never cause the terminal to scroll.
    pub fn update(&self, status: &Status) {
        if !self.enabled {
            return;
        }
        let text = format!(
            "State: {}  Loop: {}  Bar: {}/{}  Beat: {}/4",
            status.state_name,
            status.loop_count + 1,
            status.bar + 1,
            status.loop_bars,
            status.beat + 1
        );
        let mut drawn = self.drawn.lock().unwrap();
        let mut out = stdout();
        let _ = out.execute(cursor::MoveToColumn(0));
        let _ = out.execute(terminal::Clear(terminal::ClearType::CurrentLine));
        let _ = write!(out, "{}", text);
        let _ = out.flush();
        *drawn = true;
    }
}
