//! The terminal: checking it's one the program runs in, then reading keys and drawing until quit.

use std::time::Duration;

use ratatui::crossterm::event::{
    self, Event, KeyEventKind, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::{execute, terminal};
use vr_core::store::{Store, StoreError};
use vr_core::subs::FeedsFile;

use crate::app::App;
use crate::jobs::Jobs;

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error(
        "vimreader needs a terminal with the kitty keyboard protocol, such as kitty or Ghostty, \
         and not inside tmux"
    )]
    Terminal,
    #[error("terminal: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// How long the loop waits for a key before looking for finished fetches.
const TICK: Duration = Duration::from_millis(100);

pub fn run(store: Store, feeds_file: FeedsFile) -> Result<(), RunError> {
    if !terminal::supports_keyboard_enhancement().unwrap_or(false) {
        return Err(RunError::Terminal);
    }
    let mut app = App::new(store, Jobs::new())?.with_feeds_file(feeds_file);
    app.refresh();
    app.sync()?;

    let mut terminal = ratatui::init();
    execute!(
        std::io::stdout(),
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    )?;
    let result = (|| -> Result<(), RunError> {
        let mut dirty = true;
        while !app.quit {
            if dirty {
                terminal.draw(|frame| app.draw(frame))?;
                dirty = false;
            }
            if event::poll(TICK)? {
                while event::poll(Duration::ZERO)? {
                    match event::read()? {
                        Event::Key(key) if key.kind != KeyEventKind::Release => app.key(key)?,
                        _ => {}
                    }
                    dirty = true;
                }
            }
            dirty |= app.tick()?;
        }
        app.leave()?;
        Ok(())
    })();
    let _ = execute!(std::io::stdout(), PopKeyboardEnhancementFlags);
    ratatui::restore();
    result
}
